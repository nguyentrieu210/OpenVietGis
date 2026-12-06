//! Shared session resource adapters in the unified workbench. No persistent source paths.
use super::*;
use unified::{Unified,work};
use serde::Serialize;
use std::path::Path;
type R<T>=Result<T,&'static str>;
pub enum Asset{
 Cad(crate::resource_files::Cad),Las(crate::resource_files::Las),Cloud(crate::compressed_points::Cloud),
 Glb(crate::resource_files::Glb),Tiles(crate::local_tiles::LocalTiles),Raster(ovg_local_storage::mbtiles::Archive,tempfile::NamedTempFile),
 #[cfg(feature="native-ogr")] Tiff(ovg_native_providers::ogr::RasterSource)
}
#[derive(Serialize,Clone)]
pub struct Info{pub id:Uuid,pub kind:String,pub count:u64,pub epsg:Option<u32>,pub metadata:Value}
pub struct Entry{pub info:Info,pub asset:Asset}
impl Entry{
 pub fn open(path:&Path,kind:&str,epsg:Option<u32>)->R<Self>{
  let asset=match kind{
   "cad" if epsg==Some(4326)=>Asset::Cad(crate::resource_files::Cad::open(path)?),
   "las" if epsg.is_some_and(|n|n>0)=>Asset::Las(crate::resource_files::Las::open(path)?),
   "laz"|"copc" if epsg.is_some_and(|n|n>0)=>Asset::Cloud(crate::compressed_points::Cloud::open(path,kind=="copc")?),
   "glb" if epsg.is_none()=>Asset::Glb(crate::resource_files::Glb::open(path)?),
   "tiles3d" if epsg.is_none()=>Asset::Tiles(crate::local_tiles::LocalTiles::open(path)?),
   "mbtiles" if epsg.is_none()=>{
    let staged=crate::gpkg_import::sqlite_snapshot(path,512*1024*1024)?;
    let archive=ovg_local_storage::mbtiles::Archive::open(staged.path()).map_err(|_|"INVALID_MBTILES")?;
    Asset::Raster(archive,staged)
   }
   #[cfg(feature="native-ogr")]
   "tiff" if epsg.is_none()=>Asset::Tiff(ovg_native_providers::ogr::RasterSource::open(path)?),
   _=>return Err("UNSUPPORTED_FORMAT_OR_CRS")
  };
  let (count,metadata,epsg)=match &asset{
   Asset::Cad(a)=>(a.count(),Value::Null,epsg),Asset::Las(a)=>(a.count(),Value::Null,epsg),
   Asset::Cloud(a)=>{
    let metadata=epsg.and_then(|n|a.scene_metadata(n)).map(|v|serde_json::json!({"copc_scene":v})).unwrap_or(Value::Null);
    (a.count(),metadata,epsg)
   },Asset::Glb(a)=>(a.len(),Value::Null,None),
   Asset::Tiles(a)=>(a.count(),serde_json::json!({"tileset":a.manifest()}),None),
   Asset::Raster(..)=>(0,Value::Null,Some(3857)),
   #[cfg(feature="native-ogr")]
   Asset::Tiff(a)=>(0,serde_json::to_value(&a.info).map_err(|_|"INVALID_RASTER")?,a.info.epsg)
  };
  Ok(Self{info:Info{id:Uuid::new_v4(),kind:kind.into(),count,epsg,metadata},asset})
 }
}
#[tauri::command]
pub async fn unified_asset_open(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,kind:String,epsg:Option<u32>)->Reply<Option<Info>>{
 let app=window.app_handle().clone();
 work(window,u.inner().clone(),move|s|{
  s.with(handle,|_|Ok(()))?;
  let (name,ext):(&str,&[&str])=match kind.as_str(){
   "cad"=>("DXF WGS84 XY",&["dxf"]),"las"=>("LAS",&["las"]),"laz"|"copc"=>("LAZ / COPC",&["laz"]),
   "tiles3d"=>("Local 3D Tiles 1.1 ZIP",&["zip"]),
   "glb"=>("Self-contained GLB",&["glb"]),"mbtiles"=>("Raster MBTiles",&["mbtiles"]),
   #[cfg(feature="native-ogr")] "tiff"=>("GeoTIFF",&["tif","tiff"]),
   _=>return Err("UNSUPPORTED_FORMAT")
  };
  let Some(file)=app.dialog().file().add_filter(name,ext).blocking_pick_file() else{return Ok(None)};
  let path=file.into_path().map_err(|_|"INVALID_STORAGE")?;
  s.open_asset(handle,&path,&kind,epsg).map(Some)
 }).await
}
#[tauri::command]
pub async fn unified_asset_close(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,id:Uuid)->Reply<()>{
 work(window,u.inner().clone(),move|s|s.close_asset(handle,id)).await
}
#[tauri::command]
pub async fn unified_asset_read(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,id:Uuid,chunk:u32,bbox:Option<[f64;4]>,bounds:Option<[f64;6]>,level:Option<i32>,tile:Option<[u32;3]>,band:Option<usize>,pixel:Option<[usize;4]>,shape:Option<[usize;2]>)->Reply<tauri::ipc::Response>{
 let b=work(window,u.inner().clone(),move|s|s.with_asset(handle,id,|e|{
  let b=match &mut e.asset{
   Asset::Cad(a)=>a.viewport(bbox.ok_or("BBOX_REQUIRED")?)?,
   Asset::Las(a)=>a.chunk(chunk)?,
   Asset::Cloud(a)=>if let Some(b)=bounds{a.query(b,level.ok_or("LOD_REQUIRED")?)?}else{a.chunk(chunk)?},
   Asset::Glb(a)=>a.bytes(),
   Asset::Tiles(_)=>return Err("TILESET_USE_REVISION_SCENE_READ"),
   Asset::Raster(a,_)=>{
    let [z,x,y]=tile.ok_or("TILE_REQUIRED")?;
    if z>22||x>=(1u32<<z)||y>=(1u32<<z){return Err("INVALID_TILE")}
    let b=a.tile(z as u8,x,y).map_err(|_|"INVALID_TILE")?.ok_or("TILE_NOT_FOUND")?;
    if b.len()<33||b.len()>4*1024*1024||b[..8]!=[137,80,78,71,13,10,26,10]||&b[12..16]!=b"IHDR"{return Err("INVALID_TILE")}
    let w=u32::from_be_bytes(b[16..20].try_into().map_err(|_|"INVALID_TILE")?);let h=u32::from_be_bytes(b[20..24].try_into().map_err(|_|"INVALID_TILE")?);
    if !matches!(w,256|512)||h!=w{return Err("INVALID_TILE")}b
   },
   #[cfg(feature="native-ogr")]
   Asset::Tiff(a)=>a.window(band.ok_or("BAND_REQUIRED")?,pixel.ok_or("WINDOW_REQUIRED")?,shape.ok_or("SHAPE_REQUIRED")?)?
  };
  if b.len()>4*1024*1024{return Err("RESOURCE_LIMIT")}Ok(b)
 })).await?;
 Ok(tauri::ipc::Response::new(b))
}

