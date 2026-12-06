//! Shapefile, KML/KMZ, CSV, FlatGeobuf and GeoParquet through the shared pure-Rust
//! `ovg-formats` crate, without GDAL. The store is WGS 84: a source CRS comes from the
//! file or an explicit choice, and every coordinate goes through the approved portable
//! transform with a round-trip check. DXF export reuses the shared R2010 writer.
use super::*;
use crate::unified::{self,Unified};
use ovg_formats::{Feature,Format,Geometry};
use std::path::Path;

const IMPORT:&[&str]=&["shp","zip","kml","kmz","csv","tsv","txt","fgb","parquet"];
type UResult<T>=Result<T,&'static str>;

fn reproject(g:&Geometry,source:u32,target:u32)->UResult<Geometry>{
 use ovg_spatial::{Coord2D,PortableTransformKernel,TransformBackend};
 if source==target{return Ok(g.clone())}
 let kernel=PortableTransformKernel::new();
 let tolerance=if source==4326||source==4756{1e-7}else{0.02};
 g.map(&mut |[x,y]|{
  let q=kernel.transform_point(source,target,Coord2D::new(x,y)).ok()?;
  let back=kernel.transform_point(target,source,q).ok()?;
  ((back.x-x).abs()<=tolerance&&(back.y-y).abs()<=tolerance&&q.x.is_finite()&&q.y.is_finite()).then_some([q.x,q.y])
 }).ok_or("CRS_OPERATION_NOT_APPROVED")
}

impl Unified{
 /// One new layer, all or nothing. A file without a CRS needs `epsg`; a conflicting choice is refused.
 pub fn import_file(&self,h:Uuid,path:&Path,name:&str,expected:u64,epsg:Option<u32>,encoding:Option<&str>)->UResult<Value>{
  use ovg_project_store::{bulk_import::BulkRow,Error,Image};
  self.with(h,|_|Ok(()))?;
  let data=ovg_formats::read_path(path,encoding).map_err(|e|e.code)?;
  if data.features.is_empty(){return Err("EMPTY_LAYER")}
  let declared=data.epsg.map(|c|u32::try_from(c).map_err(|_|"CRS_UNSUPPORTED")).transpose()?;
  let source=match (declared,epsg){
   (Some(file),Some(chosen)) if file!=chosen=>return Err("CRS_DECLARATION_CONFLICT"),
   (Some(code),_)|(None,Some(code))=>code,
   (None,None)=>return Err("EXPLICIT_CRS_REQUIRED"),
  };
  let rows=data.features.iter().map(|f|->Result<BulkRow,Error>{
   let g=reproject(&f.geometry,source,4326).map_err(|_|Error::Invalid)?;
   let wkb=unified::geo(g.to_geojson()).map_err(|_|Error::Invalid)?;
   Ok(BulkRow{id:Uuid::new_v4(),image:Image{wkb,attributes:Value::Object(f.properties.clone())}})
  });
  let r=self.with(h,|s|s.import_layer_stream(Uuid::new_v4(),Uuid::new_v4(),name,expected,rows,&AtomicBool::new(false)).map_err(unified::err))?;
  Ok(serde_json::json!({"layer":r.layer,"revision":r.revision.to_string(),"count":r.count,"digest":r.digest,"skipped":data.skipped,"source_epsg":source}))
 }
 /// `format` is a file extension: zip (Shapefile), kml, kmz, csv, fgb, parquet or dxf.
 pub fn export_file(&self,h:Uuid,layer:Uuid,path:&Path,expected:u64,format:&str,epsg:u32)->UResult<u64>{
  use std::io::Write;
  if format=="dxf"&&matches!(epsg,4326|4756){return Err("DXF_PROJECTED_CRS_REQUIRED")}
  let kind=(format!="dxf").then(||Format::from_extension(format).ok_or("UNSUPPORTED_FORMAT")).transpose()?;
  self.with(h,|s|{
   let name=s.catalog().map_err(unified::err)?.layers.into_iter().find(|l|l.id==layer).ok_or("INVALID_LAYER")?.name;
   let mut features=Vec::new();let mut after=0;
   loop{
    let page=s.query(layer,[-180.,-90.,180.,90.],after,100,expected).map_err(unified::err)?;
    for r in page.rows{
     let g=Geometry::from_wkb(&r.image.wkb).ok_or("INVALID_GEOMETRY")?;
     let properties=r.image.attributes.as_object().cloned().unwrap_or_default();
     features.push(Feature{geometry:reproject(&g,4326,epsg)?,properties});
     if features.len()>ovg_formats::MAX_FEATURES{return Err("RESOURCE_LIMIT")}
    }
    match page.next{Some(n) if n>after=>after=n,Some(_)=>return Err("INVALID_CURSOR"),None=>break}
   }
   let epsg_i32=i32::try_from(epsg).map_err(|_|"CRS_UNSUPPORTED")?;
   let bytes=match kind{Some(k)=>ovg_formats::write(k,&name,&features,epsg_i32),None=>ovg_formats::dxf::write_layer(&name,&features)}.map_err(|e|e.code)?;
   let mut stage=tempfile::NamedTempFile::new_in(path.parent().ok_or("INVALID_STORAGE")?).map_err(|_|"STORAGE_UNAVAILABLE")?;
   stage.write_all(&bytes).and_then(|_|stage.as_file().sync_all()).map_err(|_|"STORAGE_UNAVAILABLE")?;
   stage.persist_noclobber(path).map_err(|_|"DESTINATION_UNAVAILABLE")?;
   Ok(features.len() as u64)
  })
 }
}

