//! Explicit movement of the existing workspace; no second project session.
use super::*;
use serde::{Deserialize,Serialize};
#[derive(Clone,Debug,PartialEq,Eq,Deserialize,Serialize)]
#[serde(deny_unknown_fields)]
pub struct DisplayKey{x:i32,y:i32,width:u32,height:u32}
#[derive(Serialize)]
pub struct Display{key:DisplayKey,name:String,scale:f64,current:bool}
fn key(m:&tauri::Monitor)->DisplayKey{DisplayKey{x:m.position().x,y:m.position().y,width:m.size().width,height:m.size().height}}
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
fn placement(x:i32,y:i32,width:u32,height:u32,inner_w:u32,inner_h:u32)->Result<(i32,i32,u32,u32),&'static str>{
 // 64 physical px spare for decorations and 16 px left/top inset.
 if width<480||height<360||width>65536||height>65536||inner_w==0||inner_h==0{return Err("DISPLAY_SIZE_UNSUPPORTED")}
 let w=inner_w.min(width-64);let h=inner_h.min(height-64);
 let px=x.checked_add(16).ok_or("DISPLAY_SIZE_UNSUPPORTED")?;let py=y.checked_add(16).ok_or("DISPLAY_SIZE_UNSUPPORTED")?;
 Ok((px,py,w,h))
}
#[cfg(test)]mod tests{use super::*;#[test]fn negative_origin_and_small_display(){assert_eq!(placement(-1920,-200,1920,1040,2560,1440).unwrap(),(-1904,-184,1856,976));assert!(placement(0,0,100,100,800,600).is_err());assert!(placement(i32::MAX,0,1920,1080,800,600).is_err());}}
