//! Reuse the canonical CRS registry and portable kernel. Regional provenance is
//! never asserted by caller input. Native same-datum projection is a separate operation.
use ovg_core::crs::{reference_profile_wire,reference_transformation,CRS_REGISTRY_VERSION};
use ovg_spatial::{Coord2D,PortableTransformKernel,TransformBackend,transform::project_native_vn2000};
use crate::Error;
pub fn registry_version()->&'static str{CRS_REGISTRY_VERSION}
pub fn profile(epsg:u32)->Result<serde_json::Value,Error>{reference_profile_wire(epsg).ok_or_else(||Error::Spatial("UNSUPPORTED_CRS".into()))}
pub fn operation(source:u32,target:u32)->Result<serde_json::Value,Error>{reference_transformation(source,target).map(|x|x.to_wire()).ok_or_else(||Error::Spatial("UNSUPPORTED_TRANSFORMATION".into()))}
pub fn transform(source:u32,target:u32,x:f64,y:f64)->Result<[f64;2],Error>{
 let p=PortableTransformKernel::new().transform_point(source,target,Coord2D::new(x,y)).map_err(|e|Error::Spatial(e.to_string()))?;Ok([p.x,p.y])
}
/// Desktop layer storage CRSs: the SPEC 086 exchange set (SPEC 101 FR-001). Mobile stores stay 4326.
pub fn is_layer_crs(code:u32)->bool{ovg_core::crs::is_exchange_crs(code)}
/// WGS 84 rectangle `[min_x,min_y,max_x,max_y]` where the national route between 4326 and `code` applies.
pub fn route_area(code:u32)->Option<[f64;4]>{
 ovg_core::crs::crs_route(4326,code).map(|r|{let b=r.profile.geographic_bounds;[b.min_x,b.min_y,b.max_x,b.max_y]})
}
/// Operation id, method, area, stated accuracy and evidence of the national route, as Web records them.
pub fn route_provenance(source:u32,target:u32)->Option<serde_json::Value>{ovg_core::crs::crs_route(source,target).map(|r|r.to_wire())}
/// `gpkg_spatial_ref_sys` name and OGC WKT of an exchange CRS.
pub fn definition(code:u32)->Option<(&'static str,&'static str)>{
 ovg_core::crs::crs_definitions().find(|(c,_,_)|u32::try_from(*c)==Ok(code)).map(|(_,name,wkt)|(name,wkt))
}
/// Every vertex through the shared national route (SPEC 086 FR-002/FR-003): no
/// caller pipelines, no fallback. The first vertex outside the route area refuses
/// the whole geometry with the route's error code.
pub fn transform_wkb(wkb:&[u8],source:u32,target:u32)->Result<Vec<u8>,Error>{
 ovg_spatial::encode_wkb(&national(&parse(wkb)?,source,target)?,None).map_err(|_|Error::InvalidBatch)
}
fn parse(wkb:&[u8])->Result<geo::Geometry<f64>,Error>{
 Ok(ovg_spatial::parse_xy_wkb(wkb,&ovg_spatial::ValidationLimits::default()).map_err(|_|Error::InvalidBatch)?.geometry)
}
/// `g` from `source` to `target` on the national route, vertex by vertex.
pub fn transform_geometry(g:&geo::Geometry<f64>,source:u32,target:u32)->Result<geo::Geometry<f64>,Error>{national(g,source,target)}
fn national(g:&geo::Geometry<f64>,source:u32,target:u32)->Result<geo::Geometry<f64>,Error>{
 use geo::MapCoords;
 g.try_map_coords(|c|ovg_spatial::transform_national(source,target,Coord2D::new(c.x,c.y)).map(|p|geo::Coord{x:p.x,y:p.y}).map_err(|e|Error::Spatial(e.code().to_owned())))
}
/// Map geometry (WGS 84) into layer CRS `target` for an edit. A vertex equal, to 1e-9°, to
/// the WGS 84 image of a vertex of `stored` (geometries in `target`: the edited feature first,
/// then the features it may be snapped to) keeps the stored coordinates exactly, so vertices the
/// user did not move never drift and snapped vertices coincide.
pub fn edit_to_layer_crs(wkb:&[u8],target:u32,stored:&[&[u8]])->Result<Vec<u8>,Error>{
 use geo::{CoordsIter,MapCoords};
 let limits=ovg_spatial::ValidationLimits::default();
 let key=|c:geo::Coord<f64>|((c.x*1e9).round() as i64,(c.y*1e9).round() as i64);
 let mut keep=std::collections::HashMap::new();
 for s in stored{
  let native=ovg_spatial::parse_xy_wkb(s,&limits).map_err(|_|Error::InvalidBatch)?.geometry;
  let image=ovg_spatial::parse_xy_wkb(&transform_wkb(s,target,4326)?,&limits).map_err(|_|Error::InvalidBatch)?.geometry;
  for(n,i)in native.coords_iter().zip(image.coords_iter()){keep.entry(key(i)).or_insert(n);}
 }
 let g=ovg_spatial::parse_xy_wkb(wkb,&limits).map_err(|_|Error::InvalidBatch)?.geometry;
 let keep=&keep;
 let mapped=g.try_map_coords(|c|match keep.get(&key(c)){
  Some(n)=>Ok(*n),
  None=>ovg_spatial::transform_national(4326,target,Coord2D::new(c.x,c.y)).map(|p|geo::Coord{x:p.x,y:p.y}).map_err(|e|Error::Spatial(e.code().to_owned())),
 })?;
 ovg_spatial::encode_wkb(&mapped,None).map_err(|_|Error::InvalidBatch)
}
/// Distinct sketch vertices (WGS 84) in layer CRS `target`, to find the stored features they
/// may be snapped to. Vertices of `own` (the edited feature as stored, layer CRS) keep their
/// stored value anyway and are left out, as are vertices outside the route area: the edit
/// itself refuses those.
pub fn vertices_in(wkb:&[u8],target:u32,own:Option<&[u8]>)->Result<Vec<[f64;2]>,Error>{
 use geo::CoordsIter;
 let key=|c:geo::Coord<f64>|((c.x*1e9).round() as i64,(c.y*1e9).round() as i64);
 let mut skip=std::collections::HashSet::new();
 if let Some(own)=own{skip.extend(parse(&transform_wkb(own,target,4326)?)?.coords_iter().map(key));}
 Ok(parse(wkb)?.coords_iter().filter(|c|skip.insert(key(*c))).filter_map(|c|ovg_spatial::transform_national(4326,target,Coord2D::new(c.x,c.y)).ok().map(|p|[p.x,p.y])).collect())
}
/// Reproject one stored geometry (SPEC 101 FR-003): `transform_wkb`, and a geometry that was
/// valid must stay valid. Already-invalid input is carried over unchanged in shape, as QGIS does.
pub fn reproject_wkb(wkb:&[u8],source:u32,target:u32)->Result<Vec<u8>,Error>{
 use geo::algorithm::Validation;
 let g=parse(wkb)?;
 let out=national(&g,source,target)?;
 if g.is_valid()&&!out.is_valid(){return Err(Error::Spatial("GEOMETRY_BECAME_INVALID".into()));}
 ovg_spatial::encode_wkb(&out,None).map_err(|_|Error::InvalidBatch)
}
pub fn vn2000_native(source:u32,target:u32,x:f64,y:f64)->Result<[f64;2],Error>{
 let p=project_native_vn2000(source,target,Coord2D::new(x,y)).map_err(|e|Error::Spatial(e.to_string()))?;Ok([p.x,p.y])
}

