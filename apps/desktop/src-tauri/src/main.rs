#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]
mod host;
#[path="platform/managed_launcher.rs"]
mod managed_launcher;
#[cfg(all(windows,feature="managed-candidate"))]
#[path="platform/managed_protocol.rs"]
mod managed_protocol;
#[path="processing/w3_processing.rs"]
mod w3_processing;
#[path="processing/local_processing.rs"]
mod local_processing;
#[path="processing/layout_pdf.rs"]
mod layout_pdf;
#[path="project/workspace_monitor.rs"]
mod workspace_monitor;
#[path="processing/w3_geometry.rs"]
mod w3_geometry;
#[path="platform/unified.rs"]
mod unified;
#[path="platform/unified_assets.rs"]
mod unified_assets;
#[path="data/vector_files.rs"]
mod vector_files;
#[path="data/native_providers.rs"]
mod native_providers;
#[path="data/remote_sources.rs"]
mod remote_sources;
#[path="cad/cad_bridge.rs"]
mod cad_bridge;
#[path="data/mvt.rs"]
mod mvt;
#[path="data/gpkg_import.rs"]
mod gpkg_import;
#[path="data/resource_files.rs"]
mod resource_files;
#[path="data/local_tiles.rs"]
mod local_tiles;
#[path="platform/desktop_plugins.rs"]
mod desktop_plugins;
#[path="platform/desktop_authority.rs"]
mod desktop_authority;
#[path="data/compressed_points.rs"]
mod compressed_points;
#[path="project/snapshot_restore.rs"]
mod snapshot_restore;
#[path="project/project_backup.rs"]
mod project_backup;
#[path="project/project_state.rs"]
mod project_state;
#[path="processing/photo_workspace.rs"]
mod photo_workspace;
#[path="processing/photo_model.rs"]
mod photo_model;
mod command_catalog;
#[cfg(test)]
#[path="project/recovery_tests.rs"]
mod recovery_tests;
#[path="../../../../infra/desktop/wave0/protocol.rs"]
mod protocol;
use host::{Host, Opened, Poll, Project, Raster, AssetInfo, LayerInfo};
use serde::Serialize;
use serde_json::Value;
use tauri_plugin_dialog::DialogExt;
use tauri::{Emitter, Manager, State, WebviewWindow};
use uuid::Uuid;
use std::sync::{Arc,Mutex,OnceLock,atomic::{AtomicBool,AtomicUsize, Ordering}};
use std::collections::HashMap;
struct CancelToken{flag:Arc<AtomicBool>,notify:tokio::sync::Notify}
type Requests=HashMap<Uuid,Arc<CancelToken>>;
static READ_SLOTS:OnceLock<tokio::sync::Semaphore>=OnceLock::new();
static READS:OnceLock<Mutex<Requests>>=OnceLock::new();
struct ReadPermit{ id:Uuid, token:Arc<CancelToken> }
impl ReadPermit{
    fn acquire(id:Uuid)->Reply<Self>{
        let mut r=READS.get_or_init(||Mutex::new(HashMap::new())).lock().map_err(|_|"SESSION_FAILED".to_owned())?;
        if r.len()>=64||r.contains_key(&id){return Err("RESOURCE_LIMIT".into())}
        let token=Arc::new(CancelToken{flag:Arc::new(AtomicBool::new(false)),notify:tokio::sync::Notify::new()});r.insert(id,token.clone());Ok(Self{id,token})
    }
}
impl Drop for ReadPermit{fn drop(&mut self){if let Ok(mut r)=READS.get_or_init(||Mutex::new(HashMap::new())).lock(){r.remove(&self.id);}}}
#[tauri::command]
fn desktop_cancel_resource(window:WebviewWindow,request_id:Uuid)->Reply<()>{
    trusted(&window)?;
    let r=READS.get_or_init(||Mutex::new(HashMap::new())).lock().map_err(|_|"SESSION_FAILED".to_owned())?;
    if let Some(token)=r.get(&request_id){token.flag.store(true,Ordering::Release);token.notify.notify_one();}
    Ok(())
}

static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);
struct Permit;
impl Permit {
    fn acquire()->Reply<Self>{
        IN_FLIGHT.fetch_update(Ordering::AcqRel,Ordering::Acquire,|n|if n<16 {Some(n+1)} else {None})
            .map(|_|Self).map_err(|_|"RESOURCE_LIMIT".to_owned())
    }
}
impl Drop for Permit {fn drop(&mut self){IN_FLIGHT.fetch_sub(1,Ordering::AcqRel);}}