#[tauri::command]
pub async fn unified_import_file(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,name:String,expected:String,epsg:Option<u32>,encoding:Option<String>)->Reply<Option<Value>>{
 let app=window.app_handle().clone();
 unified::work(window,u.inner().clone(),move|s|{
  s.with(handle,|_|Ok(()))?;
  let Some(file)=app.dialog().file().add_filter("Shapefile, KML/KMZ, CSV, FlatGeobuf, GeoParquet",IMPORT).blocking_pick_file() else{return Ok(None)};
  let path=file.into_path().map_err(|_|"INVALID_STORAGE")?;
  s.import_file(handle,&path,&name,unified::number(&expected)?,epsg,encoding.as_deref()).map(Some)
 }).await
}
#[tauri::command]
pub async fn unified_export_file(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,layer:Uuid,expected:String,format:String,epsg:Option<u32>)->Reply<Option<u64>>{
 if !matches!(format.as_str(),"zip"|"kml"|"kmz"|"csv"|"fgb"|"parquet"|"dxf"){trusted(&window)?;return Err("UNSUPPORTED_FORMAT".into())}
 let app=window.app_handle().clone();
 unified::work(window,u.inner().clone(),move|s|{
  let Some(file)=app.dialog().file().add_filter(format.to_ascii_uppercase(),&[format.as_str()]).set_file_name(format!("layer.{format}")).blocking_save_file() else{return Ok(None)};
  let path=file.into_path().map_err(|_|"INVALID_STORAGE")?;
  if path.extension().and_then(|x|x.to_str())!=Some(format.as_str()){return Err("UNSUPPORTED_FORMAT")}
  s.export_file(handle,layer,&path,unified::number(&expected)?,&format,epsg.unwrap_or(4326)).map(Some)
 }).await
}

#[cfg(test)]
mod tests{
 use super::*;
 fn project()->(tempfile::TempDir,Unified,Uuid){
  let d=tempfile::tempdir().unwrap();let u=Unified::new(d.path().join("projects")).unwrap();
  let h=u.open(u.create().unwrap().id).unwrap().handle;(d,u,h)
 }
 #[test]fn csv_needs_explicit_crs_and_imports_all_or_nothing(){
  let (d,u,h)=project();let p=d.path().join("diem.csv");
  std::fs::write(&p,"ten,WKT\nGiếng,POINT (106.7 10.8)\nCầu,\"LINESTRING (106 10, 107 11)\"\n").unwrap();
  assert_eq!(u.import_file(h,&p,"csv",1,None,None).unwrap_err(),"EXPLICIT_CRS_REQUIRED");
  assert_eq!(u.import_file(h,&p,"csv",1,Some(4326),None).unwrap()["count"],2);
  std::fs::write(&p,"ten,WKT\nA,POINT (1 2)\nB,POINT (oops)\n").unwrap();
  assert!(u.import_file(h,&p,"bad",2,Some(4326),None).is_err());
  assert_eq!(u.with(h,|s|s.revision().map_err(unified::err)).unwrap(),2);
  u.shutdown().unwrap();
 }
 #[test]fn shapefile_round_trips_and_exports_every_format(){
  let (d,u,h)=project();
  let feature=|v:Value,ten:&str|Feature{geometry:Geometry::from_geojson(&v).unwrap(),properties:serde_json::json!({"ten":ten}).as_object().unwrap().clone()};
  let source=[feature(serde_json::json!({"type":"Polygon","coordinates":[[[106.7,10.8],[106.71,10.8],[106.71,10.81],[106.7,10.8]]]}),"Thửa 1"),
   feature(serde_json::json!({"type":"MultiPolygon","coordinates":[[[[106.8,10.8],[106.81,10.8],[106.81,10.81],[106.8,10.8]]],[[[106.9,10.8],[106.91,10.8],[106.91,10.81],[106.9,10.8]]]]}),"Thửa 2")];
  let zip=d.path().join("thua.zip");std::fs::write(&zip,ovg_formats::write(Format::ShapefileZip,"thua",&source,4326).unwrap()).unwrap();
  let r=u.import_file(h,&zip,"Thửa",1,None,None).unwrap();assert_eq!(r["count"],2);assert_eq!(r["source_epsg"],4326);
  let layer=Uuid::parse_str(r["layer"].as_str().unwrap()).unwrap();
  for (format,epsg) in [("zip",4326),("kml",4326),("kmz",4326),("csv",4326),("fgb",3857),("parquet",4326),("dxf",3857)]{
   let out=d.path().join(format!("out.{format}"));
   assert_eq!(u.export_file(h,layer,&out,2,format,epsg).unwrap(),2,"{format}");
   assert!(u.export_file(h,layer,&out,2,format,epsg).is_err(),"no clobber {format}");
   if format=="dxf"{assert_eq!(String::from_utf8(std::fs::read(&out).unwrap()).unwrap().matches("\nLWPOLYLINE\n").count(),3);continue}
   let back=ovg_formats::read_path(&out,None).unwrap();assert_eq!(back.features.len(),2,"{format}");
   assert!(back.features.iter().any(|f|f.properties["ten"]=="Thửa 2"&&f.geometry.kind()=="MultiPolygon"),"{format}");
  }
  // A Web Mercator FlatGeobuf comes back to WGS 84 within the round-trip tolerance.
  let r=u.import_file(h,&d.path().join("out.fgb"),"FGB",2,None,None).unwrap();assert_eq!(r["source_epsg"],3857);
  assert_eq!(u.import_file(h,&d.path().join("out.fgb"),"FGB",3,Some(4326),None).unwrap_err(),"CRS_DECLARATION_CONFLICT");
  assert_eq!(u.export_file(h,layer,&d.path().join("x.dxf"),3,"dxf",4326).unwrap_err(),"DXF_PROJECTED_CRS_REQUIRED");
  u.shutdown().unwrap();
 }
}