/// Same-datum catalog: registered projected definitions, not permission to
/// apply a WGS84 datum transformation or proof of cadastral suitability.
pub fn native_vn2000_catalog()->serde_json::Value{
 let geographic=ovg_core::crs::native_storage_profile_wire(4756);
 let zones:Vec<_>=ovg_core::crs::NATIVE_VN2000_ZONES.iter().map(|z|{
  serde_json::json!({"code":z.code,"central_meridian":z.central_meridian,"scale_factor":z.scale_factor,
   "bounds":z.bounds,"profile":ovg_core::crs::native_storage_profile_wire(z.code)})
 }).collect();
 serde_json::json!({"registry_version":registry_version(),"geographic":geographic,"zones":zones})
}

#[cfg(test)]
mod native_catalog_tests{
 use super::*;
 #[test]
 fn catalog_preserves_registry_and_separates_datums(){
  let catalog=native_vn2000_catalog();
  let zones=catalog["zones"].as_array().unwrap();
  assert_eq!(zones.len(),ovg_core::crs::NATIVE_VN2000_ZONES.len());
  assert_eq!(catalog["geographic"]["code"],4756);
  assert!(zones.iter().all(|z|z["profile"]["datum"]=="Vietnam 2000"));
  let xy=vn2000_native(4756,9212,106.92,14.26).unwrap();
  let back=vn2000_native(9212,4756,xy[0],xy[1]).unwrap();
  assert!((back[0]-106.92).abs()<1e-8&&(back[1]-14.26).abs()<1e-8);
  assert!(vn2000_native(4326,9212,106.92,14.26).is_err());
  assert!(vn2000_native(4756,9212,105.,11.5).is_err());
 }
 #[test]
 fn layer_crs_geometry_uses_the_national_route_and_keeps_untouched_vertices(){
  let xy=|w:&[u8]|->Vec<f64>{parse(w).unwrap().coords_iter().flat_map(|c|[c.x,c.y]).collect()};
  use geo::CoordsIter;
  let parcel=crate::edit::draft("polygon",&[105.85,21.03,105.851,21.03,105.851,21.031,105.85,21.031]).unwrap();
  let native=reproject_wkb(&parcel,4326,5897).unwrap();
  let back=xy(&transform_wkb(&native,5897,4326).unwrap());
  // SC-002 round trip: 1 cm is about 9e-8 degrees.
  let worst=back.iter().zip(xy(&parcel)).map(|(a,b)|(a-b).abs()).fold(0.,f64::max);
  assert!(worst<9e-8,"{worst}");
  // One vertex outside the EPSG:6960 area refuses the whole geometry.
  let far=crate::edit::draft("polygon",&[105.85,21.03,120.0,21.03,105.851,21.031]).unwrap();
  assert!(matches!(reproject_wkb(&far,4326,5897),Err(Error::Spatial(c)) if c=="TRANSFORMATION_OUT_OF_AREA"));
  // Moving one vertex on the map keeps the other stored coordinates bit for bit.
  let mut moved=back.clone();moved[2]+=0.0001;
  let edited=xy(&edit_to_layer_crs(&crate::edit::draft("polygon",&moved[..8]).unwrap(),5897,&[native.as_slice()]).unwrap());
  let stored=xy(&native);
  for i in [0,1,4,5,6,7,8,9]{assert_eq!(edited[i].to_bits(),stored[i].to_bits(),"{i}")}
  assert_ne!(edited[2],stored[2]);
  assert_eq!(route_provenance(4326,5897).unwrap()["operation_id"],"epsg-6960-national");
 }
 /// SPEC 101 SC-002: the SPEC 086 reference points, reprojected the way Desktop Reproject does,
 /// match PostGIS/PROJ EPSG:6960 within 1 cm, and 4326 -> target -> 4326 returns within 1 cm.
 #[test]
 fn reproject_matches_postgis_reference_points_within_one_centimetre(){
  let f:serde_json::Value=serde_json::from_str(include_str!("../../ovg-spatial/tests/fixtures/vn2000_postgis_differential.json")).unwrap();
  let pair=|v:&serde_json::Value|[v[0].as_f64().unwrap(),v[1].as_f64().unwrap()];
  let point=|[x,y]:[f64;2],srid:u32,target:u32|->[f64;2]{
   let w=reproject_wkb(&ovg_spatial::encode_wkb(&geo::Geometry::Point(geo::Point::new(x,y)),None).unwrap(),srid,target).unwrap();
   [f64::from_le_bytes(w[5..13].try_into().unwrap()),f64::from_le_bytes(w[13..21].try_into().unwrap())]
  };
  // 1 cm: metres for projected CRSs, about 9e-8 degrees for geographic ones.
  let close=|a:[f64;2],b:[f64;2],tol:f64|(a[0]-b[0]).abs()<=tol&&(a[1]-b[1]).abs()<=tol;
  let points=f["points"].as_array().unwrap();
  assert_eq!(points.len(),39);
  for p in points{
   let (zone,wgs)=(u32::try_from(p["epsg"].as_u64().unwrap()).unwrap(),pair(&p["wgs84_input"]));
   let projected=point(wgs,4326,zone);
   assert!(close(projected,pair(&p["wgs84_input_to_projected"]),0.01),"{}: {projected:?}",p["id"]);
   assert!(close(point(wgs,4326,4756),pair(&p["wgs84_input_to_vn2000_pipeline_6960"]),9e-8),"{} 4756",p["id"]);
   assert!(close(point(projected,zone,4326),wgs,9e-8),"{} round trip",p["id"]);
   for target in [3857,4756,32648,32649]{
    // Each UTM zone has its own area of use; a point outside it is refused, not tested here.
    let [x0,_,x1,_]=route_area(target).unwrap();
    if target>32000&&!(x0..=x1).contains(&wgs[0]){continue}
    assert!(close(point(point(wgs,4326,target),target,4326),wgs,9e-8),"{} via {target}",p["id"]);
   }
  }
 }
}
