//! Display movement and bounded read-only secondary windows. The main WebView
//! remains the only owner of project/edit sessions.
use super::*;
use serde::{Deserialize,Serialize};
use std::collections::HashMap;
use std::sync::Mutex;
#[derive(Clone,Debug,PartialEq,Eq,Deserialize,Serialize)]
#[serde(deny_unknown_fields)]
pub struct DisplayKey{x:i32,y:i32,width:u32,height:u32}
#[derive(Serialize)]
pub struct Display{key:DisplayKey,name:String,scale:f64,current:bool}
#[derive(Clone,Debug,Deserialize,Serialize)]
#[serde(deny_unknown_fields)]
pub struct DetachedPayload{pub title:String,pub project:String,pub mode:String,pub status:String}
#[derive(Default)]
pub struct DetachedWindows(Mutex<HashMap<String,DetachedPayload>>);
fn key(m:&tauri::Monitor)->DisplayKey{DisplayKey{x:m.position().x,y:m.position().y,width:m.size().width,height:m.size().height}}
fn bounded_text(value:&str,max:usize)->bool{!value.is_empty()&&value.len()<=max&&!value.chars().any(char::is_control)}
fn valid_payload(p:&DetachedPayload)->bool{bounded_text(&p.title,512)&&bounded_text(&p.project,512)&&bounded_text(&p.mode,128)&&bounded_text(&p.status,1024)}
fn detached_trusted(window:&WebviewWindow)->Reply<()>{
 let u=window.url().map_err(|_|"UNTRUSTED_WINDOW".to_owned())?;
 if desktop_authority::trusted_detached(window.label(),u.scheme(),u.host_str(),u.port(),u.username(),u.password()){Ok(())}else{Err("UNTRUSTED_WINDOW".into())}
}
#[tauri::command]
pub fn desktop_displays(window:WebviewWindow)->Reply<Vec<Display>>{
 trusted(&window)?;
 let current=window.current_monitor().map_err(|_|"DISPLAY_UNAVAILABLE")?.as_ref().map(key);
 let monitors=window.available_monitors().map_err(|_|"DISPLAY_UNAVAILABLE")?;
 if monitors.len()>32{return Err("DISPLAY_LIMIT".into())}
 Ok(monitors.iter().enumerate().map(|(i,m)|{let k=key(m);Display{current:current.as_ref()==Some(&k),key:k,name:m.name().cloned().unwrap_or_else(||format!("Display {}",i+1)),scale:m.scale_factor()}}).collect())
}
#[tauri::command]
pub fn desktop_move_display(window:WebviewWindow,target:DisplayKey)->Reply<()>{
 trusted(&window)?;
 let monitors=window.available_monitors().map_err(|_|"DISPLAY_UNAVAILABLE")?;
 let monitor=monitors.iter().find(|m|key(m)==target).ok_or("DISPLAY_CHANGED")?;
 if window.is_fullscreen().map_err(|_|"DISPLAY_UNAVAILABLE")?{return Err("EXIT_FULLSCREEN_FIRST".into())}
 let area=monitor.work_area();let s=window.inner_size().map_err(|_|"DISPLAY_UNAVAILABLE")?;
 let (x,y,w,h)=placement(area.position.x,area.position.y,area.size.width,area.size.height,s.width,s.height)?;
 if window.is_maximized().map_err(|_|"DISPLAY_UNAVAILABLE")?{window.unmaximize().map_err(|_|"DISPLAY_MOVE_UNSUPPORTED")?}
 window.set_size(tauri::PhysicalSize::new(w,h)).map_err(|_|"DISPLAY_MOVE_UNSUPPORTED")?;
 window.set_position(tauri::PhysicalPosition::new(x,y)).map_err(|_|"DISPLAY_MOVE_UNSUPPORTED")?;
 Ok(())
}
#[tauri::command]
pub async fn desktop_open_detached(window:WebviewWindow,state:State<'_,DetachedWindows>,payload:DetachedPayload)->Reply<String>{
 trusted(&window)?;if !valid_payload(&payload){return Err("INVALID_DETACHED_PAYLOAD".into())}
 let label=format!("detached-{}",Uuid::new_v4().simple());
 {
  let mut items=state.0.lock().map_err(|_|"SESSION_FAILED".to_owned())?;
  if items.len()>=4{return Err("RESOURCE_LIMIT".into())}
  items.insert(label.clone(),payload.clone());
 }
 let app=window.app_handle().clone();
 let built=tauri::WebviewWindowBuilder::new(&app,&label,tauri::WebviewUrl::App("index.html".into()))
  .title(payload.title.clone()).inner_size(520.0,420.0).min_inner_size(320.0,240.0)
  .initialization_script("window.__OVG_NATIVE_DETACHED__=true;").build();
 match built {
  Ok(child)=>{if !state.0.lock().map_err(|_|"SESSION_FAILED".to_owned())?.contains_key(&label){let _=child.close();return Err("DETACHED_WINDOW_STALE".into())}Ok(label)},
  Err(_)=>{if let Ok(mut items)=state.0.lock(){items.remove(&label);}Err("DETACHED_WINDOW_FAILED".into())}
 }
}
#[tauri::command]
pub fn desktop_detached_snapshot(window:WebviewWindow,state:State<'_,DetachedWindows>)->Reply<DetachedPayload>{
 detached_trusted(&window)?;
 state.0.lock().map_err(|_|"SESSION_FAILED".to_owned())?.get(window.label()).cloned().ok_or_else(||"DETACHED_WINDOW_STALE".into())
}
#[tauri::command]
pub fn desktop_update_detached(window:WebviewWindow,state:State<'_,DetachedWindows>,label:String,payload:DetachedPayload)->Reply<bool>{
 trusted(&window)?;
 if !desktop_authority::trusted_detached(&label,"tauri",Some("localhost"),None,"",None)||!valid_payload(&payload){return Err("INVALID_DETACHED_PAYLOAD".into())}
 let mut items=state.0.lock().map_err(|_|"SESSION_FAILED".to_owned())?;
 if !items.contains_key(&label){return Ok(false)}
 if window.app_handle().get_webview_window(&label).is_some(){items.insert(label,payload);Ok(true)}else{items.remove(&label);Ok(false)}
}
#[tauri::command]
pub fn desktop_close_detached(window:WebviewWindow,state:State<'_,DetachedWindows>)->Reply<()>{
 trusted(&window)?;close_all(window.app_handle(),state.inner());Ok(())
}
fn close_all(app:&tauri::AppHandle,state:&DetachedWindows){
 let labels=state.0.lock().map(|mut items|{let labels=items.keys().cloned().collect::<Vec<_>>();items.clear();labels}).unwrap_or_default();
 for label in labels{if let Some(child)=app.get_webview_window(&label){let _=child.close();}}
}
pub fn cleanup_window(window:&tauri::Window){
 let Some(state)=window.try_state::<DetachedWindows>() else{return};
 if window.label()=="main"{close_all(window.app_handle(),state.inner());return}
 // Only remove labels registered by the trusted owner, even if the WebView is gone.
 if let Ok(mut items)=state.0.lock(){items.remove(window.label());};
}
fn placement(x:i32,y:i32,width:u32,height:u32,inner_w:u32,inner_h:u32)->Result<(i32,i32,u32,u32),&'static str>{
 if width<480||height<360||width>65536||height>65536||inner_w==0||inner_h==0{return Err("DISPLAY_SIZE_UNSUPPORTED")}
 let w=inner_w.min(width-64);let h=inner_h.min(height-64);
 let px=x.checked_add(16).ok_or("DISPLAY_SIZE_UNSUPPORTED")?;let py=y.checked_add(16).ok_or("DISPLAY_SIZE_UNSUPPORTED")?;
 Ok((px,py,w,h))
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn negative_origin_and_small_display(){assert_eq!(placement(-1920,-200,1920,1040,2560,1440).unwrap(),(-1904,-184,1856,976));assert!(placement(0,0,100,100,800,600).is_err());assert!(placement(i32::MAX,0,1920,1080,800,600).is_err());}
 #[test]fn detached_payload_bounds(){assert!(valid_payload(&DetachedPayload{title:"Overview".into(),project:"Project".into(),mode:"GIS".into(),status:"Ready".into()}));assert!(!valid_payload(&DetachedPayload{title:"Overview".into(),project:"Project".into(),mode:"GIS".into(),status:"bad\nstatus".into()}));}
}