#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn cad_grant_scope_and_close(){
  let d=tempfile::tempdir().unwrap();let path=d.path().join("point.dxf");
  std::fs::write(&path,"0\nSECTION\n2\nENTITIES\n0\nPOINT\n5\nAB\n8\nSurvey\n10\n106\n20\n11\n0\nENDSEC\n0\nEOF\n").unwrap();
  let u=Unified::new(d.path().join("projects")).unwrap();
  let a=u.open(u.create().unwrap().id).unwrap();let b=u.open(u.create().unwrap().id).unwrap();
  let info=u.open_asset(a.handle,&path,"cad",Some(4326)).unwrap();assert_eq!(info.count,1);
  assert!(u.with_asset(b.handle,info.id,|_|Ok(())).is_err());
  assert!(u.with_asset(a.handle,info.id,|e|match &e.asset{Asset::Cad(c)=>c.viewport([105.,10.,107.,12.]),_=>Err("INVALID_ASSET")}).is_ok());
  u.close(a.handle).unwrap();assert!(u.with_asset(a.handle,info.id,|_|Ok(())).is_err());u.shutdown().unwrap();
 }
}

pub fn filename(kind:&str)->R<&'static str>{Ok(match kind{
 "cad"=>"source.dxf","las"=>"source.las","laz"|"copc"=>"source.laz","glb"=>"source.glb","tiles3d"=>"source.zip","mbtiles"=>"source.mbtiles","tiff"=>"source.tif",_=>return Err("UNSUPPORTED_FORMAT")
})}
#[tauri::command]
pub async fn unified_asset_attach(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,kind:String,epsg:Option<u32>,expected:String)->Reply<Option<ovg_project_store::asset_store::AssetMeta>>{
 let app=window.app_handle().clone();
 work(window,u.inner().clone(),move|s|{
  s.with(handle,|_|Ok(()))?;
  let ext=filename(&kind)?.split('.').last().ok_or("UNSUPPORTED_FORMAT")?;
  let filters=if kind=="tiff"{vec!["tif","tiff"]}else{vec![ext]};
  let Some(file)=app.dialog().file().add_filter("Project asset (copy)",&filters).blocking_pick_file() else{return Ok(None)};
  let path=file.into_path().map_err(|_|"INVALID_STORAGE")?;
  s.attach_asset(handle,&path,&kind,epsg,unified::number(&expected)?).map(Some)
 }).await
}
#[tauri::command]
pub async fn unified_asset_list(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid)->Reply<Vec<ovg_project_store::asset_store::AssetMeta>>{
 work(window,u.inner().clone(),move|s|s.with(handle,|store|store.assets().map_err(|_|"STORE_QUERY_FAILED"))).await
}
#[tauri::command]
pub async fn unified_asset_reopen(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,id:Uuid)->Reply<Info>{
 work(window,u.inner().clone(),move|s|s.reopen_asset(handle,id)).await
}
#[tauri::command]
pub async fn unified_asset_detach(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,id:Uuid,expected:String)->Reply<String>{
 work(window,u.inner().clone(),move|s|Ok(s.detach_asset(handle,id,unified::number(&expected)?)?.to_string())).await
}
#[tauri::command]
pub async fn unified_import_ndjson(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,name:String,expected:String)->Reply<Option<Value>>{
 let app=window.app_handle().clone();
 work(window,u.inner().clone(),move|s|{
  s.with(handle,|_|Ok(()))?;
  let Some(file)=app.dialog().file().add_filter("NDJSON WGS84 features",&["ndjson","geojsonl","jsonl"]).blocking_pick_file() else{return Ok(None)};
  let path=file.into_path().map_err(|_|"INVALID_STORAGE")?;
  let r=s.import_ndjson(handle,&path,&name,unified::number(&expected)?)?;
  Ok(Some(serde_json::json!({"layer":r.layer,"revision":r.revision.to_string(),"count":r.count,"digest":r.digest})))
 }).await
}

