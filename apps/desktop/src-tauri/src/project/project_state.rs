//! Non-authoritative presentation metadata. Never stores feature edits or source credentials.
use serde::{Serialize,Deserialize};
use serde_json::Value;
use std::{collections::HashSet,fs,io::{Read,Write},path::Path};
use uuid::Uuid;
type Result<T>=std::result::Result<T,&'static str>;
// 33 layers x MAX_STYLE_DOC plus bookmarks; the backup manifest bound follows this.
pub const MAX:usize=640*1024;
const MAX_STYLE_DOC:usize=16*1024;
const MAX_BOOKMARKS:usize=64;
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct View{pub lon:f64,pub lat:f64,pub zoom:f64,pub bearing:f64,pub pitch:f64}
impl Default for View{fn default()->Self{Self{lon:106.7,lat:11.,zoom:5.,bearing:0.,pitch:0.}}}
impl View{
 fn valid(&self)->bool{
  let v=self;
  [v.lon,v.lat,v.zoom,v.bearing,v.pitch].iter().all(|n|n.is_finite())&&v.lon.abs()<=180.&&v.lat.abs()<=85.051129&&(0.0..=24.).contains(&v.zoom)&&v.bearing.abs()<=360.&&(0.0..=85.).contains(&v.pitch)
 }
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Style{pub color:String,pub opacity:f64,
 #[serde(default,skip_serializing_if="Option::is_none")]pub size:Option<f64>,
 #[serde(default,skip_serializing_if="Option::is_none")]pub stroke:Option<String>}
fn hex(s:&str)->bool{s.len()==7&&s.starts_with('#')&&s.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)}
impl Default for Style{fn default()->Self{Self{color:"#1976a3".into(),opacity:0.25,size:None,stroke:None}}}
/// `view` is the shared Web style document (renderer, classes, rules, labels). The
/// renderer re-cleans it on read; the host only bounds its size and shape.
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LayerView{pub id:String,pub visible:bool,pub style:Style,
 #[serde(default,skip_serializing_if="Option::is_none")]pub view:Option<Value>}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Bookmark{pub name:String,pub view:View}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ProjectState{pub version:u32,pub revision:u64,pub view:View,pub active:String,pub layers:Vec<LayerView>,
 #[serde(default,skip_serializing_if="Vec::is_empty")]pub bookmarks:Vec<Bookmark>}
fn layer(id:String,visible:bool)->LayerView{LayerView{id,visible,style:Style::default(),view:None}}
impl ProjectState{
 pub fn initial()->Self{Self{version:1,revision:0,view:View::default(),active:"root".into(),layers:vec![layer("root".into(),true)],bookmarks:Vec::new()}}
 pub fn validate(&self,known:&HashSet<String>)->Result<()>{
  if self.version!=1||self.revision>9_007_199_254_740_991||self.layers.is_empty()||self.layers.len()>33{return Err("INVALID_PROJECT_STATE")}
  if !self.view.valid(){return Err("INVALID_VIEW")}
  let mut seen=HashSet::new();
  for l in &self.layers{
    if !known.contains(&l.id)||!seen.insert(l.id.as_str())||!hex(&l.style.color)||l.style.stroke.as_ref().is_some_and(|s|!hex(s))||l.style.size.is_some_and(|n|!n.is_finite()||!(1.0..=32.).contains(&n))||!l.style.opacity.is_finite()||!(0.0..=1.).contains(&l.style.opacity){return Err("INVALID_LAYER_VIEW")}
    if l.view.as_ref().is_some_and(|v|!v.is_object()||v.to_string().len()>MAX_STYLE_DOC){return Err("INVALID_STYLE_DOCUMENT")}
  }
  if self.bookmarks.len()>MAX_BOOKMARKS||self.bookmarks.iter().any(|b|b.name.trim().is_empty()||b.name.len()>120||b.name.chars().any(char::is_control)||!b.view.valid()){return Err("INVALID_BOOKMARK")}
  if !seen.contains("root")||!self.layers.iter().any(|l|l.id==self.active&&l.visible){return Err("INVALID_ACTIVE_LAYER")}Ok(())
 }
 pub fn reconcile(&mut self,ids:&[Uuid]){
   let known=known(ids);
   self.layers.retain(|l|known.contains(&l.id));
   for id in std::iter::once("root".to_owned()).chain(ids.iter().map(Uuid::to_string)){
     if !self.layers.iter().any(|l|l.id==id){self.layers.push(layer(id,false));}
   }
   if !self.layers.iter().any(|l|l.id==self.active&&l.visible){self.active="root".into();if let Some(l)=self.layers.iter_mut().find(|l|l.id=="root"){l.visible=true}}
 }
}
pub fn known(ids:&[Uuid])->HashSet<String>{std::iter::once("root".to_owned()).chain(ids.iter().map(Uuid::to_string)).collect()}
pub fn read(dir:&Path,ids:&[Uuid])->Result<ProjectState>{
 let p=dir.join("project-state.json");
 let mut s=match fs::symlink_metadata(&p){
  Err(e) if e.kind()==std::io::ErrorKind::NotFound=>ProjectState::initial(),
  Ok(m) if m.file_type().is_file()&&m.len()<=MAX as u64=>{
   let mut b=Vec::new();fs::File::open(&p).map_err(|_|"STORAGE_UNAVAILABLE")?.take(MAX as u64+1).read_to_end(&mut b).map_err(|_|"INVALID_PROJECT_STATE")?;
   if b.len()>MAX{return Err("RESOURCE_LIMIT")}
   serde_json::from_slice(&b).map_err(|_|"INVALID_PROJECT_STATE")?
  },_=>return Err("INVALID_PROJECT_STATE")
 };
 s.reconcile(ids);s.validate(&known(ids))?;Ok(s)
}
pub fn save(dir:&Path,ids:&[Uuid],mut next:ProjectState,expected:u64)->Result<ProjectState>{
 let current=read(dir,ids)?;
 if current.revision!=expected||next.revision!=expected{return Err("REVISION_CONFLICT")}
 next.revision=expected.checked_add(1).ok_or("RESOURCE_LIMIT")?;
 next.validate(&known(ids))?;write_exact(dir,&next)?;Ok(next)
}
pub fn write_exact(dir:&Path,s:&ProjectState)->Result<()>{
 let data=serde_json::to_vec(s).map_err(|_|"INVALID_PROJECT_STATE")?;
 if data.len()>MAX{return Err("RESOURCE_LIMIT")}
 let mut tmp=tempfile::NamedTempFile::new_in(dir).map_err(|_|"STORAGE_UNAVAILABLE")?;
 tmp.write_all(&data).map_err(|_|"STORAGE_UNAVAILABLE")?;
 tmp.as_file().sync_all().map_err(|_|"STORAGE_UNAVAILABLE")?;
 tmp.persist(dir.join("project-state.json")).map_err(|_|"STORAGE_UNAVAILABLE")?;
 Ok(())
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn persists_and_rejects_stale_state(){
  let d=tempfile::tempdir().unwrap();let id=Uuid::new_v4();
  let mut s=read(d.path(),&[id]).unwrap();s.view.zoom=13.;
  s.layers[1].visible=true;s.active=id.to_string();
  let saved=save(d.path(),&[id],s.clone(),0).unwrap();assert_eq!(saved.revision,1);
  assert_eq!(read(d.path(),&[id]).unwrap(),saved);
  assert!(save(d.path(),&[id],s,0).is_err());
 }
 #[test]fn legacy_symbol_and_extended_style_roundtrip(){
  let d=tempfile::tempdir().unwrap();let legacy:Style=serde_json::from_str(r##"{"color":"#1976a3","opacity":0.25}"##).unwrap();assert_eq!(legacy,Style::default());
  let mut s=ProjectState::initial();s.layers[0].style.size=Some(12.);s.layers[0].style.stroke=Some("#112233".into());let saved=save(d.path(),&[],s,0).unwrap();assert_eq!(read(d.path(),&[]).unwrap(),saved);
  let mut invalid=saved.clone();invalid.layers[0].style.size=Some(33.);assert!(save(d.path(),&[],invalid,1).is_err());let mut invalid=saved;invalid.layers[0].style.stroke=Some("url(x)".into());assert!(save(d.path(),&[],invalid,1).is_err());
 }
 #[test]fn rejects_unknown_layer_and_invalid_style(){
  let d=tempfile::tempdir().unwrap();let mut s=ProjectState::initial();
  s.layers[0].style.color="url(https://example.org)".into();assert!(save(d.path(),&[],s,0).is_err());
 }
 #[test]fn legacy_file_loads_and_style_document_and_bookmarks_roundtrip(){
  let d=tempfile::tempdir().unwrap();
  // Written before SPEC 088: no style documents and no bookmarks.
  std::fs::write(d.path().join("project-state.json"),br##"{"version":1,"revision":3,"view":{"lon":106.7,"lat":11.0,"zoom":5.0,"bearing":0.0,"pitch":0.0},"active":"root","layers":[{"id":"root","visible":true,"style":{"color":"#1976a3","opacity":0.25}}]}"##).unwrap();
  let mut s=read(d.path(),&[]).unwrap();assert_eq!(s.revision,3);assert!(s.bookmarks.is_empty()&&s.layers[0].view.is_none());
  assert!(!String::from_utf8(serde_json::to_vec(&s).unwrap()).unwrap().contains("bookmarks"));
  s.layers[0].view=Some(serde_json::json!({"renderer":"categorized","categoryField":"zone","labelField":"name"}));
  s.bookmarks.push(Bookmark{name:"Trung tâm".into(),view:View{zoom:14.,..View::default()}});
  let saved=save(d.path(),&[],s,3).unwrap();assert_eq!(read(d.path(),&[]).unwrap(),saved);
  let mut big=saved.clone();big.layers[0].view=Some(serde_json::json!({"x":"a".repeat(MAX_STYLE_DOC)}));assert_eq!(save(d.path(),&[],big,4).unwrap_err(),"INVALID_STYLE_DOCUMENT");
  let mut bad=saved.clone();bad.layers[0].view=Some(serde_json::json!([1]));assert!(save(d.path(),&[],bad,4).is_err());
  let mut bad=saved.clone();bad.bookmarks[0].name="\n".into();assert_eq!(save(d.path(),&[],bad,4).unwrap_err(),"INVALID_BOOKMARK");
  let mut bad=saved.clone();bad.bookmarks[0].view.zoom=30.;assert_eq!(save(d.path(),&[],bad,4).unwrap_err(),"INVALID_BOOKMARK");
  let mut bad=saved;bad.bookmarks=vec![bad.bookmarks[0].clone();65];assert_eq!(save(d.path(),&[],bad,4).unwrap_err(),"INVALID_BOOKMARK");
 }
}