type Reply<T> = Result<T,String>;
fn trusted(window:&WebviewWindow)->Reply<()>{
    let u=window.url().map_err(|_|"UNTRUSTED_WINDOW".to_owned())?;
    if !desktop_authority::trusted(window.label(),u.scheme(),u.host_str(),u.port(),u.username(),u.password()) {
        return Err("UNTRUSTED_WINDOW".into());
    }
    Ok(())
}
async fn run<T:Send+'static>(window:WebviewWindow,host:Host,f:impl FnOnce(Host)->Result<T,&'static str>+Send+'static)->Reply<T>{
    trusted(&window)?;
    let permit=Permit::acquire()?;
    tauri::async_runtime::spawn_blocking(move||{let _permit=permit;f(host)}).await.map_err(|_|"SESSION_FAILED".to_owned())?.map_err(str::to_owned)
}
#[derive(Serialize)]
struct Capabilities { protocol_version:u32, standalone:bool, managed:bool, cloud:bool, local_tiles:bool, transform:bool, local_edit:bool, viewport:bool, raster_archive:bool, native_window:bool, photo_sparse:bool, photo_dense:bool, photo_sparse_import:bool, photo_readiness:bool, photo_reference:bool, photo_quality_presets:bool, photo_quick_ortho:bool, photo_sparse_reason:Option<&'static str>, photo_dense_reason:Option<&'static str> }
#[tauri::command]
fn desktop_capabilities(window:WebviewWindow)->Reply<Capabilities>{
    trusted(&window)?;
    let (photo_sparse_reason, photo_dense_reason) = photo_workspace::reconstruction_unsupported_reasons();
    Ok(Capabilities {
        protocol_version: 1,
        standalone: true,
        managed: false,
        cloud: false,
        local_tiles: true,
        transform: true,
        local_edit: true,
        viewport: true,
        raster_archive: true,
        native_window: true,
        photo_sparse_import: cfg!(windows),
        photo_readiness: cfg!(all(windows,feature="photo-windows-cpu-preview")),
        photo_reference: cfg!(all(windows,feature="photo-windows-cpu-preview")),
        photo_quality_presets: cfg!(all(windows,feature="photo-windows-cpu-preview")),
        photo_quick_ortho: cfg!(all(windows,feature="photo-windows-cpu-preview")),
        photo_sparse: photo_sparse_reason.is_none(),
        photo_dense: photo_dense_reason.is_none(),
        photo_sparse_reason,
        photo_dense_reason,
    })
}
#[tauri::command]
fn desktop_connected_status(window:WebviewWindow)->Reply<Value>{
 trusted(&window)?;
 Ok(serde_json::json!({"managed":false,"cloud":false,"reason":"NATIVE_HUMAN_AUTH_AND_SECURE_HOST_NOT_QUALIFIED","standalone_fallback":false,"plugin_catalog":"built-in-only","managed_candidate":{"isolated_sqlcipher":true,"pkce_candidate":true,"sync_coordinator":true,"network_transport":false,"os_keystore":false,"identity_routes":false,"real_two_client":false}}))
}
#[tauri::command]
fn desktop_plugin_catalog(window:WebviewWindow)->Reply<Vec<Value>>{
 trusted(&window)?;
 Ok(vec![desktop_plugins::manifest()])
}
#[tauri::command]
async fn desktop_plugin_manifest(window:WebviewWindow,u:State<'_,unified::Unified>,handle:Uuid)->Reply<Value>{
 unified::work(window,u.inner().clone(),move|s|s.with(handle,|_|Ok(desktop_plugins::manifest()))).await
}
#[tauri::command]
async fn desktop_plugin_run(window:WebviewWindow,u:State<'_,unified::Unified>,handle:Uuid,expected:String,key:String,version:String,command:String,consent:bool)->Reply<Value>{
 if key.len()>64||version.len()>32||command.len()>64{return Err("PLUGIN_UNAVAILABLE".into())}
 unified::work(window,u.inner().clone(),move|s|s.with(handle,|store|desktop_plugins::run(store,unified::number(&expected)?,&key,&version,&command,consent))).await
}
#[tauri::command]
async fn desktop_list(window:WebviewWindow,host:State<'_,Host>)->Reply<Vec<Project>>{
    run(window,host.inner().clone(),|h|h.list()).await
}
#[tauri::command]
async fn desktop_create(window:WebviewWindow,host:State<'_,Host>)->Reply<Project>{
    run(window,host.inner().clone(),|h|h.create()).await
}
#[tauri::command]
async fn desktop_open(window:WebviewWindow,host:State<'_,Host>,id:Uuid)->Reply<Opened>{
    run(window,host.inner().clone(),move|h|h.open(id)).await
}
#[tauri::command]
async fn desktop_close(window:WebviewWindow,host:State<'_,Host>,handle:Uuid)->Reply<()>{
    run(window,host.inner().clone(),move|h|h.close(handle)).await
}
#[tauri::command]
async fn desktop_start_transform(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,source:u32,target:u32,xy:Vec<f64>)->Reply<Uuid>{
    run(window,host.inner().clone(),move|h|h.start(handle,source,target,xy)).await
}
#[tauri::command]
async fn desktop_poll(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid)->Reply<Poll>{
    run(window,host.inner().clone(),move|h|h.poll(handle,id)).await
}
#[tauri::command]
async fn desktop_cancel(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid)->Reply<()>{
    run(window,host.inner().clone(),move|h|h.cancel(handle,id)).await
}