#[cfg(test)]
mod durable_tests{
 use super::*;
 #[test]fn persistent_asset_reopens_after_backup_and_source_deletion(){
  let d=tempfile::tempdir().unwrap();let p=d.path().join("a.dxf");
  std::fs::write(&p,"0\nSECTION\n2\nENTITIES\n0\nPOINT\n5\nAB\n8\nSurvey\n10\n106\n20\n11\n0\nENDSEC\n0\nEOF\n").unwrap();
  let u=Unified::new(d.path().join("projects")).unwrap();let a=u.open(u.create().unwrap().id).unwrap();
  let asset=u.attach_asset(a.handle,&p,"cad",Some(4326),1).unwrap();
  std::fs::remove_file(&p).unwrap();
  let backup=d.path().join("backup.sqlite");
  u.with(a.handle,|s|s.backup_copy(&backup,2,&AtomicBool::new(false)).map_err(|_|"BACKUP_FAILED")).unwrap();
  u.close(a.handle).unwrap();let b=u.open(u.restore(&backup).unwrap().id).unwrap();
  let info=u.reopen_asset(b.handle,asset.id).unwrap();assert_eq!(info.count,1);
  assert_eq!(u.detach_asset(b.handle,asset.id,2).unwrap(),3);
  assert!(u.reopen_asset(b.handle,asset.id).is_err());u.shutdown().unwrap();
 }
 #[test]fn ndjson_stream_all_or_nothing(){
  let d=tempfile::tempdir().unwrap();let u=Unified::new(d.path().join("projects")).unwrap();let a=u.open(u.create().unwrap().id).unwrap();
  let path=d.path().join("features.ndjson");
  let feature=serde_json::json!({"type":"Feature","geometry":{"type":"Point","coordinates":[106.,11.]},"properties":{"name":"A"}});
  std::fs::write(&path,format!("{}\ninvalid\n",feature)).unwrap();
  assert!(u.import_ndjson(a.handle,&path,"bulk",1).is_err());
  assert_eq!(u.with(a.handle,|s|s.revision().map_err(|_|"FAILED")).unwrap(),1);
  std::fs::write(&path,format!("{}\n{}\n",feature,feature)).unwrap();
  let r=u.import_ndjson(a.handle,&path,"bulk",1).unwrap();assert_eq!(r.count,2);assert_eq!(r.revision,2);
  u.shutdown().unwrap();
 }
}

