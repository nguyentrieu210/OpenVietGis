//! Local selected-feature processing. The store is the authority; MVT is never
//! a processing input. All operations are bounded, planar XY, and fail closed.
use geo::{Geometry,MultiPolygon,MultiLineString,MultiPoint,BooleanOps,Buffer,Intersects,MapCoords,CoordsIter,Validation,BoundingRect,Coord};
use serde::Deserialize;
use serde_json::{Value,json};
use uuid::Uuid;
use ovg_project_store::{Store,Image,bulk_import::BulkRow};
use ovg_spatial::{Coord2D,PortableTransformKernel,TransformBackend,ValidationLimits};
use std::{collections::HashSet,sync::atomic::{AtomicBool,Ordering}};
type R<T>=Result<T,&'static str>;
const MAX_ROWS:usize=16;
const MAX_COORDS:usize=2048;
const OUTPUT_COORDS:usize=16384;
#[derive(Debug,Deserialize,Clone,Copy,PartialEq,Eq)]
#[serde(rename_all="snake_case")]
pub enum Operation{Buffer,Clip,Union,Intersect,Dissolve,SpatialJoin}
#[derive(Debug,Deserialize,Clone,Copy,Hash,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct FeatureRef{pub layer:Uuid,pub feature:Uuid}
#[derive(Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request{pub operation:Operation,pub left:Vec<FeatureRef>,pub right:Vec<FeatureRef>,pub distance:Option<f64>,pub name:String}
struct Row{reference:FeatureRef,geometry:Geometry<f64>,attributes:Value}
pub fn registry()->Value{json!([
 {"id":"buffer","enabled":true,"input":"Point/Line/Polygon and Multi","coordinate_model":"EPSG:3857 projected metres (not ground distance)","scope":"selected features"},
 {"id":"clip","enabled":true,"input":"Point/Line/Polygon and Multi; polygon mask","coordinate_model":"EPSG:4326 planar XY"},
 {"id":"union","enabled":true,"input":"Polygon/MultiPolygon","coordinate_model":"EPSG:4326 planar XY"},
 {"id":"intersect","enabled":true,"input":"Polygon/MultiPolygon (area only)","coordinate_model":"EPSG:4326 planar XY"},
 {"id":"dissolve","enabled":true,"input":"Polygon/MultiPolygon, all selected","coordinate_model":"EPSG:4326 planar XY"},
 {"id":"spatial_join","enabled":true,"input":"Point/Line/Polygon and Multi; intersects; one row per match","coordinate_model":"EPSG:4326 planar XY"},
 {"id":"geodesic_buffer","enabled":false,"reason":"GEODESIC_NOT_QUALIFIED"},
 {"id":"full_layer_overlay","enabled":false,"reason":"BOUNDED_SELECTION_ONLY"}
])}
fn check(cancel:&AtomicBool)->R<()>{if cancel.load(Ordering::Acquire){Err("CANCELLED")}else{Ok(())}}
fn geom_ok(g:&Geometry<f64>,max:usize)->R<()>{
 if !matches!(g,Geometry::Point(_)|Geometry::MultiPoint(_)|Geometry::LineString(_)|Geometry::MultiLineString(_)|Geometry::Polygon(_)|Geometry::MultiPolygon(_)){return Err("UNSUPPORTED_GEOMETRY")}
 let n=g.coords_count();if n==0||n>max{return Err("PROCESSING_GEOMETRY_LIMIT")}
 if g.coords_iter().any(|c|!c.x.is_finite()||!c.y.is_finite()||c.x.abs()>180.||c.y.abs()>85.05112878){return Err("PROCESSING_CRS_BOUNDS")}
 let bbox=g.bounding_rect().ok_or("INVALID_GEOMETRY")?;
 if bbox.width()>180.{return Err("ANTIMERIDIAN_UNSUPPORTED")}
 if !g.is_valid(){return Err("INVALID_TOPOLOGY")}Ok(())
}
fn polygon(g:&Geometry<f64>)->R<MultiPolygon<f64>>{match g{Geometry::Polygon(p)=>Ok(MultiPolygon(vec![p.clone()])),Geometry::MultiPolygon(p)=>Ok(p.clone()),_=>Err("POLYGON_REQUIRED")}}
fn poly_result(p:MultiPolygon<f64>)->Option<Geometry<f64>>{if p.0.is_empty(){None}else{Some(Geometry::MultiPolygon(p))}}
fn reproject(g:&Geometry<f64>,a:u32,b:u32)->R<Geometry<f64>>{
 let k=PortableTransformKernel::new();g.try_map_coords(|c|{let p=k.transform_point(a,b,Coord2D::new(c.x,c.y)).map_err(|_|"PROCESSING_CRS_BOUNDS")?;Ok(Coord{x:p.x,y:p.y})})
}
fn merge_polygons(rows:&[Row],cancel:&AtomicBool)->R<MultiPolygon<f64>>{
 let mut it=rows.iter();let mut p=polygon(&it.next().ok_or("POLYGON_REQUIRED")?.geometry)?;
 for r in it{check(cancel)?;p=p.union(&polygon(&r.geometry)?);if p.coords_count()>OUTPUT_COORDS{return Err("PROCESSING_GEOMETRY_LIMIT")}}
 Ok(p)
}
fn lineage(r:&Row)->Value{json!({"layer":r.reference.layer,"feature":r.reference.feature,"attributes":r.attributes})}
fn emit(out:&mut Vec<(Geometry<f64>,Value)>,g:Option<Geometry<f64>>,attrs:Value)->R<()>{
 if let Some(g)=g{geom_ok(&g,OUTPUT_COORDS)?;if out.len()>=64||out.iter().map(|(g,a)|g.coords_count()*16+a.to_string().len()).sum::<usize>()+g.coords_count()*16+attrs.to_string().len()>1024*1024{return Err("PROCESSING_RESULT_LIMIT")}out.push((g,attrs))}Ok(())
}
fn execute(req:&Request,left:&[Row],right:&[Row],cancel:&AtomicBool)->R<Vec<(Geometry<f64>,Value)>>{
 if left.is_empty()||left.len()>MAX_ROWS||right.len()>MAX_ROWS||left.iter().chain(right).map(|r|r.geometry.coords_count()).sum::<usize>()>MAX_COORDS{return Err("PROCESSING_INPUT_LIMIT")}
 for r in left.iter().chain(right){geom_ok(&r.geometry,MAX_COORDS)?}
 if req.operation!=Operation::Buffer&&req.distance.is_some(){return Err("UNEXPECTED_DISTANCE")}
 if matches!(req.operation,Operation::Buffer|Operation::Dissolve)&&!right.is_empty(){return Err("UNEXPECTED_RIGHT_INPUT")}
 if matches!(req.operation,Operation::Clip|Operation::Intersect|Operation::Union|Operation::SpatialJoin)&&right.is_empty(){return Err("RIGHT_INPUT_REQUIRED")}
 let mut out=Vec::new();
 match req.operation{
  Operation::Buffer=>{
   let d=req.distance.filter(|d|d.is_finite()&&*d>0.&&*d<=100000.).ok_or("INVALID_DISTANCE")?;
   for r in left{check(cancel)?;let p=reproject(&r.geometry,4326,3857)?.buffer(d);if p.coords_count()>OUTPUT_COORDS{return Err("PROCESSING_GEOMETRY_LIMIT")}
    let g=poly_result(p).map(|g|reproject(&g,3857,4326)).transpose()?;
    emit(&mut out,g,json!({"source":lineage(r),"operation":"buffer","distance_3857":d}))?;}
  },
  Operation::Clip=>{
   let mask=merge_polygons(right,cancel)?;
   for r in left{check(cancel)?;let g=match &r.geometry{
    Geometry::Point(p)=>mask.intersects(p).then(||r.geometry.clone()),
    Geometry::MultiPoint(p)=>{let q:Vec<_>=p.0.iter().filter(|p|mask.intersects(*p)).copied().collect();(!q.is_empty()).then(||Geometry::MultiPoint(MultiPoint(q)))},
    Geometry::LineString(l)=>{let q=mask.clip(&MultiLineString(vec![l.clone()]),false);(!q.0.is_empty()).then(||Geometry::MultiLineString(q))},
    Geometry::MultiLineString(l)=>{let q=mask.clip(l,false);(!q.0.is_empty()).then(||Geometry::MultiLineString(q))},
    _=>poly_result(polygon(&r.geometry)?.intersection(&mask))
   };emit(&mut out,g,json!({"operation":"clip","source":lineage(r),"mask":right.iter().map(|r|r.reference.feature).collect::<Vec<_>>()}))?;}
  },
  Operation::Union|Operation::Dissolve=>{
   let mut p=merge_polygons(left,cancel)?;
   if req.operation==Operation::Union{p=p.union(&merge_polygons(right,cancel)?)}
   emit(&mut out,poly_result(p),json!({"operation":if req.operation==Operation::Union{"union"}else{"dissolve"},"sources":left.iter().chain(right).map(lineage).collect::<Vec<_>>()}))?;
  },
  Operation::Intersect=>{
   for a in left{for b in right{check(cancel)?;
    emit(&mut out,poly_result(polygon(&a.geometry)?.intersection(&polygon(&b.geometry)?)),json!({"operation":"intersect_area","left":lineage(a),"right":lineage(b)}))?;
   }}
  },
  Operation::SpatialJoin=>{
   for a in left{for b in right{check(cancel)?;if a.geometry.intersects(&b.geometry){emit(&mut out,Some(a.geometry.clone()),json!({"operation":"spatial_join_intersects","left":lineage(a),"right":lineage(b)}))?}}}
  }
 }Ok(out)
}
pub fn run(store:&Store,expected:u64,req:Request,cancel:&AtomicBool,publish:bool)->R<Value>{
 if store.revision().map_err(|_|"STORE_QUERY_FAILED")?!=expected{return Err("REVISION_CONFLICT")}
 if req.left.len()>MAX_ROWS||req.right.len()>MAX_ROWS||req.name.trim().is_empty()||req.name.len()>256{return Err("PROCESSING_INPUT_LIMIT")}
 let read=|refs:&[FeatureRef]|->R<Vec<Row>>{
  let mut seen=HashSet::new();let mut out=Vec::new();let mut bytes=0usize;
  for r in refs{check(cancel)?;if !seen.insert(*r){return Err("DUPLICATE_FEATURE")}
   let (_,img)=store.feature(r.layer,r.feature,expected).map_err(|_|"STALE_FEATURE")?;
   bytes=bytes.saturating_add(img.wkb.len()+img.attributes.to_string().len());if bytes>512*1024{return Err("PROCESSING_INPUT_LIMIT")}
   let g=ovg_spatial::parse_xy_wkb(&img.wkb,&ValidationLimits::default()).map_err(|_|"INVALID_GEOMETRY")?.geometry;
   out.push(Row{reference:*r,geometry:g,attributes:img.attributes})
  }Ok(out)
 };
 let left=read(&req.left)?;let right=read(&req.right)?;let rows=execute(&req,&left,&right,cancel)?;
 let mut bytes=0;let mut bulk=Vec::new();let mut features=Vec::new();
 for(g,attributes)in rows{check(cancel)?;let id=Uuid::new_v4();let geo=ovg_spatial::to_geojson(&g);let wkb=ovg_spatial::encode_wkb(&g,None).map_err(|_|"INVALID_GEOMETRY")?;
  bytes+=wkb.len()+attributes.to_string().len()+geo.to_string().len();if bytes>2*1024*1024{return Err("PROCESSING_RESULT_LIMIT")}
  features.push(json!({"type":"Feature","id":id,"geometry":geo,"properties":attributes}));
  bulk.push(Ok(BulkRow{id,image:Image{wkb,attributes}}));
 }
 if !publish{return Ok(json!({"revision":expected.to_string(),"count":features.len(),"data":{"type":"FeatureCollection","features":features}}))}
 if bulk.is_empty(){return Err("EMPTY_PROCESSING_RESULT")}
 let layer=Uuid::new_v4();let receipt=store.import_layer_stream(Uuid::new_v4(),layer,&req.name,expected,bulk,cancel).map_err(|_|"PROCESSING_COMMIT_FAILED")?;
 Ok(json!({"layer":layer,"revision":receipt.revision.to_string(),"count":receipt.count}))
}
#[cfg(test)]
mod tests{
 use super::*;use geo::Area;
 fn row(w:f64,s:f64,e:f64,n:f64)->Row{Row{reference:FeatureRef{layer:Uuid::new_v4(),feature:Uuid::new_v4()},geometry:Geometry::Polygon(geo::Rect::new(Coord{x:w,y:s},Coord{x:e,y:n}).to_polygon()),attributes:json!({"label":"original"})}}
 fn req(operation:Operation)->Request{Request{operation,left:vec![],right:vec![],distance:None,name:"result".into()}}
 #[test]fn analytic_overlay_and_join(){
  let a=vec![row(0.,0.,2.,2.)];let b=vec![row(1.,1.,3.,3.)];let c=AtomicBool::new(false);
  for(op,area)in [(Operation::Union,7.),(Operation::Intersect,1.),(Operation::Clip,1.),(Operation::SpatialJoin,4.)]{
   let r=execute(&req(op),&a,&b,&c).unwrap();assert_eq!(r.len(),1);assert!((r[0].0.unsigned_area()-area).abs()<1e-7);
  }
  let two=vec![row(0.,0.,2.,2.),row(1.,1.,3.,3.)];assert!((execute(&req(Operation::Dissolve),&two,&[],&c).unwrap()[0].0.unsigned_area()-7.).abs()<1e-7);
 }
 #[test]fn buffer_and_cancel_and_atomic_new_layer(){
  let dir=tempfile::tempdir().unwrap();let s=Store::create(&dir.path().join("p.sqlite")).unwrap();let layer=Uuid::new_v4();let id=Uuid::new_v4();let c=AtomicBool::new(false);
  s.add_layer(layer,"source",0).unwrap();s.apply(&ovg_project_store::Batch{operation:Uuid::new_v4(),expected_project:1,edits:vec![ovg_project_store::Edit{layer,feature:id,expected:0,image:Some(Image{wkb:ovg_spatial::encode_wkb(&Geometry::Point(geo::Point::new(106.,11.)),None).unwrap(),attributes:json!({"name":"source"})})}],links:vec![]}).unwrap();
  let make=||Request{operation:Operation::Buffer,left:vec![FeatureRef{layer,feature:id}],right:vec![],distance:Some(100.),name:"buffer".into()};
  let preview=run(&s,2,make(),&c,false).unwrap();assert_eq!(preview["count"],1);assert_eq!(s.revision().unwrap(),2);
  c.store(true,Ordering::Release);assert!(run(&s,2,make(),&c,true).is_err());assert_eq!(s.revision().unwrap(),2);c.store(false,Ordering::Release);
  let result=run(&s,2,make(),&c,true).unwrap();assert_eq!(result["count"],1);assert_eq!(s.revision().unwrap(),3);assert_eq!(s.catalog().unwrap().layers.len(),2);
  assert!(run(&s,2,make(),&c,true).is_err());assert!(s.integrity().unwrap());
 }
 /// Independent PostGIS oracle generated at test time from checked-in SQL.
 /// Optional in ordinary unit runs; the qualification job requires the fixture.
 #[test]fn postgis_golden_overlay(){
  use geo::{Area,Euclidean,Length};
  let Some(path)=std::env::var_os("OVG_POSTGIS_GOLDEN")else{eprintln!("PostGIS qualification fixture not supplied");return};
  let v:Value=serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
  assert!(v["oracle"].as_str().unwrap().contains("POSTGIS"));
  let make=|g:&Value|Row{reference:FeatureRef{layer:Uuid::new_v4(),feature:Uuid::new_v4()},geometry:ovg_spatial::parse_geojson(g,&ValidationLimits::default()).unwrap(),attributes:json!({})};
  let c=AtomicBool::new(false);
  for (op,key) in [(Operation::Union,"union"),(Operation::Dissolve,"dissolve"),(Operation::Intersect,"intersect")]{
   let expected=polygon(&make(&v[key]).geometry).unwrap();
   let left=if op==Operation::Dissolve{vec![make(&v["a"]),make(&v["b"])]}else{vec![make(&v["a"])]};
   let right=if op==Operation::Dissolve{vec![]}else{vec![make(&v["b"])]};
   let result=execute(&req(op),&left,&right,&c).unwrap();assert_eq!(result.len(),1);
   let actual=polygon(&result[0].0).unwrap();assert!(actual.xor(&expected).unsigned_area()<1e-6,"{key} symmetric difference");
  }
  let actual=execute(&req(Operation::Clip),&[make(&v["line"])],&[make(&v["a"])],&c).unwrap();
  let Geometry::MultiLineString(g)=&actual[0].0 else{panic!("clip geometry")};
  let expected=make(&v["clip"]).geometry;
  let expected_len=match expected{Geometry::LineString(l)=>Euclidean.length(&l),Geometry::MultiLineString(l)=>Euclidean.length(&l),_=>panic!("oracle line")};
  assert!((Euclidean.length(g)-expected_len).abs()<1e-7);
  for (i,b) in [make(&v["b"]),make(&json!({"type":"Point","coordinates":[2.,2.]})),make(&json!({"type":"Point","coordinates":[1.,2.]}))].into_iter().enumerate(){
   let rows=execute(&req(Operation::SpatialJoin),&[make(&v["a"])],&[b],&c).unwrap();assert_eq!(!rows.is_empty(),v["join"][i].as_bool().unwrap());
  }
  let mut r=req(Operation::Buffer);r.distance=Some(100.);
  let b=execute(&r,&[make(&v["point"])],&[],&c).unwrap();
  let area=reproject(&b[0].0,4326,3857).unwrap().unsigned_area();
  let oracle=v["buffer_area_3857"].as_f64().unwrap();
  // geo and GEOS use different circle tessellation; 1% area tolerance is explicit.
  assert!((area-oracle).abs()/oracle<0.01,"buffer area {area} vs {oracle}");
  eprintln!("qualified six operations against {}",v["oracle"]);
 }

}