// A separate bounded binary read operation; never returns the full dataset.
#[tauri::command]
async fn desktop_viewport(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,bbox:[f64;4],fields:Option<Vec<String>>)->Reply<tauri::ipc::Response>{
    let fields=fields.unwrap_or_default();
    if fields.len()>16{return Err("INVALID_FIELDS".into())}
    let data=run(window,host.inner().clone(),move|h|h.viewport(handle,bbox,&fields)).await?;
    let bytes=serde_json::to_vec(&data).map_err(|_|"INVALID_LOCAL_DATA".to_owned())?;
    if bytes.len()>2*1024*1024{return Err("RESOURCE_LIMIT".into())}
    Ok(tauri::ipc::Response::new(bytes))
}
#[tauri::command]
async fn desktop_attributes(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,after:String,limit:u32,contains:String)->Reply<Value>{
    run(window,host.inner().clone(),move|h|h.attributes(handle,after,limit,contains)).await
}
#[tauri::command]
async fn desktop_feature(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid)->Reply<Value>{
    run(window,host.inner().clone(),move|h|h.feature(handle,id)).await
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct EditInput {command:Uuid,id:Uuid,revision:String,kind:Option<String>,xy:Vec<f64>,attributes:Value}
#[tauri::command]
async fn desktop_edit(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,edit:EditInput)->Reply<()>{
    run(window,host.inner().clone(),move|h|h.edit(handle,edit.command,edit.id,edit.revision,edit.kind,edit.xy,edit.attributes)).await
}
#[tauri::command]
async fn desktop_update_attributes(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid,revision:String,attributes:Value)->Reply<()>{
    run(window,host.inner().clone(),move|h|h.update_attributes(handle,id,revision,attributes)).await
}
#[tauri::command]
async fn desktop_update_attributes_batch(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,rows:Vec<host::AttributeUpdate>)->Reply<u32>{
    if rows.len()>host::MAX_ATTRIBUTE_BATCH{return Err("RESOURCE_LIMIT".into())}
    run(window,host.inner().clone(),move|h|h.update_attributes_batch(handle,&rows)).await
}
#[tauri::command]
async fn desktop_split_feature(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid,revision:String,index:u32)->Reply<Uuid>{
    if revision.len()>20||index>100_000{return Err("INVALID_BATCH".into())}
    run(window,host.inner().clone(),move|h|h.split_feature(handle,id,&revision,index)).await
}
#[tauri::command]
async fn desktop_merge_features(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,a:Uuid,a_revision:String,b:Uuid,b_revision:String)->Reply<()>{
    if a_revision.len()>20||b_revision.len()>20{return Err("INVALID_REVISION".into())}
    run(window,host.inner().clone(),move|h|h.merge_features(handle,a,&a_revision,b,&b_revision)).await
}
#[tauri::command]
async fn desktop_history(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,redo:bool)->Reply<bool>{
    run(window,host.inner().clone(),move|h|h.history(handle,redo)).await
}
#[tauri::command]
async fn desktop_checkpoint(window:WebviewWindow,host:State<'_,Host>,handle:Uuid)->Reply<()>{
    run(window,host.inner().clone(),move|h|h.checkpoint(handle)).await
}
#[tauri::command]
async fn desktop_import_geojson(window:WebviewWindow,host:State<'_,Host>,handle:Uuid)->Reply<Option<u32>>{
    let app=window.app_handle().clone();
    run(window,host.inner().clone(),move|h|{
        h.generation(handle)?;
        let Some(file)=app.dialog().file().add_filter("GeoJSON",&["geojson","json"]).blocking_pick_file() else{return Ok(None)};
        let path=file.into_path().map_err(|_|"INVALID_STORAGE")?;
        h.import_geojson(handle,&path).map(Some)
    }).await
}
#[tauri::command]
async fn desktop_export(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,format:String)->Reply<bool>{
    let app=window.app_handle().clone();
    run(window,host.inner().clone(),move|h|{
        h.generation(handle)?;
        let (label,ext)=match format.as_str(){"gpkg"=>("GeoPackage snapshot","gpkg"),"gpkg_layer"=>("GeoPackage feature layer","gpkg"),"geojson"=>("GeoJSON","geojson"),"shp"=>("Shapefile (ZIP)","zip"),_=>return Err("UNSUPPORTED_FORMAT")};
        let Some(file)=app.dialog().file().add_filter(label,&[ext]).set_file_name(format!("workspace.{ext}")).blocking_save_file() else{return Ok(false)};
        let path=file.into_path().map_err(|_|"INVALID_STORAGE")?;
        if path.extension().and_then(|x|x.to_str())!=Some(ext){return Err("UNSUPPORTED_FORMAT")}
        match format.as_str(){
            "gpkg_layer"=>h.export_feature_layer(handle,&path)?,
            "gpkg"=>h.snapshot(handle,&path)?,
            "shp"=>h.export_shapefile(handle,&path)?,
            _=>h.export_geojson(handle,&path)?,
        }
        Ok(true)
    }).await
}

#[tauri::command]
async fn desktop_export_layout_pdf(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,layers:Vec<(Uuid,String)>,jpeg:Vec<u8>)->Reply<bool>{
    let app=window.app_handle().clone();
    run(window,host.inner().clone(),move|h|{
        h.with_layout_layers(handle,&layers,||Ok(()))?;
        let pdf=layout_pdf::encode(&jpeg)?;
        let Some(file)=app.dialog().file().add_filter("A4 map PDF",&["pdf"]).set_file_name("map-a4.pdf").blocking_save_file() else{return Ok(false)};
        let path=file.into_path().map_err(|_|"INVALID_STORAGE")?;
        h.with_layout_layers(handle,&layers,||layout_pdf::save_new(&path,&pdf))?;
        Ok(true)
    }).await
}
#[tauri::command]
async fn desktop_open_raster(window:WebviewWindow,host:State<'_,Host>,handle:Uuid)->Reply<Option<Raster>>{
    let app=window.app_handle().clone();
    run(window,host.inner().clone(),move|h|{
        h.generation(handle)?;
        let Some(file)=app.dialog().file().add_filter("PNG MBTiles",&["mbtiles"]).blocking_pick_file() else{return Ok(None)};
        let path=file.into_path().map_err(|_|"INVALID_STORAGE")?;
        h.open_raster(handle,&path).map(Some)
    }).await
}
#[tauri::command]
async fn desktop_close_raster(window:WebviewWindow,host:State<'_,Host>,handle:Uuid)->Reply<()>{
    run(window,host.inner().clone(),move|h|h.close_raster(handle)).await
}
// Logical ovg:// resource route, transported as binary IPC until OS custom
// scheme origin/session qualification completes. No generic file reads.
#[tauri::command]
async fn desktop_resource(window:WebviewWindow,host:State<'_,Host>,uri:String,request_id:Uuid)->Reply<tauri::ipc::Response>{
    trusted(&window)?;
    let read=ReadPermit::acquire(request_id)?;
    let req=protocol::parse(&uri).map_err(|_|"INVALID_RESOURCE".to_owned())?;
    let handle=Uuid::parse_str(req.workspace).map_err(|_|"INVALID_RESOURCE".to_owned())?;
    let source=Uuid::parse_str(req.source).map_err(|_|"INVALID_RESOURCE".to_owned())?;
    let revision=req.revision;
    let resource=req.resource;
    // A separate FIFO read lane leaves control commands outside its queue.
    let slot=tokio::select!{
        p=READ_SLOTS.get_or_init(||tokio::sync::Semaphore::new(4)).acquire()=>p.map_err(|_|"SESSION_FAILED".to_owned())?,
        _=read.token.notify.notified()=>return Err("CANCELLED".into())
    };
    let b=run(window,host.inner().clone(),move|h|{
        let _slot=slot;
        if read.token.flag.load(Ordering::Acquire){return Err("CANCELLED")}
        let data=match resource{
        protocol::Resource::RasterTile{z,x,y} if revision==0=>h.raster_tile(handle,source,z,x,y),
        protocol::Resource::VectorTile{z,x,y}=>h.vector_tile_cancel(handle,source,revision,z,x,y,&read.token.flag),
        protocol::Resource::TileJson=>h.tilejson(handle,source,revision),
        protocol::Resource::CadChunk(_) | protocol::Resource::PointNode(_) | protocol::Resource::Asset if revision==0=>h.asset_resource(handle,source,resource),
        _=>Err("NOT_AVAILABLE")
        }?;
        if read.token.flag.load(Ordering::Acquire){return Err("CANCELLED")}
        Ok(data)
    }).await?;
    Ok(tauri::ipc::Response::new(b))
}
#[tauri::command]
async fn desktop_import_gpkg(window:WebviewWindow,host:State<'_,Host>,handle:Uuid)->Reply<Option<u32>>{
    let app=window.app_handle().clone();
    run(window,host.inner().clone(),move|h|{
        h.generation(handle)?;
        let Some(file)=app.dialog().file().add_filter("GeoPackage XY WGS84",&["gpkg"]).blocking_pick_file() else{return Ok(None)};
        let path=file.into_path().map_err(|_|"INVALID_STORAGE")?;
        h.import_gpkg(handle,&path).map(Some)
    }).await
}
#[tauri::command]
async fn desktop_generation(window:WebviewWindow,host:State<'_,Host>,handle:Uuid)->Reply<String>{
    run(window,host.inner().clone(),move|h|h.generation(handle)).await
}
#[tauri::command]
async fn desktop_reshape(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid,revision:String,geometry:Value)->Reply<()>{
    run(window,host.inner().clone(),move|h|h.reshape(handle,id,revision,geometry,None)).await
}
#[tauri::command]
async fn desktop_update_feature(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid,revision:String,geometry:Value,attributes:Value)->Reply<()>{
    run(window,host.inner().clone(),move|h|h.reshape(handle,id,revision,geometry,Some(attributes))).await
}
#[tauri::command]
async fn desktop_open_asset(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,kind:String,epsg:Option<u32>)->Reply<Option<AssetInfo>>{
    let app=window.app_handle().clone();
    run(window,host.inner().clone(),move|h|{
        h.generation(handle)?;
        let (label,ext)=match kind.as_str(){"cad"=>("DXF LINE/POINT XY","dxf"),"las"=>("LAS uncompressed","las"),"laz"=>("LAZ compressed","laz"),"copc"=>("COPC point cloud","laz"),"glb"=>("Self-contained GLB","glb"),_=>return Err("UNSUPPORTED_FORMAT")};
        let Some(file)=app.dialog().file().add_filter(label,&[ext]).blocking_pick_file() else{return Ok(None)};
        let path=file.into_path().map_err(|_|"INVALID_STORAGE")?;
        h.open_asset(handle,&path,&kind,epsg).map(Some)
    }).await
}
#[tauri::command]
async fn desktop_close_asset(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid)->Reply<()>{
    run(window,host.inner().clone(),move|h|h.close_asset(handle,id)).await
}
#[tauri::command]
async fn desktop_cad_viewport(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid,bbox:[f64;4])->Reply<tauri::ipc::Response>{
    let b=run(window,host.inner().clone(),move|h|h.cad_viewport(handle,id,bbox)).await?;
    Ok(tauri::ipc::Response::new(b))
}
#[tauri::command]
async fn desktop_restore_snapshot(window:WebviewWindow,host:State<'_,Host>)->Reply<Option<Project>>{
    let app=window.app_handle().clone();
    run(window,host.inner().clone(),move|h|{
        let Some(file)=app.dialog().file().add_filter("OpenVietGIS standalone snapshot",&["gpkg"]).blocking_pick_file() else{return Ok(None)};
        let path=file.into_path().map_err(|_|"INVALID_STORAGE")?;
        h.restore_snapshot(&path).map(Some)
    }).await
}
#[tauri::command]
async fn desktop_inspect_gpkg(window:WebviewWindow,host:State<'_,Host>,handle:Uuid)->Reply<Option<Value>>{
    let app=window.app_handle().clone();
    run(window,host.inner().clone(),move|h|{
        h.generation(handle)?;
        let Some(file)=app.dialog().file().add_filter("GeoPackage",&["gpkg"]).blocking_pick_file() else{return Ok(None)};
        let path=file.into_path().map_err(|_|"INVALID_STORAGE")?;
        h.inspect_gpkg(handle,&path).map(Some)
    }).await
}
#[tauri::command]
async fn desktop_import_layer(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,grant:Uuid,table:String)->Reply<u32>{
    if table.len()>128{return Err("RESOURCE_LIMIT".into())}
    run(window,host.inner().clone(),move|h|h.import_layer(handle,grant,&table)).await
}
#[tauri::command]
async fn desktop_copc_query(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,id:Uuid,bounds:[f64;6],level:i32)->Reply<tauri::ipc::Response>{
    let b=run(window,host.inner().clone(),move|h|h.copc_query(handle,id,bounds,level)).await?;
    Ok(tauri::ipc::Response::new(b))
}
#[tauri::command]
async fn desktop_list_layers(window:WebviewWindow,host:State<'_,Host>,handle:Uuid)->Reply<Vec<LayerInfo>>{
    run(window,host.inner().clone(),move|h|h.list_layers(handle)).await
}
#[tauri::command]
async fn desktop_create_layer(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,name:String,grant:Option<Uuid>,table:Option<String>,preserve_schema:Option<bool>)->Reply<LayerInfo>{
    let catalog=match(grant,table){(Some(g),Some(t)) if t.len()<=128=>Some((g,t,preserve_schema.unwrap_or(false))),(None,None)=>None,_=>return Err("INVALID_LAYER".into())};
    run(window,host.inner().clone(),move|h|h.create_layer(handle,name,catalog)).await
}
#[tauri::command]
async fn desktop_open_layer(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,layer:Uuid)->Reply<Opened>{
    run(window,host.inner().clone(),move|h|h.open_layer(handle,layer)).await
}
#[tauri::command]
async fn desktop_rename_layer(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,layer:Uuid,name:String)->Reply<LayerInfo>{
    if name.len()>1024{return Err("INVALID_LAYER_NAME".into())}
    run(window,host.inner().clone(),move|h|h.rename_layer(handle,layer,&name)).await
}
// `confirmed` is the UI's explicit confirmation; delete keeps the layer for one-step undo.
#[tauri::command]
async fn desktop_delete_layer(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,layer:Uuid,confirmed:bool)->Reply<()>{
    if !confirmed{return Err("CONFIRMATION_REQUIRED".into())}
    run(window,host.inner().clone(),move|h|h.delete_layer(handle,layer)).await
}
#[tauri::command]
async fn desktop_restore_deleted_layer(window:WebviewWindow,host:State<'_,Host>,handle:Uuid)->Reply<Option<LayerInfo>>{
    run(window,host.inner().clone(),move|h|h.restore_deleted_layer(handle)).await
}
#[tauri::command]
async fn desktop_backup_project(window:WebviewWindow,host:State<'_,Host>,handle:Uuid)->Reply<bool>{
    let app=window.app_handle().clone();
    run(window,host.inner().clone(),move|h|{
        h.generation(handle)?;
        let Some(file)=app.dialog().file().add_filter("OpenVietGIS project backup",&["ovgproject"]).set_file_name("workspace.ovgproject").blocking_save_file() else{return Ok(false)};
        let path=file.into_path().map_err(|_|"INVALID_STORAGE")?;
        if path.extension().and_then(|v|v.to_str())!=Some("ovgproject"){return Err("UNSUPPORTED_FORMAT")}
        h.backup_project(handle,&path)?;Ok(true)
    }).await
}
#[tauri::command]
async fn desktop_restore_project(window:WebviewWindow,host:State<'_,Host>)->Reply<Option<Project>>{
    let app=window.app_handle().clone();
    run(window,host.inner().clone(),move|h|{
        let Some(file)=app.dialog().file().add_filter("OpenVietGIS project backup",&["ovgproject"]).blocking_pick_file() else{return Ok(None)};
        let path=file.into_path().map_err(|_|"INVALID_STORAGE")?;
        h.restore_project(&path).map(Some)
    }).await
}
#[tauri::command]
async fn desktop_project_state(window:WebviewWindow,host:State<'_,Host>,handle:Uuid)->Reply<project_state::ProjectState>{
    run(window,host.inner().clone(),move|h|h.project_state(handle)).await
}
#[tauri::command]
async fn desktop_save_project_state(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,state:project_state::ProjectState,expected:u64)->Reply<project_state::ProjectState>{
    run(window,host.inner().clone(),move|h|h.save_project_state(handle,state,expected)).await
}
#[tauri::command]
async fn desktop_attribute_schema(window:WebviewWindow,host:State<'_,Host>,handle:Uuid)->Reply<Value>{
    run(window,host.inner().clone(),move|h|h.attribute_schema(handle)).await
}
#[tauri::command]
async fn desktop_set_schema(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,fields:Vec<ovg_mobile_engine::attributes::Field>,confirmed:bool)->Reply<()>{
    if !confirmed{return Err("SCHEMA_HISTORY_RESET_REQUIRES_CONFIRMATION".into())}
    run(window,host.inner().clone(),move|h|h.set_schema(handle,fields)).await
}
#[tauri::command]
async fn desktop_direct_open(window:WebviewWindow,host:State<'_,Host>,handle:Uuid)->Reply<Option<Value>>{
    let app=window.app_handle().clone();
    run(window,host.inner().clone(),move|h|{
        h.generation(handle)?;
        let Some(file)=app.dialog().file().add_filter("Read-only indexed WGS84 GeoPackage",&["gpkg"]).blocking_pick_file() else{return Ok(None)};
        let path=file.into_path().map_err(|_|"INVALID_STORAGE")?;
        h.direct_open(handle,&path).map(Some)
    }).await
}
#[tauri::command]
async fn desktop_direct_page(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,grant:Uuid,table:String,bbox:[f64;4],after:String)->Reply<gpkg_import::DirectPage>{
    if table.len()>128||after.len()>20{return Err("RESOURCE_LIMIT".into())}
    run(window,host.inner().clone(),move|h|h.direct_page(handle,grant,&table,bbox,&after)).await
}
#[tauri::command]
async fn desktop_direct_close(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,grant:Uuid)->Reply<()>{
    run(window,host.inner().clone(),move|h|h.direct_close(handle,grant)).await
}
#[tauri::command]
async fn desktop_integrity(window:WebviewWindow,host:State<'_,Host>,handle:Uuid)->Reply<Value>{
    run(window,host.inner().clone(),move|h|h.integrity_report(handle)).await
}
#[tauri::command]
fn desktop_providers(window:WebviewWindow)->Reply<Value>{
    trusted(&window)?;
    Ok(serde_json::json!([
      {"id":"gpkg-local","format":"GeoPackage","modes":["edit","import_copy","direct_read"],"profile":"canonical XY WGS84; direct requires RTree; copy supports qualified CRS","candidate":true},
      {"id":"csv","format":"CSV/TSV","modes":["import_copy"],"profile":"UTF-8 explicit XY columns, delimiter and qualified CRS","candidate":true},
      {"id":"geojson","format":"GeoJSON","modes":["import_copy","export"],"profile":"bounded XY WGS84","candidate":true},
      {"id":"mbtiles","format":"MBTiles","modes":["snapshot_read"],"profile":"PNG raster","candidate":true},
      {"id":"dxf","format":"DXF","modes":["snapshot_read"],"profile":"ASCII POINT/LINE WGS84","candidate":true},
      {"id":"point","format":"LAS/LAZ/COPC","modes":["snapshot_read"],"profile":"local bounded XYZ and COPC LOD","candidate":true},
      {"id":"glb","format":"GLB","modes":["snapshot_read"],"profile":"self-contained <=4 MiB","candidate":true},
      {"id":"vector-files","format":"Shapefile/KML/KMZ/CSV WKT/FlatGeobuf/GeoParquet","modes":["import_copy","export"],"profile":"pure Rust; file or explicit CRS to WGS84 by approved transform; DXF export in a projected CRS","candidate":true},
      {"id":"gdal","format":"GML/GeoTIFF/COG","modes":[],"profile":"driver packaging and review required","candidate":false},
      {"id":"datafusion","format":"DataFusion / GeoDataFusion","modes":if cfg!(feature="native-analytics"){vec!["point_summary"]}else{Vec::<&str>::new()},"profile":"bounded local point summary; GeoParquet exchange through GDAL","candidate":cfg!(feature="native-analytics")},
      {"id":"other","format":"DWG/DGN/E57/IFC/3D Tiles/remote COPC","modes":[],"profile":"specialist provider not linked","candidate":false}
    ]))
}
#[tauri::command]
async fn desktop_export_unified_candidate(window:WebviewWindow,host:State<'_,Host>,handle:Uuid)->Reply<Option<Vec<ovg_project_store::migration::Migrated>>>{
    let app=window.app_handle().clone();
    run(window,host.inner().clone(),move|h|{
        h.generation(handle)?;
        let Some(file)=app.dialog().file().add_filter("Experimental unified SQLite export",&["sqlite"]).set_file_name("unified-candidate.sqlite").blocking_save_file() else{return Ok(None)};
        let path=file.into_path().map_err(|_|"INVALID_STORAGE")?;
        if path.extension().and_then(|v|v.to_str())!=Some("sqlite"){return Err("UNSUPPORTED_FORMAT")}
        h.export_unified_candidate(handle,&path).map(Some)
    }).await
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CsvOptions{x:String,y:String,epsg:u32,delimiter:String}
#[tauri::command]
async fn desktop_import_csv(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,options:CsvOptions)->Reply<Option<u32>>{
    let app=window.app_handle().clone();
    run(window,host.inner().clone(),move|h|{
        h.generation(handle)?;
        let delimiter=match options.delimiter.as_str(){","=>b',',";"=>b';',"tab"=>b'\t',_=>return Err("INVALID_CSV_OPTIONS")};
        let Some(file)=app.dialog().file().add_filter("CSV coordinates",&["csv","tsv"]).blocking_pick_file() else{return Ok(None)};
        let path=file.into_path().map_err(|_|"INVALID_STORAGE")?;
        h.import_csv(handle,&path,&options.x,&options.y,options.epsg,delimiter).map(Some)
    }).await
}
#[tauri::command]
async fn desktop_compact_layer(window:WebviewWindow,host:State<'_,Host>,handle:Uuid)->Reply<bool>{
    let app=window.app_handle().clone();
    run(window,host.inner().clone(),move|h|{
        h.generation(handle)?;
        let Some(file)=app.dialog().file().add_filter("Compact GeoPackage copy",&["gpkg"]).set_file_name("compact.gpkg").blocking_save_file() else{return Ok(false)};
        let path=file.into_path().map_err(|_|"INVALID_STORAGE")?;
        if path.extension().and_then(|v|v.to_str())!=Some("gpkg"){return Err("UNSUPPORTED_FORMAT")}
        h.compact_layer_copy(handle,&path)?;Ok(true)
    }).await
}
#[tauri::command]
fn desktop_processing_registry(window:WebviewWindow)->Reply<Value>{
    trusted(&window)?;
    Ok(local_processing::registry())
}
// Same cancellable request lane as unified processing; request size is bounded in Request::validate.
#[tauri::command]
async fn desktop_process(window:WebviewWindow,host:State<'_,Host>,handle:Uuid,request:local_processing::Request,publish:bool,request_id:Uuid)->Reply<Value>{
    trusted(&window)?;
    let read=ReadPermit::acquire(request_id)?;
    if request.operation==ovg_mobile_engine::AlgorithmId::Reproject{
        // SPEC 101 FR-009: whole layers stream page by page; progress is keyed by the request id.
        let w=window.clone();
        let progress=move|done:u64,total:u64|{let _=w.emit("desktop-processing-progress",serde_json::json!({"request_id":request_id,"done":done,"total":total}));};
        return run(window,host.inner().clone(),move|h|Ok(h.reproject(handle,&request,publish,&read.token.flag,&progress))).await?;
    }
    run(window,host.inner().clone(),move|h|h.process(handle,request,publish,&read.token.flag)).await
}
fn main(){
    #[cfg(all(windows, feature="managed-candidate"))]
    {
        let args=std::env::args_os().collect::<Vec<_>>();
        if args.len()==2 {
            if let Some(result)=args[1].to_str().and_then(managed_protocol::cli){
                match result {
                    Ok(())=>{println!("MANAGED_PROTOCOL_OK");return}
                    Err(error)=>{eprintln!("{error}");std::process::exit(1)}
                }
            }
        }
        if args.len()==2 && args[1]=="--managed-package-check" {
            match managed_launcher::package_preflight(){
                Ok(receipt)=>{println!("{}",receipt);return}
                Err(_)=>{std::process::exit(1)}
            }
        }
    }
    // A candidate Windows package must be built with its explicit deep-link
    // config overlay. Ordinary Studio releases install no URL handler.
    let mut builder = tauri::Builder::default();
    #[cfg(all(windows, feature="managed-candidate"))]
    {
        // Must be first: the OS starts a second process for a deep link;
        // the plugin forwards it to the existing trusted native process.
        builder=builder.plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            // The deep-link plugin emits raw URLs on a global JS-readable event.
            // Use only the native single-instance callback, without that feature.
            if argv.len()==2 && argv[1].starts_with("openvietgis-desktop:") {
                let _=managed_launcher::receive_os_callback(app,&argv[1]);
            }
            if let Some(main)=app.get_webview_window("main") { let _=main.set_focus(); }
            // Never log argv: an authorization code may be in the URI fragment.
        }));
    }
    // Studio owns the single visible menu and dispatches its scoped command catalog.
    builder
        .plugin(tauri_plugin_dialog::init())
        // Separate read plane; no data provider is qualified in W1. Reject every
        // valid resource as unavailable, never return synthetic project data.
        .register_uri_scheme_protocol("ovg", |_ctx, req| {
            use tauri::http::{Method, Response, StatusCode};
            let path = req.uri().path();
            let canonical = format!("ovg://v1{}", if path.starts_with("/v1/") { &path[3..] } else { path });
            let valid = req.method()==Method::GET && req.uri().query().is_none()
                && protocol::parse(&canonical).is_ok();
            Response::builder().status(if valid {StatusCode::NOT_FOUND} else {StatusCode::FORBIDDEN})
                .header("Cache-Control","no-store").header("Content-Type","application/octet-stream")
                .body(Vec::<u8>::new()).expect("static response")
        })
        .setup(|app|{
            let root=app.path().app_local_data_dir()?.join("standalone");
            app.manage(Host::new(root).map_err(std::io::Error::other)?);
            app.manage(managed_launcher::Managed::default());
            // A cold-start callback cannot have a pending native PKCE request.
            // It is intentionally ignored; never relay startup argv to WebView.
            app.manage(cad_bridge::CadEditors::default());
            app.manage(workspace_monitor::DetachedWindows::default());
            app.manage(unified::Unified::new(app.path().app_local_data_dir()?.join("unified-candidate")).map_err(std::io::Error::other)?);
            Ok(())
        })
        .on_window_event(|window,event|{
            if matches!(event,tauri::WindowEvent::Destroyed){workspace_monitor::cleanup_window(window);}
            if window.label()=="main" && matches!(event,tauri::WindowEvent::Destroyed){
                cad_bridge::engine::close_viewport(None);
                if let Some(editors)=window.try_state::<cad_bridge::CadEditors>(){editors.preserve_on_exit();}
                if let Some(host)=window.try_state::<Host>(){let _=host.shutdown();}
                if let Some(store)=window.try_state::<unified::Unified>(){let _=store.shutdown();}
                if let Some(managed)=window.try_state::<managed_launcher::Managed>(){managed.close();}
            }
        })
        .invoke_handler(tauri::generate_handler![photo_workspace::photo_report::desktop_photo_report,photo_workspace::desktop_photo_gcp_draft,photo_workspace::desktop_photo_save_gcp_draft,photo_workspace::desktop_photo_cameras,photo_workspace::desktop_photo_camera_image,photo_workspace::desktop_photo_products,photo_workspace::desktop_photo_export_products,photo_workspace::desktop_photo_terrain_scene,photo_workspace::desktop_photo_cloud_preview,photo_workspace::desktop_photo_alignments,photo_workspace::desktop_photo_dense,photo_workspace::desktop_photo_dense_status,photo_workspace::desktop_photo_sparse_list,photo_workspace::desktop_photo_import_sparse,photo_workspace::desktop_photo_align,photo_workspace::desktop_photo_sparse,photo_workspace::desktop_photo_sparse_status,photo_workspace::desktop_photo_inspect,photo_workspace::desktop_photo_stage,photo_workspace::desktop_photo_status,photo_workspace::desktop_photo_cancel,photo_workspace::desktop_photo_dataset,photo_workspace::desktop_photo_render_prepared,photo_workspace::desktop_photo_render_status,photo_workspace::desktop_photo_previews,photo_workspace::desktop_photo_overview,photo_workspace::desktop_photo_xyz,workspace_monitor::desktop_displays,workspace_monitor::desktop_move_display,workspace_monitor::desktop_open_detached,workspace_monitor::desktop_detached_snapshot,workspace_monitor::desktop_update_detached,workspace_monitor::desktop_close_detached,desktop_capabilities,desktop_connected_status,managed_launcher::desktop_managed_candidate_status,managed_launcher::desktop_managed_resume,managed_launcher::desktop_managed_request,managed_launcher::desktop_managed_begin_login,managed_launcher::desktop_managed_complete_enrollment,managed_launcher::desktop_managed_cancel_login,desktop_plugin_catalog,desktop_plugin_manifest,desktop_plugin_run,desktop_list,desktop_create,desktop_open,desktop_close,desktop_start_transform,desktop_poll,desktop_cancel,desktop_viewport,desktop_attributes,desktop_feature,desktop_edit,desktop_update_attributes,desktop_update_attributes_batch,desktop_split_feature,desktop_merge_features,desktop_history,desktop_checkpoint,desktop_import_geojson,desktop_export,desktop_export_layout_pdf,desktop_open_raster,desktop_close_raster,desktop_resource,desktop_import_gpkg,desktop_generation,desktop_reshape,desktop_update_feature,desktop_open_asset,desktop_close_asset,desktop_cad_viewport,desktop_cancel_resource,desktop_restore_snapshot,desktop_inspect_gpkg,desktop_import_layer,desktop_copc_query,desktop_list_layers,desktop_create_layer,desktop_open_layer,desktop_rename_layer,desktop_delete_layer,desktop_restore_deleted_layer,desktop_backup_project,desktop_restore_project,desktop_project_state,desktop_save_project_state,desktop_set_schema,desktop_attribute_schema,desktop_direct_open,desktop_direct_page,desktop_direct_close,desktop_integrity,desktop_providers,desktop_export_unified_candidate,desktop_import_csv,desktop_compact_layer,desktop_processing_registry,desktop_process,unified::unified_list,unified::unified_create,unified::unified_open,unified::unified_close,unified::unified_catalog,unified::unified_add_layer,unified::unified_add_relation,unified::unified_apply,unified::unified_query,unified::unified_compensate,unified::unified_schema,unified::unified_backup,unified::unified_restore,unified::unified_tile,unified::unified_feature,unified::unified_portable_transform,unified::unified_processing_registry,unified::unified_export_layout,unified::unified_export_layout_pdf,unified::unified_process,unified::unified_snap_candidates,unified_assets::unified_render_raster,unified_assets::unified_scene_asset,unified_assets::unified_point_ground,unified::unified_import_geojson,unified::unified_export_geojson,vector_files::unified_import_file,vector_files::unified_export_file,native_providers::native_provider_status,native_providers::native_import_ogr,native_providers::native_proj,native_providers::native_point_summary,native_providers::native_raster_preview,unified_assets::unified_asset_open,unified_assets::unified_asset_close,unified_assets::unified_asset_read,native_providers::native_export_parquet,unified_assets::unified_asset_attach,unified_assets::unified_asset_list,unified_assets::unified_asset_reopen,unified_assets::unified_asset_detach,unified_assets::unified_import_ndjson,native_providers::native_import_ogr_stream,unified_assets::unified_tiff_tile,remote_sources::remote_range_status,remote_sources::remote_tiff_inspect,remote_sources::remote_tiff_tile,remote_sources::remote_copc_status,remote_sources::remote_copc_inspect,remote_sources::remote_copc_query,cad_bridge::native_cad_status,cad_bridge::native_cad_convert,cad_bridge::native_cad_edit_open,cad_bridge::native_cad_edit_poll,cad_bridge::native_cad_edit_save,cad_bridge::native_cad_edit_discard,cad_bridge::native_cad_edit_list,cad_bridge::native_cad_edit_project,cad_bridge::native_cad_edit_adopt,cad_bridge::native_cad_versions,cad_bridge::native_cad_project_dxf,cad_bridge::native_cad_project_crs,cad_bridge::native_cad_canvas,cad_bridge::native_cad_canvas_commit,cad_bridge::native_cad_gis_to_dxf,cad_bridge::native_cad_preview,cad_bridge::native_cad_gpu_preview,cad_bridge::native_cad_reshape,cad_bridge::native_cad_sync_layer,cad_bridge::linked::native_cad_link_status,cad_bridge::linked::native_cad_link_register,cad_bridge::linked::native_cad_link_register_crs,cad_bridge::linked::native_cad_link_automatic,cad_bridge::linked::native_cad_link_reconcile,cad_bridge::linked::native_cad_reconcile_all,cad_bridge::linked::native_cad_link_history,cad_bridge::linked::native_cad_link_restore,cad_bridge::linked::native_cad_link_navigation,cad_bridge::linked::native_cad_link_step,cad_bridge::engine::native_cad_engine_entities,cad_bridge::engine::native_cad_engine_transform,cad_bridge::engine::native_cad_engine_capture,cad_bridge::engine::native_cad_engine_batch,cad_bridge::engine::native_cad_engine_create_from_gis,cad_bridge::engine::native_cad_engine_commands,cad_bridge::engine::native_cad_history_usage,cad_bridge::engine::native_cad_engine_navigation,cad_bridge::engine::native_cad_engine_close_viewport,photo_workspace::georef::desktop_photo_georef_cameras,photo_workspace::georef::desktop_photo_georef_ppk,photo_workspace::georef::desktop_photo_georef_geoid,photo_workspace::georef::desktop_photo_georef_suggest,photo_workspace::georef::desktop_photo_georef_optimize,photo_workspace::georef::desktop_photo_georef_cancel,photo_workspace::georef::desktop_photo_georef_list,photo_workspace::photo_products::desktop_photo_build_products,photo_workspace::photo_products::desktop_photo_products_status,photo_workspace::photo_products::desktop_photo_product_runs,photo_workspace::photo_products::desktop_photo_export_run,photo_workspace::photo_products::desktop_photo_add_contours,photo_workspace::photo_products::desktop_photo_delete_run,photo_model::desktop_photo_model_build,photo_model::desktop_photo_model_decimate,photo_model::desktop_photo_model_status,photo_model::desktop_photo_model_cancel,photo_model::desktop_photo_models,photo_model::desktop_photo_model_delete,photo_model::desktop_photo_model_scene,photo_model::desktop_photo_model_export,photo_workspace::desktop_photo_readiness,photo_workspace::desktop_photo_quick_ortho,photo_workspace::desktop_photo_quick_status,photo_workspace::desktop_photo_export_quick])
        .run(tauri::generate_context!()).expect("Desktop host failed");
}