#[tauri::command]
pub async fn unified_scene_asset(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,id:Uuid,expected:String,chunk:u32,request_id:Uuid,bounds:Option<[f64;6]>,level:Option<i32>,copc_view:Option<crate::compressed_points::copc_scene::Request>)->Reply<tauri::ipc::Response>{
 trusted(&window)?;let read=ReadPermit::acquire(request_id)?;
 let slot=tokio::select!{p=READ_SLOTS.get_or_init(||tokio::sync::Semaphore::new(4)).acquire()=>p.map_err(|_|"SESSION_FAILED".to_owned())?,_=read.token.notify.notified()=>return Err("CANCELLED".into())};
 let bytes=work(window,u.inner().clone(),move|s|{
  let _slot=slot;if read.token.flag.load(Ordering::Acquire){return Err("CANCELLED")}
  let b=s.with_asset_revision(handle,id,unified::number(&expected)?,|e|{
   if let Some(request)=copc_view{
    if chunk!=0||bounds.is_some()||level.is_some()||e.info.kind!="copc"{return Err("INVALID_COPC_CAMERA_QUERY")}
    let epsg=e.info.epsg.ok_or("COPC_CRS_UNSUPPORTED")?;
    return match &mut e.asset{Asset::Cloud(a)=>a.scene_view(epsg,request,&read.token.flag),_=>Err("SCENE_ASSET_UNSUPPORTED")};
   }
   if bounds.is_some()||level.is_some(){
    let b=bounds.ok_or("BBOX_REQUIRED")?;let l=level.ok_or("LOD_REQUIRED")?;
    if chunk!=0||e.info.kind!="copc"||e.info.epsg!=Some(4326)||b.iter().any(|v|!v.is_finite())||b[0]< -180.||b[3]>180.||b[1]< -85.||b[4]>85.||b[2]< -12000.||b[5]>100000.||b[3]-b[0]>4.00000002||b[4]-b[1]>4.00000002{return Err("INVALID_COPC_CAMERA_QUERY")}
    return match &e.asset{Asset::Cloud(a)=>a.query_lod(b,l,&read.token.flag),_=>Err("SCENE_ASSET_UNSUPPORTED")}
   }
   match &mut e.asset{
   Asset::Glb(a) if chunk==0=>Ok(a.bytes()),
   Asset::Tiles(a)=>a.read(chunk,&read.token.flag),
   Asset::Las(a) if e.info.epsg==Some(4326)=>a.chunk(chunk),
   Asset::Cloud(a) if e.info.epsg==Some(4326)=>a.chunk(chunk),
   _=>Err("SCENE_ASSET_UNSUPPORTED")
  }})?;
  if read.token.flag.load(Ordering::Acquire){return Err("CANCELLED")}if b.len()>4*1024*1024{return Err("RESOURCE_LIMIT")}Ok(b)
 }).await?;Ok(tauri::ipc::Response::new(bytes))
}
#[tauri::command]
pub async fn unified_render_raster(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,id:Uuid,expected:String,z:u8,x:u32,y:u32,band:Option<usize>,stretch:Option<[f64;2]>,request_id:Uuid)->Reply<tauri::ipc::Response>{
 trusted(&window)?;let read=ReadPermit::acquire(request_id)?;
 let slot=tokio::select!{p=READ_SLOTS.get_or_init(||tokio::sync::Semaphore::new(4)).acquire()=>p.map_err(|_|"SESSION_FAILED".to_owned())?,_=read.token.notify.notified()=>return Err("CANCELLED".into())};
 let bytes=work(window,u.inner().clone(),move|s|{
  let _slot=slot;if read.token.flag.load(Ordering::Acquire){return Err("CANCELLED")}
  if z>22||x>=1u32<<z||y>=1u32<<z{return Err("INVALID_TILE")}
  let b=s.with_asset_revision(handle,id,unified::number(&expected)?,|e|match &e.asset{
   Asset::Raster(a,_) if band.is_none()&&stretch.is_none()=>a.tile(z,x,y).map_err(|_|"INVALID_TILE")?.ok_or("TILE_NOT_FOUND"),
   #[cfg(feature="native-ogr")] Asset::Tiff(a)=>a.map_tile(band.ok_or("BAND_REQUIRED")?,z,x,y,stretch.ok_or("STRETCH_REQUIRED")?,&read.token.flag),
   _=>Err("INVALID_ASSET")
  })?;
  if read.token.flag.load(Ordering::Acquire){return Err("CANCELLED")}
  if b.len()<33||b.len()>4*1024*1024||b[..8]!=[137,80,78,71,13,10,26,10]||&b[12..16]!=b"IHDR"{return Err("INVALID_TILE")}
  let w=u32::from_be_bytes(b[16..20].try_into().unwrap());let h=u32::from_be_bytes(b[20..24].try_into().unwrap());if !matches!(w,256|512)||h!=w{return Err("INVALID_TILE")}Ok(b)
 }).await?;Ok(tauri::ipc::Response::new(bytes))
}
#[tauri::command]
pub async fn unified_tiff_tile(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,id:Uuid,band:usize,z:u8,x:u32,y:u32,stretch:[f64;2],request_id:Uuid)->Reply<tauri::ipc::Response>{
 #[cfg(feature="native-ogr")]{
  trusted(&window)?;let read=ReadPermit::acquire(request_id)?;
  let slot=tokio::select!{
   p=READ_SLOTS.get_or_init(||tokio::sync::Semaphore::new(4)).acquire()=>p.map_err(|_|"SESSION_FAILED".to_owned())?,
   _=read.token.notify.notified()=>return Err("CANCELLED".into())
  };
  let b=work(window,u.inner().clone(),move|s|{
   let _slot=slot;
   s.with_asset(handle,id,|e|match &e.asset{
    Asset::Tiff(a)=>a.map_tile(band,z,x,y,stretch,&read.token.flag),_=>Err("INVALID_ASSET")
   })
  }).await?;
  Ok(tauri::ipc::Response::new(b))
 }
 #[cfg(not(feature="native-ogr"))]{let _=(u,handle,id,band,z,x,y,stretch,request_id);trusted(&window)?;Err("NATIVE_OGR_NOT_LINKED".into())}
}
#[derive(serde::Deserialize)]
pub struct GroundRequest{pub gsd:f64,pub tolerance:f64,pub object:f64,pub dtm:bool,pub las:bool}
#[derive(Serialize,Debug)]
pub struct GroundReceipt{pub points:u64,pub ground:Option<u64>,pub width:u32,pub height:u32,pub accepted:u64,pub rejected:u64,pub unsupported:u64}
const MAX_GROUND_POINTS:u64=50_000_000;
fn stage(path:&Path)->R<tempfile::NamedTempFile>{tempfile::NamedTempFile::new_in(path.parent().ok_or("INVALID_STORAGE")?).map_err(|_|"STORAGE_UNAVAILABLE")}
/// PMF ground classification of a LAS/LAZ asset in two streaming passes: ground grid
/// (DTM GeoTIFF), then per-point classes into LAS 1.2. Outputs persist only if every step passes.
/// `open` yields an independent reader per pass.
pub fn ground_run(mut open:impl FnMut()->R<las::Reader>,epsg:u32,q:&GroundRequest,dtm:Option<&Path>,out:Option<&Path>,cancel:&AtomicBool)->R<GroundReceipt>{
 use ovg_processing::photogrammetry::{geotiff,las_export as le,pmf,point_ground as pg};
 use std::io::Write as _;
 if !pg::metric_crs(epsg){return Err("GROUND_CRS_METRIC_REQUIRED")}
 if !(0.1..=100.).contains(&q.gsd)||!(0.01..=10.).contains(&q.tolerance)||!(q.gsd..=2000.).contains(&q.object)||(dtm.is_none()&&out.is_none()){return Err("INVALID_GROUND_REQUEST")}
 let stop=||cancel.load(Ordering::Acquire);
 let mut r=open()?;
 let (count,b,t,deep)={let h=r.header();(h.number_of_points(),h.bounds(),*h.transforms(),(8..=15).any(|n|h.number_of_points_by_return(n).is_some_and(|c|c>0)))};
 if count==0||count>MAX_GROUND_POINTS{return Err("RESOURCE_LIMIT")}
 // LAS 1.2 format 2 holds returns 1-7 and classes 0-31: refuse from the header, else at the first such point in pass 1.
 let las12=|p:&las::Point|p.return_number<=7&&p.number_of_returns<=7&&(p.is_overlap||u8::from(p.classification)<=31);
 if out.is_some()&&deep{return Err("LAS12_ATTRIBUTE_RANGE")}
 let mut failed=None;
 let points=std::iter::from_fn(||loop{match r.read_point(){
  Ok(Some(p)) if out.is_some()&&!las12(&p)=>{failed=Some("LAS12_ATTRIBUTE_RANGE");return None}
  Ok(Some(p)) if pg::noise(u8::from(p.classification))=>continue,
  Ok(Some(p))=>return Some([p.x,p.y,p.z]),Ok(None)=>return None,
  Err(_)=>{failed=Some("INVALID_POINT_CLOUD");return None}
 }});
 // PDAL-style PMF defaults; the window covers the largest object to remove.
 let policy=pg::Policy{gsd:q.gsd,tolerance_m:q.tolerance,max_cells:4_000_000,max_points:count,
  pmf:pmf::Policy{max_radius:(q.object/q.gsd/2.).ceil().clamp(1.,256.) as u16,initial_threshold_m:0.15,slope:1.,max_threshold_m:2.5,max_work_bytes:256<<20,max_cell_passes:1<<31}};
 let g=pg::analyse(points,[b.min.x,b.min.y],[b.max.x,b.max.y],policy,stop);
 // A read failure ends pass 1 early; report it, not what analyse made of the partial cloud.
 if let Some(e)=failed{return Err(e)}
 let g=g.map_err(|e|match e{
  pg::Error::Cancelled=>"CANCELLED",pg::Error::Limit=>"GROUND_GRID_LIMIT",pg::Error::NoGround=>"NO_GROUND_FOUND",pg::Error::Invalid=>"INVALID_POINT_CLOUD"})?;
 drop(r);
 let mut staged=Vec::new();
 if let Some(path)=dtm{
  let tif=geotiff::elevation(g.grid,epsg as u16,&g.dtm,256<<20).map_err(|_|"DTM_EXPORT_FAILED")?;
  let mut s=stage(path)?;s.write_all(&tif).and_then(|_|s.as_file().sync_all()).map_err(|_|"STORAGE_UNAVAILABLE")?;staged.push((s,path));
 }
 let mut ground=None;
 if let Some(path)=out{
  let mut s=stage(path)?;let mut r=open()?;let mut n=0u64;
  // The source's own per-axis transforms: every source point quantizes back into i32.
  let mut w=le::SurveyWriter::new(s.as_file_mut(),epsg as u16,[t.x.scale,t.y.scale,t.z.scale],[t.x.offset,t.y.offset,t.z.offset]).map_err(|_|"LAS_EXPORT_FAILED")?;
  for (i,p) in r.points().enumerate(){
   if i%65536==0&&stop(){return Err("CANCELLED")}
   let p=p.map_err(|_|"INVALID_POINT_CLOUD")?;
   // LAS 1.2 has no overlap bit: overlap points keep ASPRS class 12 (the reader turns 12 into 1 + flag).
   let class=if p.is_overlap{12}else{g.classify([p.x,p.y,p.z],u8::from(p.classification))};
   if class==pg::GROUND{n+=1}
   w.push(le::SurveyPoint{xyz:[p.x,p.y,p.z],intensity:p.intensity,return_number:p.return_number,returns:p.number_of_returns,class,synthetic:p.is_synthetic,key_point:p.is_key_point,withheld:p.is_withheld,rgb:p.color.map(|c|[c.red,c.green,c.blue])})
    .map_err(|e|if matches!(e,le::StreamError::Invalid){"LAS12_ATTRIBUTE_RANGE"}else{"LAS_EXPORT_FAILED"})?;
  }
  if w.finish().map_err(|_|"LAS_EXPORT_FAILED")?.points!=count{return Err("TRUNCATED_POINT_CLOUD")}
  s.as_file().sync_all().map_err(|_|"STORAGE_UNAVAILABLE")?;staged.push((s,path));ground=Some(n);
 }
 if stop(){return Err("CANCELLED")}
 // The save dialog confirmed any replacement: rename atomically onto that exact path.
 // Both or neither: a failed rename removes the outputs this run already placed.
 let mut placed=Vec::new();
 for (s,path) in staged{
  if s.persist(path).is_err(){for p in placed{let _=std::fs::remove_file(p);}return Err("DESTINATION_UNAVAILABLE")}
  placed.push(path);
 }
 Ok(GroundReceipt{points:count,ground,width:g.grid.width,height:g.grid.height,accepted:g.accepted,rejected:g.rejected,unsupported:g.unsupported})
}
#[tauri::command]
pub async fn unified_point_ground(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,id:Uuid,expected:String,request_id:Uuid,request:GroundRequest)->Reply<Option<GroundReceipt>>{
 trusted(&window)?;let read=ReadPermit::acquire(request_id)?;let app=window.app_handle().clone();
 work(window,u.inner().clone(),move|s|{
  s.with(handle,|_|Ok(()))?;
  let pick=|on:bool,label:&str,ext:&str,name:&str|->R<Option<std::path::PathBuf>>{
   if !on{return Ok(None)}
   let file=app.dialog().file().add_filter(label,&[ext]).set_file_name(name).blocking_save_file().ok_or("CANCELLED")?;
   let p=file.into_path().map_err(|_|"INVALID_STORAGE")?;
   if !p.extension().and_then(|x|x.to_str()).is_some_and(|x|x.eq_ignore_ascii_case(ext)){return Err("UNSUPPORTED_FORMAT")}Ok(Some(p))
  };
  let dtm=match pick(request.dtm,"GeoTIFF DTM","tif","dtm.tif"){Err("CANCELLED")=>return Ok(None),v=>v?};
  let las=match pick(request.las,"LAS 1.2 classified","las","classified.las"){Err("CANCELLED")=>return Ok(None),v=>v?};
  // The session lock covers only the revision check and opening one independent snapshot reader
  // per pass; the passes then run unlocked, so other projects and commands are not blocked.
  let (epsg,readers)=s.with_asset_revision(handle,id,unified::number(&expected)?,|e|{
   let epsg=e.info.epsg.ok_or("GROUND_CRS_METRIC_REQUIRED")?;
   let open=||match &e.asset{Asset::Las(a)=>a.reader(),Asset::Cloud(a)=>a.reader(),_=>Err("POINT_ASSET_REQUIRED")};
   Ok((epsg,[open()?,open()?]))
  })?;
  let mut readers=readers.into_iter();
  ground_run(||readers.next().ok_or("INVALID_POINT_CLOUD"),epsg,&request,dtm.as_deref(),las.as_deref(),&read.token.flag).map(Some)
 }).await
}
#[cfg(test)]
mod ground_tests{
 use super::*;
 #[test]fn las_ground_dtm_and_classified_export(){
  let d=tempfile::tempdir().unwrap();let src=d.path().join("cloud.las");
  let mut w=las::Writer::from_path(&src,las::Header::default()).unwrap();
  // 20 x 20 m ground at 10 m, 0.5 m spacing, a 4 x 4 m roof at 18 m and one low-noise point.
  for i in 0..40{for j in 0..40{
   let (x,y)=(f64::from(i)*0.5+0.25,f64::from(j)*0.5+0.25);let roof=(8. ..12.).contains(&x)&&(8. ..12.).contains(&y);
   w.write_point(las::Point{x:500000.+x,y:1200000.+y,z:if roof{18.}else{10.},intensity:7,return_number:1,number_of_returns:1,..Default::default()}).unwrap();
  }}
  w.write_point(las::Point{x:500005.25,y:1200005.25,z:-40.,classification:las::point::Classification::new(7).unwrap(),..Default::default()}).unwrap();
  w.close().unwrap();drop(w);
  let e=Entry::open(&src,"las",Some(32648)).unwrap();let Asset::Las(a)=&e.asset else{panic!("las asset")};
  let q=GroundRequest{gsd:1.,tolerance:0.3,object:10.,dtm:true,las:true};
  let (tif,out)=(d.path().join("dtm.tif"),d.path().join("classified.las"));
  let r=ground_run(||a.reader(),32648,&q,Some(&tif),Some(&out),&AtomicBool::new(false)).unwrap();
  assert_eq!((r.points,r.ground,r.width,r.height,r.rejected,r.unsupported),(1601,Some(1536),20,20,16,0));
  let mut back=las::Reader::from_path(&out).unwrap();assert_eq!(back.header().number_of_points(),1601);
  let mut classes=[0u32;32];
  for p in back.points(){let p=p.unwrap();classes[usize::from(u8::from(p.classification))]+=1;if p.z>0.{assert_eq!((p.intensity,p.return_number,p.number_of_returns),(7,1,1))}}
  assert_eq!((classes[2],classes[1],classes[7]),(1536,64,1));
  assert_eq!(&std::fs::read(&tif).unwrap()[..4],b"II*\0");
  // A destination the save dialog confirmed is replaced; a failed later rename removes the earlier output.
  std::fs::write(&tif,b"old").unwrap();
  ground_run(||a.reader(),32648,&q,Some(&tif),None,&AtomicBool::new(false)).unwrap();
  assert_eq!(&std::fs::read(&tif).unwrap()[..4],b"II*\0");
  let (pair,dir)=(d.path().join("pair.tif"),d.path().join("dir.las"));std::fs::create_dir(&dir).unwrap();
  assert_eq!(ground_run(||a.reader(),32648,&q,Some(&pair),Some(&dir),&AtomicBool::new(false)).unwrap_err(),"DESTINATION_UNAVAILABLE");
  assert!(!pair.exists()&&dir.is_dir());
  assert_eq!(ground_run(||a.reader(),4326,&q,Some(&d.path().join("x.tif")),None,&AtomicBool::new(false)).unwrap_err(),"GROUND_CRS_METRIC_REQUIRED");
  assert_eq!(ground_run(||a.reader(),32648,&q,Some(&d.path().join("y.tif")),None,&AtomicBool::new(true)).unwrap_err(),"CANCELLED");
  assert!(!d.path().join("y.tif").exists());
 }
 // 10 x 10 m flat cloud at UTM 48N northings, 1 cm XY and 1 mm Z scales, zero offsets.
 fn utm_cloud(path:&Path,version:(u8,u8),format:u8,point:impl Fn(u8,u8)->las::Point){
  let mut b=las::Builder::from(version);b.point_format=las::point::Format::new(format).unwrap();
  let (xy,z)=(las::Transform{scale:0.01,offset:0.},las::Transform{scale:0.001,offset:0.});
  b.transforms=las::Vector{x:xy,y:xy,z};
  let mut w=las::Writer::from_path(path,b.into_header().unwrap()).unwrap();
  for i in 0..10{for j in 0..10{w.write_point(las::Point{x:600000.+f64::from(i),y:2300000.+f64::from(j),z:5.,..point(i,j)}).unwrap()}}
  w.close().unwrap();
 }
 #[test]fn utm_scales_flags_and_las12_range(){
  let d=tempfile::tempdir().unwrap();let src=d.path().join("utm.las");
  let q=GroundRequest{gsd:1.,tolerance:0.3,object:4.,dtm:false,las:true};
  // One shared 1 mm scale would put 2 300 009 m at 2.3e9 > i32::MAX.
  utm_cloud(&src,(1,2),0,|i,j|las::Point{return_number:1,number_of_returns:1,is_withheld:i+j==0,is_synthetic:i+j==0,is_overlap:(i,j)==(1,0),..Default::default()});
  let e=Entry::open(&src,"las",Some(32648)).unwrap();let Asset::Las(a)=&e.asset else{panic!("las asset")};
  let out=d.path().join("utm-classified.las");
  let r=ground_run(||a.reader(),32648,&q,None,Some(&out),&AtomicBool::new(false)).unwrap();
  assert_eq!((r.points,r.ground),(100,Some(99)));
  let mut back=las::Reader::from_path(&out).unwrap();
  let t=*back.header().transforms();assert_eq!((t.x.scale,t.y.scale,t.z.scale),(0.01,0.01,0.001));
  let p:Vec<las::Point>=back.points().map(Result::unwrap).collect();
  assert!((p[99].y-2300009.).abs()<1e-6&&(p[99].z-5.).abs()<1e-6);
  assert!(p[0].is_withheld&&p[0].is_synthetic&&!p[0].is_overlap&&u8::from(p[0].classification)==2);
  assert!(p[10].is_overlap&&!p[10].is_withheld&&!p[11].is_overlap);
  // LAS 1.4 format 6: returns above 7 are refused from the header, classes above 31 at the first point of pass 1.
  let deep=d.path().join("deep.las");
  utm_cloud(&deep,(1,4),6,|_,_|las::Point{return_number:9,number_of_returns:9,gps_time:Some(0.),..Default::default()});
  assert_eq!(ground_run(||las::Reader::from_path(&deep).map_err(|_|"INVALID_LAS"),32648,&q,None,Some(&d.path().join("a.las")),&AtomicBool::new(false)).unwrap_err(),"LAS12_ATTRIBUTE_RANGE");
  let user=d.path().join("user.las");
  utm_cloud(&user,(1,4),6,|_,_|las::Point{return_number:1,number_of_returns:1,classification:las::point::Classification::new(40).unwrap(),gps_time:Some(0.),..Default::default()});
  assert_eq!(ground_run(||las::Reader::from_path(&user).map_err(|_|"INVALID_LAS"),32648,&q,None,Some(&d.path().join("b.las")),&AtomicBool::new(false)).unwrap_err(),"LAS12_ATTRIBUTE_RANGE");
  assert!(!d.path().join("a.las").exists()&&!d.path().join("b.las").exists());
  let dtm=GroundRequest{dtm:true,las:false,..q};
  assert!(ground_run(||las::Reader::from_path(&user).map_err(|_|"INVALID_LAS"),32648,&dtm,Some(&d.path().join("user.tif")),None,&AtomicBool::new(false)).is_ok());
 }
 #[test]fn read_error_wins_over_partial_analysis(){
  let d=tempfile::tempdir().unwrap();let src=d.path().join("cut.las");
  utm_cloud(&src,(1,2),0,|_,_|las::Point{return_number:1,number_of_returns:1,..Default::default()});
  // Cut inside the first record: no point reads, so a partial-data analysis would say NO_GROUND_FOUND.
  let b=std::fs::read(&src).unwrap();let start=u32::from_le_bytes(b[96..100].try_into().unwrap()) as usize;
  std::fs::write(&src,&b[..start+10]).unwrap();
  let q=GroundRequest{gsd:1.,tolerance:0.3,object:10.,dtm:true,las:false};
  assert_eq!(ground_run(||las::Reader::from_path(&src).map_err(|_|"INVALID_LAS"),32648,&q,Some(&d.path().join("cut.tif")),None,&AtomicBool::new(false)).unwrap_err(),"INVALID_POINT_CLOUD");
 }
}
