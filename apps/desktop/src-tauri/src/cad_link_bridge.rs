//! Tauri boundary for linked native CAD operations.
use super::*;
use ovg_project_store::cad_link::CadLink;
use super::link_logic::{register,register_crs,reconcile,reconcile_all,restore_version};
#[tauri::command]
pub async fn native_cad_link_status(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,layer:Uuid,expected:String)->Reply<Option<CadLink>>{
 work(window,u.inner().clone(),move|s|s.with(handle,|store|store.cad_link(layer,unified::number(&expected)?).map_err(|_|"STORE_QUERY_FAILED"))).await
}
#[tauri::command]
pub async fn native_cad_link_register(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,layer:Uuid,asset:Uuid,expected:String,automatic:bool,assert_wgs84:bool)->Reply<String>{
 if !assert_wgs84{return Err("EXPLICIT_CRS_REQUIRED".into())}
 work(window,u.inner().clone(),move|s|s.with(handle,|store|Ok(register(store,layer,asset,unified::number(&expected)?,automatic)?.to_string()))).await
}
#[tauri::command]
pub async fn native_cad_link_automatic(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,layer:Uuid,expected:String,automatic:bool)->Reply<String>{
 work(window,u.inner().clone(),move|s|s.with(handle,|store|Ok(store.cad_link_automatic(layer,unified::number(&expected)?,automatic).map_err(|_|"CAD_LINK_UPDATE_FAILED")?.to_string()))).await
}
#[tauri::command]
pub async fn native_cad_link_reconcile(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,layer:Uuid,expected:String,operation:Uuid,automatic:bool)->Reply<Value>{
 work(window,u.inner().clone(),move|s|s.with(handle,|store|reconcile(store,layer,unified::number(&expected)?,operation,automatic))).await
}

#[tauri::command]
pub async fn native_cad_reconcile_all(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,expected:String,paused:Vec<Uuid>)->Reply<Value>{
 work(window,u.inner().clone(),move|s|s.with(handle,|store|reconcile_all(store,unified::number(&expected)?,&paused))).await
}

#[tauri::command]
pub async fn native_cad_link_history(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,layer:Uuid,expected:String)->Reply<Vec<Uuid>>{
 work(window,u.inner().clone(),move|s|s.with(handle,|store|store.cad_link_history(layer,unified::number(&expected)?).map_err(|_|"CAD_HISTORY_UNAVAILABLE"))).await
}
#[tauri::command]
pub async fn native_cad_link_restore(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,layer:Uuid,target:Uuid,expected:String,operation:Uuid)->Reply<Value>{
 work(window,u.inner().clone(),move|s|s.with(handle,|store|restore_version(store,layer,target,unified::number(&expected)?,operation))).await
}

#[tauri::command]
pub async fn native_cad_link_register_crs(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,layer:Uuid,asset:Uuid,expected:String,automatic:bool,source_epsg:u32)->Reply<String>{
 work(window,u.inner().clone(),move|s|s.with(handle,|store|Ok(register_crs(store,layer,asset,unified::number(&expected)?,automatic,source_epsg)?.to_string()))).await
}

#[tauri::command]
pub async fn native_cad_link_navigation(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,layer:Uuid,expected:String)->Reply<ovg_project_store::cad_link::CadNavigation>{
 work(window,u.inner().clone(),move|s|s.with(handle,|store|store.cad_link_navigation(layer,unified::number(&expected)?).map_err(|_|"CAD_HISTORY_UNAVAILABLE"))).await
}
#[tauri::command]
pub async fn native_cad_link_step(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,layer:Uuid,expected:String,operation:Uuid,redo:bool)->Reply<Value>{
 work(window,u.inner().clone(),move|s|s.with(handle,|store|{
  let rev=unified::number(&expected)?;
  let nav=store.cad_link_navigation(layer,rev).map_err(|_|"CAD_HISTORY_UNAVAILABLE")?;
  let target=if redo{nav.redo}else{nav.undo}.ok_or("CAD_HISTORY_END")?;
  restore_version(store,layer,target,rev,operation)
 })).await
}
