//! Fixed typed OpenVietCAD protocol-1 stdio adapter. No raw JSON, script,
//! command, executable, network endpoint or path supplied by the renderer.
//! Process isolation is not an operating-system sandbox.
use super::*;
use std::{io::{BufRead,BufReader,Write},process::{Child,ChildStdin},sync::mpsc::{self,Receiver,RecvTimeoutError}};
const LINE:usize=4*1024*1024;
const ENGINE_TIME:Duration=Duration::from_secs(90);
// Process-wide bound: a renderer cannot start unbounded native child engines.
static ENGINE_BUSY:AtomicBool=AtomicBool::new(false);
struct EngineLease;
impl EngineLease{
 fn acquire()->R<Self>{ENGINE_BUSY.compare_exchange(false,true,Ordering::AcqRel,Ordering::Acquire).map(|_|Self).map_err(|_|"CAD_ENGINE_BUSY")}
}
impl Drop for EngineLease{fn drop(&mut self){ENGINE_BUSY.store(false,Ordering::Release)}}
const VIEWPORT_IDLE:Duration=Duration::from_secs(8);
const VIEWPORT_FRAMES:u32=120;
#[derive(Clone,Debug,PartialEq,Eq)]
struct ViewportKey{owner:Uuid,asset:Uuid,revision:u64,sha:String}
struct Viewport{
 key:ViewportKey,engine:Engine,dir:tempfile::TempDir,doc:u64,last:Instant,frames:u32,
}
impl Viewport{
 fn reusable(&self,key:&ViewportKey,now:Instant)->bool{
  &self.key==key&&self.frames<VIEWPORT_FRAMES&&viewport_fresh(self.last,self.engine.deadline,now)
 }
}
fn viewport_fresh(last:Instant,deadline:Instant,now:Instant)->bool{
 now.saturating_duration_since(last)<VIEWPORT_IDLE&&deadline.saturating_duration_since(now)>Duration::from_secs(2)
}
static VIEWPORT:std::sync::Mutex<Option<Viewport>>=std::sync::Mutex::new(None);
static VIEWPORT_SWEEPER:std::sync::OnceLock<()>=std::sync::OnceLock::new();
fn start_viewport_sweeper(){
 VIEWPORT_SWEEPER.get_or_init(||{std::thread::spawn(||loop{
  std::thread::sleep(Duration::from_millis(500));
  if let Ok(mut cache)=VIEWPORT.try_lock(){
   if cache.as_ref().is_some_and(|v|!viewport_fresh(v.last,v.engine.deadline,Instant::now())){cache.take();}
  }
 });});
}
fn release_idle_viewport()->R<()>{
 let mut cache=VIEWPORT.try_lock().map_err(|_|"CAD_ENGINE_BUSY")?;cache.take();Ok(())
}
/// Invalidate only the matching workspace on close. Lock is never held while
/// calling this function from the project-store critical section.
pub fn close_viewport(owner:Option<Uuid>){
 if let Ok(mut cache)=VIEWPORT.lock(){
  if cache.as_ref().is_some_and(|v|owner.is_none_or(|o|o==v.key.owner)){cache.take();}
 }
}
#[derive(Clone,Copy,Debug,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum CaptureRenderer{Cpu,Gpu,Auto}
impl CaptureRenderer{fn name(self)->&'static str{match self{Self::Cpu=>"cpu",Self::Gpu=>"gpu",Self::Auto=>"auto"}}}

#[derive(Clone,Copy,Debug,Deserialize,Serialize)]
#[serde(tag="type",rename_all="snake_case",deny_unknown_fields)]
pub enum EngineEdit{Move{dx:f64,dy:f64},Rotate{x:f64,y:f64,angle:f64},Scale{x:f64,y:f64,factor:f64}}
fn bounded(v:f64)->bool{v.is_finite()&&v.abs()<=1e12}
fn parameters(edit:EngineEdit)->R<Value>{match edit{
 EngineEdit::Move{dx,dy} if bounded(dx)&&bounded(dy)&&(dx!=0.||dy!=0.)=>Ok(serde_json::json!({"action":"move","vector":[dx,dy]})),
 EngineEdit::Rotate{x,y,angle} if bounded(x)&&bounded(y)&&angle.is_finite()&&angle.abs()<=360.&&angle.rem_euclid(360.)!=0.=>Ok(serde_json::json!({"action":"rotate","center":[x,y],"angle_deg":angle})),
 EngineEdit::Scale{x,y,factor} if bounded(x)&&bounded(y)&&factor.is_finite()&&(1e-6..=1e6).contains(&factor.abs())&&factor!=1.=>Ok(serde_json::json!({"action":"scale","center":[x,y],"factor":factor})),
 _=>Err("INVALID_CAD_TRANSFORM")
}}
fn valid_handle(h:&str)->bool{!h.is_empty()&&h.len()<=16&&h.bytes().all(|c|c.is_ascii_hexdigit()&&!c.is_ascii_lowercase())}
// Bind every native response to the negotiated protocol/session/document.
// These checks are against the exact pinned protocol, not caller input.
fn state_identity(state:&Value,session:&str,document:Option<u64>)->R<(u64,u64)>{
 if state["ok"]!=true||state["protocol"]!=1||state["mode"]!="headless"||state["session_id"].as_str()!=Some(session){return Err("CAD_ENGINE_DOCUMENT_INVALID")}
 let id=state["document_id"].as_u64().filter(|v|*v>0).ok_or("CAD_ENGINE_DOCUMENT_INVALID")?;
 if document.is_some_and(|v|v!=id){return Err("CAD_ENGINE_DOCUMENT_INVALID")}
 let revision=state["revision"].as_u64().ok_or("CAD_ENGINE_DOCUMENT_INVALID")?;
 Ok((id,revision))
}
fn completed_mutation(r:&Value,session:&str,document:u64,revision:u64,request_id:&str)->R<()>{
 if r["ok"]!=true||r["status"]!="completed"||r["request_id"].as_str()!=Some(request_id){return Err("CAD_ENGINE_MUTATION_UNVERIFIED")}
 let (_,after)=state_identity(&r["state"],session,Some(document))?;
 if after<revision{return Err("CAD_ENGINE_MUTATION_UNVERIFIED")}Ok(())
}
fn read_identity(r:&Value,document:u64)->R<()>{
 if r["ok"]!=true||r["document_id"].as_u64()!=Some(document){return Err("CAD_ENGINE_DOCUMENT_INVALID")}Ok(())
}
fn capture_backend(r:&Value,requested:CaptureRenderer)->R<&str>{
 let actual=r["renderer"].as_str().filter(|v|matches!(*v,"cpu"|"gpu")).ok_or("CAD_ENGINE_CAPTURE_INVALID")?;
 let fallback=r["gpu_fallback"].as_bool().ok_or("CAD_ENGINE_CAPTURE_INVALID")?;
 match(requested,actual,fallback){
  (CaptureRenderer::Cpu,"cpu",false)|(CaptureRenderer::Gpu,"gpu",false)|(CaptureRenderer::Auto,"gpu",false)|(CaptureRenderer::Auto,"cpu",true)=>{},
  _=>return Err("CAD_ENGINE_CAPTURE_INVALID")
 }
 if actual=="gpu"&&(!r["gpu_software"].is_boolean()||r["gpu_adapter"].as_str().is_none_or(|v|v.is_empty()||v.len()>1024)){return Err("CAD_ENGINE_CAPTURE_INVALID")}
 Ok(actual)
}
struct Engine{child:Child,input:Option<ChildStdin>,output:Receiver<R<Value>>,deadline:Instant,session:String,_lease:EngineLease}
impl Drop for Engine{fn drop(&mut self){self.input.take();let _=self.child.kill();let _=self.child.wait();}}
impl Engine{
 fn start(exe:&Path,dir:&Path)->R<Self>{
  // Mutating/readback operations preempt an idle render-only process.
  release_idle_viewport()?;
  Self::start_inner(exe,dir)
 }
 fn start_inner(exe:&Path,dir:&Path)->R<Self>{
  let lease=EngineLease::acquire()?;let mut cmd=Command::new(exe);cmd.arg("--serve").current_dir(dir).env_clear().stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
  for name in ["PATH","SystemRoot","WINDIR","COMSPEC","LANG","LC_ALL"]{if let Some(v)=std::env::var_os(name){cmd.env(name,v);}}
  for name in ["HOME","USERPROFILE","XDG_CONFIG_HOME","XDG_CACHE_HOME","APPDATA","LOCALAPPDATA","TEMP","TMP","TMPDIR"]{cmd.env(name,dir);}
  let mut child=cmd.spawn().map_err(|_|"CAD_ENGINE_START_FAILED")?;
  let (input,stdout)=match(child.stdin.take(),child.stdout.take()){
   (Some(i),Some(o))=>(i,o),_=>{let _=child.kill();let _=child.wait();return Err("CAD_ENGINE_PIPE_FAILED")}
  };
  let(tx,rx)=mpsc::sync_channel(1);
  std::thread::spawn(move||{
   let mut reader=BufReader::new(stdout);
   loop{
    let mut line=Vec::new();
    let n=match reader.by_ref().take((LINE+1)as u64).read_until(b'\n',&mut line){Ok(n)=>n,Err(_)=>{let _=tx.send(Err("CAD_ENGINE_PIPE_FAILED"));break}};
    if n==0{break}
    if n>LINE||line.last()!=Some(&b'\n'){let _=tx.send(Err("CAD_ENGINE_RESPONSE_LIMIT"));break}
    let v=serde_json::from_slice::<Value>(&line).map_err(|_|"CAD_ENGINE_INVALID_RESPONSE");
    let failed=v.is_err();if tx.send(v).is_err()||failed{break}
   }
  });
  let mut e=Self{child,input:Some(input),output:rx,deadline:Instant::now()+ENGINE_TIME,session:String::new(),_lease:lease};
  let greeting=e.receive()?;
  if greeting["ok"]!=true||greeting["ready"]!=true||greeting["session_id"].as_str().is_none_or(|v|v.is_empty()||v.len()>128){return Err("CAD_ENGINE_GREETING_INVALID")}
  e.session=greeting["session_id"].as_str().ok_or("CAD_ENGINE_GREETING_INVALID")?.to_owned();
  Ok(e)
 }
 fn receive(&mut self)->R<Value>{
  let remaining=self.deadline.checked_duration_since(Instant::now()).ok_or("CAD_ENGINE_TIMEOUT")?;
  match self.output.recv_timeout(remaining){Ok(v)=>v,Err(RecvTimeoutError::Timeout)=>Err("CAD_ENGINE_TIMEOUT"),Err(_)=>Err("CAD_ENGINE_EXITED")}
 }
 fn call(&mut self,request:Value)->R<Value>{
  if Instant::now()>self.deadline{return Err("CAD_ENGINE_TIMEOUT")}
  let mut data=serde_json::to_vec(&request).map_err(|_|"CAD_ENGINE_INVALID_REQUEST")?;
  if data.len()>2048{return Err("CAD_ENGINE_REQUEST_LIMIT")}data.push(b'\n');
  let input=self.input.as_mut().ok_or("CAD_ENGINE_EXITED")?;
  input.write_all(&data).and_then(|_|input.flush()).map_err(|_|"CAD_ENGINE_PIPE_FAILED")?;
  let r=self.receive()?;
  if r["ok"]!=true{return Err("CAD_ENGINE_OPERATION_REFUSED")}
  Ok(r)
 }
 fn mutate(&mut self,document:u64,mut request:Value)->R<Value>{
  let state=self.call(serde_json::json!({"protocol":1,"op":"state"}))?;
  let (_,revision)=state_identity(&state,&self.session,Some(document))?;
  request["session_id"]=serde_json::json!(self.session);request["revision"]=serde_json::json!(revision);
  let id=Uuid::new_v4().to_string();request["protocol"]=serde_json::json!(1);request["request_id"]=serde_json::json!(id);request["document_id"]=serde_json::json!(document);
  let r=self.call(request)?;
  completed_mutation(&r,&self.session,document,revision,&id)?;
  Ok(r["result"].clone())
 }
 fn open(&mut self,path:&Path)->R<u64>{
  let path=path.to_str().ok_or("INVALID_CAD_PATH")?;
  self.call(serde_json::json!({"op":"open","path":path}))?;
  let state=self.call(serde_json::json!({"protocol":1,"op":"state"}))?;
  state_identity(&state,&self.session,None).map(|(id,_)|id)
 }
 fn entities(&mut self,detail:&str)->R<std::collections::BTreeMap<String,Value>>{
  let state=self.call(serde_json::json!({"protocol":1,"op":"state"}))?;
  let (document,revision)=state_identity(&state,&self.session,None)?;
  let r=self.call(serde_json::json!({"protocol":1,"op":"query","detail":detail,"limit":513,"document_id":document,"session_id":self.session,"revision":revision}))?;
  read_identity(&r,document)?;
  let records=r["entities"].as_array().ok_or("CAD_ENGINE_INVALID_RESPONSE")?;
  if records.len()>512||r["count"].as_u64()!=Some(records.len()as u64)||r["returned"].as_u64()!=Some(records.len()as u64)||!r["next_offset"].is_null(){return Err("CAD_ENGINE_ENTITY_LIMIT")}
  let mut out=std::collections::BTreeMap::new();
  for v in records{let h=v["handle"].as_str().filter(|h|valid_handle(h)).ok_or("CAD_ENGINE_INVALID_HANDLE")?;
   if out.insert(h.into(),v.clone()).is_some(){return Err("CAD_ENGINE_DUPLICATE_HANDLE")}
  }
  Ok(out)
 }
}
fn supported(v:&Value)->bool{
 v["space"].as_str().is_some_and(|s|s.eq_ignore_ascii_case("*Model_Space"))&&v["type"].as_str().is_some_and(|s|matches!(s.to_ascii_lowercase().as_str(),"point"|"line"|"lwpolyline"|"polyline"|"arc"|"circle"|"hatch"|"insert"))
}
fn stage(store:&ovg_project_store::Store,asset:Uuid,revision:u64)->R<(tempfile::TempDir,PathBuf,ovg_project_store::asset_store::AssetMeta)>{
 if store.revision().map_err(|_|"STORE_QUERY_FAILED")?!=revision{return Err("REVISION_CONFLICT")}
 let a=store.assets().map_err(|_|"STORE_QUERY_FAILED")?.into_iter().find(|v|v.id==asset).ok_or("STALE_ASSET")?;
 let fmt=match a.kind.as_str(){"cad-native-dxf"=>"dxf","cad-native-dwg"=>"dwg",_=>return Err("CAD_FORMAT_UNSUPPORTED")};
 if a.bytes>MAX{return Err("FILE_LIMIT")}
 let dir=tempfile::tempdir().map_err(|_|"STORAGE_UNAVAILABLE")?;let path=dir.path().join(format!("input.{fmt}"));
 store.materialize_asset(asset,&path,&AtomicBool::new(false)).map_err(|_|"CAD_ASSET_READ_FAILED")?;drawing(&path,fmt)?;Ok((dir,path,a))
}
fn transform(exe:&Path,dir:&Path,src:&Path,dst:&Path,handle:&str,edit:EngineEdit)->R<String>{
 if !valid_handle(handle){return Err("CAD_ENGINE_INVALID_HANDLE")}
 let mut request=parameters(edit)?;
 let mut engine=Engine::start(exe,dir)?;let doc=engine.open(src)?;
 let before=engine.entities("full")?;let selected=before.get(handle).filter(|v|supported(v)).ok_or("CAD_ENGINE_ENTITY_UNSUPPORTED")?;
 request["op"]=serde_json::json!("entities_transform");request["handles"]=serde_json::json!([handle]);
 let r=engine.mutate(doc,request)?;
 if r["affected"].as_u64()!=Some(1)||r["created"].as_array().is_some_and(|a|!a.is_empty()){return Err("CAD_ENGINE_TRANSFORM_UNVERIFIED")}
 let after=engine.entities("full")?;
 if before.len()!=after.len(){return Err("CAD_ENGINE_FIDELITY_FAILED")}
 for(h,a)in &before{
  let b=after.get(h).ok_or("CAD_ENGINE_FIDELITY_FAILED")?;
  if h!=handle&&a!=b{return Err("CAD_ENGINE_DEPENDENT_EDIT_REFUSED")}
  if h==handle&&(a==b||a["type"]!=b["type"]||a["layer"]!=b["layer"]||a["owner"]!=b["owner"]){return Err("CAD_ENGINE_FIDELITY_FAILED")}
 }
 if selected["handle"]!=handle{return Err("CAD_ENGINE_FIDELITY_FAILED")}
 verified_save(&mut engine,doc,dst)
}
fn verified_save(engine:&mut Engine,doc:u64,dst:&Path)->R<String>{
 let dst_text=dst.to_str().ok_or("INVALID_CAD_PATH")?;
 let result=engine.mutate(doc,serde_json::json!({"op":"save_verified","path":dst_text,"overwrite":false,"allow_lossy":false}))?;
 let sha=result["sha256"].as_str().filter(|s|s.len()==64).ok_or("CAD_ENGINE_SAVE_UNVERIFIED")?;
 if result["verified"]!=true||digest(dst,MAX)?.1!=sha{return Err("CAD_ENGINE_SAVE_UNVERIFIED")}
 drawing(dst,format(dst)?)?;Ok(sha.into())
}
type Records=std::collections::BTreeMap<String,Value>;
fn unchanged_others(before:&Records,after:&Records,handle:&str)->R<()>{
 if before.len()!=after.len(){return Err("CAD_ENGINE_FIDELITY_FAILED")}
 for(h,a)in before{let b=after.get(h).ok_or("CAD_ENGINE_FIDELITY_FAILED")?;
  if h!=handle&&a!=b{return Err("CAD_ENGINE_DEPENDENT_EDIT_REFUSED")}
  if h==handle&&(a==b||a["type"]!=b["type"]||a["layer"]!=b["layer"]||a["owner"]!=b["owner"]){return Err("CAD_ENGINE_FIDELITY_FAILED")}
 }Ok(())
}
#[derive(Clone,Debug,Deserialize,Serialize)]
#[serde(tag="type",rename_all="snake_case",deny_unknown_fields)]
pub enum EngineStep{Transform{entity:String,edit:EngineEdit},Undo,Redo}
// Persist only typed commands, never arbitrary engine requests. Rebuild the
// engine's actual native history from an immutable base when reopening a
// command-authored version. History fingerprints bound adapter memory.
const REPLAY_LIMIT:usize=64;
fn fingerprint(records:&Records)->R<[u8;32]>{
 let bytes=serde_json::to_vec(records).map_err(|_|"CAD_ENGINE_INVALID_RESPONSE")?;
 if bytes.len()>LINE{return Err("CAD_ENGINE_RESPONSE_LIMIT")}
 Ok(Sha256::digest(bytes).into())
}
#[derive(Debug)]
struct HistoryCursor{position:usize,length:usize}
impl HistoryCursor{
 fn new()->Self{Self{position:0,length:1}}
 fn step(&mut self,step:&EngineStep)->R<()>{
  match step{
   EngineStep::Transform{entity,edit}=>{if !valid_handle(entity){return Err("CAD_ENGINE_INVALID_HANDLE")}parameters(*edit)?;self.position+=1;self.length=self.position+1;},
   EngineStep::Undo=>{self.position=self.position.checked_sub(1).ok_or("CAD_ENGINE_HISTORY_END")?;},
   EngineStep::Redo=>{if self.position+1>=self.length{return Err("CAD_ENGINE_HISTORY_END")}self.position+=1;}
  }Ok(())
 }
}
struct NativeHistory{states:Vec<[u8;32]>,cursor:HistoryCursor,current:Records}
impl NativeHistory{
 fn start(engine:&mut Engine)->R<Self>{
  let current=engine.entities("full")?;
  Ok(Self{states:vec![fingerprint(&current)?],cursor:HistoryCursor::new(),current})
 }
 fn apply(&mut self,engine:&mut Engine,doc:u64,steps:&[EngineStep])->R<()>{
  if steps.is_empty()||steps.len()>16{return Err("CAD_ENGINE_BATCH_LIMIT")}
  let initial=fingerprint(&self.current)?;
  for step in steps{
   self.cursor.step(step)?;
   let after=match step{
    EngineStep::Transform{entity,edit}=>{
     if !self.current.get(entity).is_some_and(supported){return Err("CAD_ENGINE_ENTITY_UNSUPPORTED")}
     let mut req=parameters(*edit)?;req["op"]=serde_json::json!("entities_transform");req["handles"]=serde_json::json!([entity]);
     let r=engine.mutate(doc,req)?;
     if r["affected"].as_u64()!=Some(1)||r["created"].as_array().is_some_and(|a|!a.is_empty()){return Err("CAD_ENGINE_TRANSFORM_UNVERIFIED")}
     let after=engine.entities("full")?;unchanged_others(&self.current,&after,entity)?;
     self.states.truncate(self.cursor.position);self.states.push(fingerprint(&after)?);after
    },
    EngineStep::Undo|EngineStep::Redo=>{
     let undo=matches!(step,EngineStep::Undo);
     engine.mutate(doc,serde_json::json!({"op":if undo{"undo"}else{"redo"}}))?;
     let after=engine.entities("full")?;
     if fingerprint(&after)?!=self.states[self.cursor.position]{return Err(if undo{"CAD_ENGINE_UNDO_UNVERIFIED"}else{"CAD_ENGINE_REDO_UNVERIFIED"})}
     after
    }
   };
   self.current=after;
  }
  if fingerprint(&self.current)?==initial{return Err("CAD_DRAWING_UNCHANGED")}Ok(())
 }
}
fn execute_steps(engine:&mut Engine,doc:u64,steps:&[EngineStep])->R<()>{NativeHistory::start(engine)?.apply(engine,doc,steps)}
/// Walk only consecutive command receipts; external editor/import/restore
/// versions deliberately start a new stack. Never follow caller-supplied paths.
fn history_plan(store:&ovg_project_store::Store,asset:Uuid,rev:u64)->R<(Uuid,Vec<Vec<EngineStep>>,HistoryCursor,usize)>{
 let assets=store.assets().map_err(|_|"CAD_HISTORY_UNAVAILABLE")?;
 if !assets.iter().any(|a|a.id==asset&&matches!(a.kind.as_str(),"cad-native-dxf"|"cad-native-dwg")){return Err("STALE_ASSET")}
 let versions=store.cad_versions().map_err(|_|"CAD_HISTORY_UNAVAILABLE")?;
 let mut at=asset;let mut receipts=Vec::new();let mut seen=std::collections::HashSet::new();let mut total=0;
 while let Some(raw)=store.cad_commands(at,rev).map_err(|_|"CAD_HISTORY_UNAVAILABLE")?{
  if !seen.insert(at)||seen.len()>32{return Err("CAD_HISTORY_INVALID")}
  let steps:Vec<EngineStep>=serde_json::from_value(raw).map_err(|_|"CAD_HISTORY_INVALID")?;
  if steps.is_empty()||steps.len()>16{return Err("CAD_HISTORY_INVALID")}
  total+=steps.len();if total>REPLAY_LIMIT{return Err("CAD_HISTORY_REPLAY_LIMIT")}
  receipts.push(steps);at=versions.iter().find(|v|v.asset==at).ok_or("CAD_HISTORY_INVALID")?.parent;
 }
 receipts.reverse();let mut cursor=HistoryCursor::new();
 for steps in &receipts{for step in steps{cursor.step(step)?;}}
 Ok((at,receipts,cursor,total))
}
fn checked_document(engine:&mut Engine,doc:u64)->R<Value>{
 let state=engine.call(serde_json::json!({"protocol":1,"op":"state"}))?;
 state_identity(&state,&engine.session,Some(doc))?;
 if state["block_editor"]!=Value::Null||state["xrefs"].as_array().is_none_or(|v|!v.is_empty()){return Err("CAD_HISTORY_EXTERNAL_CONTEXT")}
 let audit=engine.call(serde_json::json!({"protocol":1,"op":"audit","document_id":doc}))?;
 read_identity(&audit,doc)?;
 if audit["summary"]["errors"].as_u64()!=Some(0)||audit["target"]["lossless"]!=true{return Err("CAD_HISTORY_AUDIT_FAILED")}
 // Compare native audit manifest and exact full entity records, not volatile
 // session IDs, camera, source path or timestamps.
 let records=engine.entities("full")?;
 let tables=engine.call(serde_json::json!({"op":"records","collection":"all","limit":2049}))?;
 read_identity(&tables,doc)?;
 let rows=tables["records"].as_array().filter(|v|v.len()<=2048&&tables["count"].as_u64()==Some(v.len()as u64)&&tables["next_offset"].is_null()).ok_or("CAD_HISTORY_RECORD_LIMIT")?;
 let mut stable=Vec::new();
 for row in rows{
  if row["collection"]=="header"{continue} // timestamp/handle seed may be regenerated by verified save
  let encoded = if row["collection"] == "document" {
   // The document record includes the private staging filename. It is not a
   // drawing property and differs between the receipt base and saved version.
   let mut document = row.clone();
   document["properties"].as_object_mut().ok_or("CAD_HISTORY_INVALID")?.remove("source_path");
   serde_json::to_string(&document)
  } else {
   serde_json::to_string(row)
  };
  stable.push(encoded.map_err(|_|"CAD_HISTORY_INVALID")?);
 }stable.sort();
 let header=engine.call(serde_json::json!({"op":"header"}))?;
 Ok(serde_json::json!({"entities":records,"records":stable,"header":header,"manifest":audit["manifest"],"bounds":audit["bounds"],"version":audit["source"]["version"],"target":audit["target"]}))
}
fn continue_history(exe:&Path,dir:&Path,current:&Path,base:&Path,receipts:&[Vec<EngineStep>],steps:&[EngineStep],dst:&Path)->R<String>{
 let expected={let mut e=Engine::start(exe,dir)?;let doc=e.open(current)?;checked_document(&mut e,doc)?};
 let mut e=Engine::start(exe,dir)?;let doc=e.open(base)?;
 let mut h=NativeHistory::start(&mut e)?;
 for batch in receipts{h.apply(&mut e,doc,batch)?;}
 if checked_document(&mut e,doc)?!=expected{return Err("CAD_HISTORY_REPLAY_MISMATCH")}
 h.apply(&mut e,doc,steps)?;
 verified_save(&mut e,doc,dst)
}
#[derive(Clone,Debug,Deserialize)]
#[serde(tag="type",rename_all="snake_case",deny_unknown_fields)]
pub enum GisCreate{Point,Line,Polyline,Hatch,Circle{radius:f64},Arc{radius:f64,start:f64,end:f64},Block{name:String,scale:f64,rotation:f64}}
fn xy(v:&Value)->R<[f64;2]>{
 let a=v.as_array().filter(|v|v.len()==2).ok_or("CAD_GIS_XY_REQUIRED")?;
 Ok([a[0].as_f64().filter(|v|bounded(*v)).ok_or("INVALID_X")?,a[1].as_f64().filter(|v|bounded(*v)).ok_or("INVALID_Y")?])
}
fn gis_definition(g:&Value,kind:&GisCreate)->R<Value>{
 let coords=&g["coordinates"];
 let points=|v:&Value|->R<Vec<[f64;2]>>{let a=v.as_array().filter(|a|a.len()<=32).ok_or("CAD_CREATE_VERTEX_LIMIT")?;a.iter().map(xy).collect()};
 match kind{
  GisCreate::Point if g["type"]=="Point"=>Ok(serde_json::json!({"type":"Point","location":xy(coords)?})),
  GisCreate::Line if g["type"]=="LineString"=>{let p=points(coords)?;if p.len()!=2||p[0]==p[1]{return Err("CAD_LINE_REQUIRES_TWO_POINTS")}Ok(serde_json::json!({"type":"Line","start":p[0],"end":p[1]}))},
  GisCreate::Polyline if g["type"]=="LineString"=>{let mut p=points(coords)?;let closed=p.first()==p.last();if closed{p.pop();}if p.len()<2||p.windows(2).any(|w|w[0]==w[1]){return Err("CAD_INVALID_POLYLINE")}Ok(serde_json::json!({"type":"LwPolyline","vertices":p,"closed":closed}))},
  GisCreate::Hatch if g["type"]=="Polygon"=>{let rings=coords.as_array().filter(|a|a.len()==1).ok_or("CAD_HATCH_SINGLE_RING_REQUIRED")?;let p=points(&rings[0])?;if p.len()<4||p.first()!=p.last(){return Err("CAD_HATCH_CLOSED_REQUIRED")}Ok(serde_json::json!({"type":"Hatch","boundary":p,"solid":true}))},
  GisCreate::Circle{radius} if g["type"]=="Point"&&bounded(*radius)&&*radius>0.=>Ok(serde_json::json!({"type":"Circle","center":xy(coords)?,"radius":radius})),
  GisCreate::Arc{radius,start,end} if g["type"]=="Point"&&bounded(*radius)&&*radius>0.&&(0. ..=360.).contains(start)&&(0. ..=360.).contains(end)&&(end-start).rem_euclid(360.)>1e-10=>Ok(serde_json::json!({"type":"Arc","center":xy(coords)?,"radius":radius,"start_angle_deg":start,"end_angle_deg":end})),
  GisCreate::Block{name,scale,rotation} if g["type"]=="Point"&&!name.is_empty()&&name.len()<=128&&!name.starts_with('*')&&!name.chars().any(char::is_control)&&bounded(*scale)&&*scale>=1e-6&&*scale<=1e6&&(-360. ..=360.).contains(rotation)=>Ok(serde_json::json!({"type":"Insert","block":name,"position":xy(coords)?,"scale":scale,"rotation_deg":rotation})),
  _=>Err("CAD_CREATE_GEOMETRY_OR_PARAMETERS_INVALID")
 }
}
fn create_entity(engine:&mut Engine,doc:u64,definition:Value)->R<String>{
 let before=engine.entities("full")?;
 let expected=definition["type"].as_str().ok_or("CAD_CREATE_GEOMETRY_OR_PARAMETERS_INVALID")?.to_ascii_lowercase();
 let r=engine.mutate(doc,serde_json::json!({"op":"entities_create","entities":[definition]}))?;
 let handles=r["handles"].as_array().filter(|a|a.len()==1).ok_or("CAD_ENGINE_CREATE_UNVERIFIED")?;
 let h=handles[0].as_str().filter(|h|valid_handle(h)&&!before.contains_key(*h)).ok_or("CAD_ENGINE_CREATE_UNVERIFIED")?;
 if r["created"].as_u64()!=Some(1){return Err("CAD_ENGINE_CREATE_UNVERIFIED")}
 let after=engine.entities("full")?;
 if after.len()!=before.len()+1||before.iter().any(|(k,v)|after.get(k)!=Some(v)){return Err("CAD_ENGINE_DEPENDENT_EDIT_REFUSED")}
 let entity=after.get(h).filter(|e|supported(e)).ok_or("CAD_ENGINE_CREATE_UNVERIFIED")?;
 if entity["type"].as_str().map(str::to_ascii_lowercase)!=Some(expected){return Err("CAD_ENGINE_CREATE_UNVERIFIED")}Ok(h.into())
}
fn matrix(v:&Value)->R<[f64;6]>{
 let a=v.as_array().filter(|a|a.len()==6).ok_or("CAD_ENGINE_CAPTURE_MATRIX_INVALID")?;
 let mut out=[0.;6];for(i,v)in a.iter().enumerate(){out[i]=v.as_f64().filter(|v|v.is_finite()).ok_or("CAD_ENGINE_CAPTURE_MATRIX_INVALID")?}
 let det=out[0]*out[3]-out[1]*out[2];if !det.is_finite()||det==0.{return Err("CAD_ENGINE_CAPTURE_MATRIX_INVALID")}Ok(out)
}
fn capture(engine:&mut Engine,doc:u64,dir:&Path,bounds:Option<[f64;4]>,selected:Option<&str>,renderer:CaptureRenderer)->R<Value>{
 let out=dir.join(format!("native-viewport-{}.png",Uuid::new_v4()));
 let mut req=serde_json::json!({"op":"capture","path":out.to_str().ok_or("INVALID_CAD_PATH")?,"layout":"Model","renderer":renderer.name(),"aspect_fit":true,"max_dimension":1024,"view":"extents"});
 if let Some(b)=bounds{if b.iter().any(|v|!bounded(*v))||b[0]>=b[2]||b[1]>=b[3]{return Err("INVALID_CAD_VIEWPORT")}req["bounds"]=serde_json::json!(b);req["view"]=serde_json::json!("region");}
 if let Some(h)=selected{if !valid_handle(h){return Err("CAD_ENGINE_INVALID_HANDLE")}req["highlight_handles"]=serde_json::json!([h]);}
 let r=engine.mutate(doc,req)?;
 let width=r["width"].as_u64().filter(|v|(1..=1024).contains(v)).ok_or("CAD_ENGINE_CAPTURE_INVALID")?;
 let height=r["height"].as_u64().filter(|v|(1..=1024).contains(v)).ok_or("CAD_ENGINE_CAPTURE_INVALID")?;
 let actual=capture_backend(&r,renderer)?;
 if r["offscreen"]!=true||r["layout"]!="Model"||r["document_id"].as_u64()!=Some(doc){return Err("CAD_ENGINE_CAPTURE_INVALID")}
 let mut png=Vec::new();file(&out,2*1024*1024)?.take(2*1024*1024+1).read_to_end(&mut png).map_err(|_|"CAD_ENGINE_CAPTURE_INVALID")?;
 if png.len()<33||png.len()>2*1024*1024||&png[..8]!=b"\x89PNG\r\n\x1a\n"||&png[12..16]!=b"IHDR"||u32::from_be_bytes(png[16..20].try_into().unwrap())as u64!=width||u32::from_be_bytes(png[20..24].try_into().unwrap())as u64!=height{return Err("CAD_ENGINE_CAPTURE_INVALID")}
 fs::remove_file(&out).map_err(|_|"CAD_ENGINE_CAPTURE_INVALID")?;
 let affine=matrix(&r["pixel_to_world_matrix"])?;
 let visible=r["visible_entities"].as_array().filter(|a|a.len()<=512).ok_or("CAD_ENGINE_ENTITY_LIMIT")?;
 let mut entities=Vec::new();
 for v in visible.iter().filter(|v|supported(v)){
  let h=v["handle"].as_str().filter(|h|valid_handle(h)).ok_or("CAD_ENGINE_INVALID_HANDLE")?;
  let b=v["screen_bounds"].as_array().filter(|a|a.len()==4).ok_or("CAD_ENGINE_CAPTURE_INVALID")?;
  let mut bb=[0.;4];for(i,x)in b.iter().enumerate(){bb[i]=x.as_f64().filter(|v|v.is_finite()&&v.abs()<=1e7).ok_or("CAD_ENGINE_CAPTURE_INVALID")?}
  if bb[0]>bb[2]||bb[1]>bb[3]{return Err("CAD_ENGINE_CAPTURE_INVALID")}
  entities.push(serde_json::json!({"handle":h,"type":v["type"],"layer":v["layer"],"bounds":bb}));
 }
 Ok(serde_json::json!({"png":png,"width":width,"height":height,"pixel_to_world":affine,"entities":entities,"renderer":actual,"gpu_fallback":r["gpu_fallback"]==true,"gpu_software":r["gpu_software"]==true,"gpu_adapter":r["gpu_adapter"]}))
}

fn capture_cached(exe:&Path,key:ViewportKey,bounds:Option<[f64;4]>,selected:Option<&str>,renderer:CaptureRenderer,stage_file:impl FnOnce()->R<(tempfile::TempDir,PathBuf)>)->R<Value>{
 start_viewport_sweeper();
 let (mut result,reused)={
   let mut cache=VIEWPORT.try_lock().map_err(|_|"CAD_ENGINE_BUSY")?;
   let reused=cache.as_ref().is_some_and(|v|v.reusable(&key,Instant::now()));
   if !reused{
    cache.take();
    let(dir,path)=stage_file()?;
    if digest(&path,MAX)?.1!=key.sha{return Err("CAD_PARENT_DIGEST_CHANGED")}
    let mut engine=Engine::start_inner(exe,dir.path())?;let doc=engine.open(&path)?;
    *cache=Some(Viewport{key:key.clone(),engine,dir,doc,last:Instant::now(),frames:0});
   }
   let v=cache.as_mut().ok_or("CAD_ENGINE_EXITED")?;
   let start=Instant::now();
   let rendered=capture(&mut v.engine,v.doc,v.dir.path(),bounds,selected,renderer);
   match rendered{
    Ok(mut r)=>{v.frames+=1;v.last=Instant::now();r["render_ms"]=serde_json::json!(start.elapsed().as_millis().min(u64::MAX as u128)as u64);(r,reused)},
    Err(e)=>{cache.take();return Err(e)}
   }
  };
 result["sha256"]=serde_json::json!(key.sha);result["reused"]=serde_json::json!(reused);Ok(result)
}

#[tauri::command]
pub async fn native_cad_engine_entities(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,asset:Uuid,expected:String)->Reply<Value>{
 trusted(&window)?;if !cfg!(feature="native-cad"){return Err("CAD_RUNTIME_NOT_PACKAGED".into())}
 let root=window.app_handle().path().resource_dir().map_err(|_|"CAD_RUNTIME_NOT_PACKAGED")?;
 work(window,u.inner().clone(),move|s|{
  let rev=unified::number(&expected)?;let exe=executable(&root)?;
  let(dir,path,a)=s.with(handle,|store|stage(store,asset,rev))?;
  let mut engine=Engine::start(&exe,dir.path())?;engine.open(&path)?;
  let entities:Vec<_>=engine.entities("summary")?.into_values().filter(supported).map(|v|serde_json::json!({"handle":v["handle"],"type":v["type"],"layer":v["layer"]})).collect();
  s.with(handle,|store|if store.revision().map_err(|_|"STORE_QUERY_FAILED")?==rev{Ok(())}else{Err("REVISION_CONFLICT")})?;
  Ok(serde_json::json!({"sha256":a.sha256,"entities":entities}))
 }).await
}
fn publish_steps(s:&Unified,handle:Uuid,asset:Uuid,rev:u64,sha256:&str,exe:&Path,steps:&[EngineStep])->R<ovg_project_store::asset_store::AssetMeta>{
 let(dir,src,a,base,receipts)=s.with(handle,|store|{
  let(dir,src,a)=stage(store,asset,rev)?;
  if a.sha256!=sha256{return Err("CAD_PARENT_DIGEST_CHANGED")}
  let(base,receipts,mut cursor,total)=history_plan(store,asset,rev)?;
  if total+steps.len()>REPLAY_LIMIT{return Err("CAD_HISTORY_REPLAY_LIMIT")}
  for step in steps{cursor.step(step)?;}
  let path=if base==asset{src.clone()}else{
   let p=dir.path().join(format!("history-base.{}",format(&src)?));
   let old=store.materialize_asset(base,&p,&AtomicBool::new(false)).map_err(|_|"CAD_ASSET_READ_FAILED")?;
   if old.kind!=a.kind{return Err("CAD_HISTORY_INVALID")}
   drawing(&p,format(&src)?)?;p
  };
  Ok((dir,src,a,path,receipts))
 })?;
 let dst=dir.path().join(format!("edited.{}",format(&src)?));
 let hash=if receipts.is_empty(){
  let mut e=Engine::start(exe,dir.path())?;let doc=e.open(&src)?;execute_steps(&mut e,doc,steps)?;verified_save(&mut e,doc,&dst)?
 }else{continue_history(exe,dir.path(),&src,&base,&receipts,steps,&dst)?};
 let commands=serde_json::json!(steps);
 s.with(handle,|store|store.attach_cad_command_version(Uuid::new_v4(),&a.kind,&dst,rev,&hash,asset,&a.sha256,&commands,&AtomicBool::new(false)).map_err(|_|"CAD_ADOPTION_FAILED"))
}
#[tauri::command]
pub async fn native_cad_engine_navigation(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,asset:Uuid,expected:String)->Reply<Value>{
 work(window,u.inner().clone(),move|s|s.with(handle,|store|{
  let rev=unified::number(&expected)?;let (_,_,cursor,total)=history_plan(store,asset,rev)?;
  Ok(serde_json::json!({"undo":cursor.position>0,"redo":cursor.position+1<cursor.length,"position":cursor.position,"length":cursor.length,"commands":total,"limit":REPLAY_LIMIT}))
 })).await
}
#[tauri::command]
pub async fn native_cad_engine_transform(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,asset:Uuid,expected:String,sha256:String,entity:String,edit:EngineEdit)->Reply<ovg_project_store::asset_store::AssetMeta>{
 trusted(&window)?;if !cfg!(feature="native-cad"){return Err("CAD_RUNTIME_NOT_PACKAGED".into())}
 let root=window.app_handle().path().resource_dir().map_err(|_|"CAD_RUNTIME_NOT_PACKAGED")?;
 work(window,u.inner().clone(),move|s|{
  let rev=unified::number(&expected)?;let exe=executable(&root)?;
  let steps=vec![EngineStep::Transform{entity,edit}];
  publish_steps(&s,handle,asset,rev,&sha256,&exe,&steps)
 }).await
}
#[tauri::command]
pub async fn native_cad_engine_capture(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,asset:Uuid,expected:String,bounds:Option<[f64;4]>,selected:Option<String>,renderer:CaptureRenderer)->Reply<Value>{
 trusted(&window)?;if !cfg!(feature="native-cad"){return Err("CAD_RUNTIME_NOT_PACKAGED".into())}
 let root=window.app_handle().path().resource_dir().map_err(|_|"CAD_RUNTIME_NOT_PACKAGED")?;
 work(window,u.inner().clone(),move|s|{
  let rev=unified::number(&expected)?;let exe=executable(&root)?;
  let meta=s.with(handle,|store|{
   if store.revision().map_err(|_|"STORE_QUERY_FAILED")?!=rev{return Err("REVISION_CONFLICT")}
   store.assets().map_err(|_|"STORE_QUERY_FAILED")?.into_iter().find(|a|a.id==asset).ok_or("STALE_ASSET")
  })?;
  let key=ViewportKey{owner:handle,asset,revision:rev,sha:meta.sha256.clone()};
  let start=Instant::now();
  let mut result=capture_cached(&exe,key,bounds,selected.as_deref(),renderer,||{
   let(dir,path,a)=s.with(handle,|store|stage(store,asset,rev))?;
   if a.sha256!=meta.sha256{return Err("CAD_PARENT_DIGEST_CHANGED")}Ok((dir,path))
  })?;
  // No stale frame returned if another action changed or closed the project.
  let checked=s.with(handle,|store|if store.revision().map_err(|_|"STORE_QUERY_FAILED")?==rev{Ok(())}else{Err("REVISION_CONFLICT")});
  if let Err(e)=checked{close_viewport(Some(handle));return Err(e)}
  result["request_ms"]=serde_json::json!(start.elapsed().as_millis().min(u64::MAX as u128)as u64);Ok(result)
 }).await
}
#[tauri::command]
pub async fn native_cad_engine_close_viewport(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid)->Reply<()>{
 work(window,u.inner().clone(),move|s|{s.with(handle,|_|Ok(()))?;close_viewport(Some(handle));Ok(())}).await
}
#[tauri::command]
pub async fn native_cad_engine_batch(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,asset:Uuid,expected:String,sha256:String,steps:Vec<EngineStep>)->Reply<ovg_project_store::asset_store::AssetMeta>{
 trusted(&window)?;if !cfg!(feature="native-cad"){return Err("CAD_RUNTIME_NOT_PACKAGED".into())}
 if steps.is_empty()||steps.len()>16{return Err("CAD_ENGINE_BATCH_LIMIT".into())}
 let root=window.app_handle().path().resource_dir().map_err(|_|"CAD_RUNTIME_NOT_PACKAGED")?;
 work(window,u.inner().clone(),move|s|{
  let rev=unified::number(&expected)?;let exe=executable(&root)?;
  publish_steps(&s,handle,asset,rev,&sha256,&exe,&steps)
 }).await
}
#[tauri::command]
pub async fn native_cad_engine_create_from_gis(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,asset:Uuid,expected:String,layer:Uuid,feature:Uuid,source_epsg:u32,kind:GisCreate)->Reply<Value>{
 trusted(&window)?;if !cfg!(feature="native-cad"){return Err("CAD_RUNTIME_NOT_PACKAGED".into())}
 let root=window.app_handle().path().resource_dir().map_err(|_|"CAD_RUNTIME_NOT_PACKAGED")?;
 work(window,u.inner().clone(),move|s|{
  let rev=unified::number(&expected)?;let exe=executable(&root)?;
  let(dir,src,a,definition,linked)=s.with(handle,|store|{
   let(dir,src,a)=stage(store,asset,rev)?;
   let catalog=store.catalog().map_err(|_|"STORE_QUERY_FAILED")?;
   let root=cad_root(store,asset)?;let mut linked=false;
   for l in catalog.layers{
    if let Some(link)=store.cad_link(l.id,rev).map_err(|_|"STORE_QUERY_FAILED")?.filter(|v|v.root==root){
     if l.id!=layer||link.asset!=asset||link.source_epsg!=source_epsg{return Err("CAD_LINK_SOURCE_CHANGED")}
     if !matches!(&kind,GisCreate::Point|GisCreate::Line|GisCreate::Polyline|GisCreate::Hatch){return Err("CAD_LINK_GEOMETRY_PROMOTION_NOT_SUPPORTED")}
     linked=true;
    }
   }
   let img=if linked{super::link_logic::native_create_preflight(store,layer,asset,feature,rev,source_epsg)?}else{store.feature(layer,feature,rev).map_err(|_|"STALE_FEATURE")?.1};
   let g=ovg_spatial::parse_xy_wkb(&img.wkb,&ovg_spatial::ValidationLimits::default()).map_err(|_|"INVALID_GEOMETRY")?;
   let g=crate::resource_files::map_crs(&ovg_spatial::to_geojson(&g.geometry),4326,source_epsg)?;
   let definition=gis_definition(&g,&kind)?;Ok((dir,src,a,definition,linked))
  })?;
  let dst=dir.path().join(format!("edited.{}",format(&src)?));let mut e=Engine::start(&exe,dir.path())?;let doc=e.open(&src)?;
  let entity_type=match &kind{GisCreate::Point=>"POINT",GisCreate::Line=>"LINE",GisCreate::Polyline=>"LWPOLYLINE",GisCreate::Hatch=>"HATCH",GisCreate::Circle{..}=>"CIRCLE",GisCreate::Arc{..}=>"ARC",GisCreate::Block{..}=>"INSERT"};
  let entity=create_entity(&mut e,doc,definition)?;let hash=verified_save(&mut e,doc,&dst)?;
  if linked{return s.with(handle,|store|super::link_logic::publish_native_creation(store,layer,asset,feature,rev,source_epsg,&dst,&hash,&entity,entity_type))}
  let result=s.with(handle,|store|store.attach_cad_version(Uuid::new_v4(),&a.kind,&dst,rev,&hash,Some((asset,&a.sha256)),&AtomicBool::new(false)).map_err(|_|"CAD_ADOPTION_FAILED"))?;
  Ok(serde_json::json!({"asset":result.id,"entity":entity,"sha256":hash}))
 }).await
}
#[tauri::command]
pub async fn native_cad_engine_commands(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,asset:Uuid,expected:String)->Reply<Option<Value>>{
 work(window,u.inner().clone(),move|s|s.with(handle,|store|store.cad_commands(asset,unified::number(&expected)?).map_err(|_|"CAD_HISTORY_UNAVAILABLE"))).await
}
#[tauri::command]
pub async fn native_cad_history_usage(window:WebviewWindow,u:State<'_,Unified>,handle:Uuid,expected:String)->Reply<Value>{
 work(window,u.inner().clone(),move|s|s.with(handle,|store|store.cad_history_usage(unified::number(&expected)?).map_err(|_|"CAD_HISTORY_UNAVAILABLE"))).await
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn native_protocol_rejects_wrong_session_document_and_rewind(){
  let state=serde_json::json!({"ok":true,"protocol":1,"mode":"headless","session_id":"s","document_id":7,"revision":10});
  assert_eq!(state_identity(&state,"s",Some(7)),Ok((7,10)));
  assert!(state_identity(&state,"other",Some(7)).is_err());assert!(state_identity(&state,"s",Some(8)).is_err());
  let mut r=serde_json::json!({"ok":true,"status":"completed","request_id":"r","state":state});
  assert!(completed_mutation(&r,"s",7,10,"r").is_ok());assert!(completed_mutation(&r,"s",7,11,"r").is_err());
  r["request_id"]=serde_json::json!("wrong");assert!(completed_mutation(&r,"s",7,10,"r").is_err());
  assert!(read_identity(&serde_json::json!({"ok":true,"document_id":8}),7).is_err());
 }
 #[test]fn renderer_metadata_rejects_unreported_fallback(){
  let mut r=serde_json::json!({"renderer":"cpu","gpu_fallback":true});
  assert!(capture_backend(&r,CaptureRenderer::Auto).is_ok());assert!(capture_backend(&r,CaptureRenderer::Gpu).is_err());assert!(capture_backend(&r,CaptureRenderer::Cpu).is_err());
  r["gpu_fallback"]=serde_json::json!(false);assert!(capture_backend(&r,CaptureRenderer::Auto).is_err());assert!(capture_backend(&r,CaptureRenderer::Cpu).is_ok());
  let mut gpu=serde_json::json!({"renderer":"gpu","gpu_fallback":false,"gpu_software":false,"gpu_adapter":"Test adapter"});
  assert!(capture_backend(&gpu,CaptureRenderer::Gpu).is_ok());gpu["gpu_software"]=Value::Null;assert!(capture_backend(&gpu,CaptureRenderer::Gpu).is_err());
 }
 #[test]fn viewport_expiry_and_key_isolation(){
  let now=Instant::now();assert!(viewport_fresh(now,now+Duration::from_secs(90),now));
  assert!(!viewport_fresh(now-VIEWPORT_IDLE,now+Duration::from_secs(90),now));
  assert!(!viewport_fresh(now,now+Duration::from_secs(1),now));
  let key=ViewportKey{owner:Uuid::new_v4(),asset:Uuid::new_v4(),revision:1,sha:"a".into()};
  let mut other=key.clone();other.revision+=1;assert_ne!(key,other);
  other=key.clone();other.owner=Uuid::new_v4();assert_ne!(key,other);
  other=key.clone();other.sha="b".into();assert_ne!(key,other);
 }
 #[test]fn native_engine_process_bound(){
  let first=EngineLease::acquire().unwrap();assert!(EngineLease::acquire().is_err());drop(first);assert!(EngineLease::acquire().is_ok());
 }
 #[test]fn durable_history_cursor_branching(){
  let mut cursor=HistoryCursor::new();let step=EngineStep::Transform{entity:"AB".into(),edit:EngineEdit::Move{dx:1.,dy:0.}};
  assert!(cursor.step(&EngineStep::Undo).is_err());cursor.step(&step).unwrap();cursor.step(&step).unwrap();
  cursor.step(&EngineStep::Undo).unwrap();assert_eq!((cursor.position,cursor.length),(1,3));
  cursor.step(&EngineStep::Redo).unwrap();cursor.step(&EngineStep::Undo).unwrap();cursor.step(&step).unwrap();
  assert!(cursor.step(&EngineStep::Redo).is_err());assert_eq!((cursor.position,cursor.length),(2,3));
 }
 #[test]fn persisted_history_plan_reopens_and_stops_at_noncommand_base(){
  let d=tempfile::tempdir().unwrap();let p=d.path().join("p.sqlite");let src=d.path().join("a.dxf");
  let a=Uuid::new_v4();let b=Uuid::new_v4();let c=Uuid::new_v4();let cancel=AtomicBool::new(false);
  fs::write(&src,b"base").unwrap();let ah=digest(&src,MAX).unwrap().1;let s=ovg_project_store::Store::create(&p).unwrap();
  s.attach_cad_version(a,"cad-native-dxf",&src,0,&ah,None,&cancel).unwrap();
  fs::write(&src,b"edited").unwrap();let bh=digest(&src,MAX).unwrap().1;
  let step=EngineStep::Transform{entity:"AB".into(),edit:EngineEdit::Move{dx:1.,dy:0.}};
  s.attach_cad_command_version(b,"cad-native-dxf",&src,1,&bh,a,&ah,&serde_json::json!([step]),&cancel).unwrap();
  fs::write(&src,b"undo").unwrap();let ch=digest(&src,MAX).unwrap().1;
  s.attach_cad_command_version(c,"cad-native-dxf",&src,2,&ch,b,&bh,&serde_json::json!([EngineStep::Undo]),&cancel).unwrap();s.checkpoint().unwrap();drop(s);
  let s=ovg_project_store::Store::reopen(&p).unwrap();
  let (base,receipts,cursor,total)=history_plan(&s,c,3).unwrap();assert_eq!(base,a);assert_eq!(receipts.len(),2);assert_eq!(total,2);assert_eq!((cursor.position,cursor.length),(0,2));
  assert!(history_plan(&s,c,2).is_err());assert!(history_plan(&s,Uuid::new_v4(),3).is_err());
 }
 #[test]fn typed_transform_limits(){
  assert!(parameters(EngineEdit::Move{dx:2.,dy:3.}).is_ok());assert!(parameters(EngineEdit::Move{dx:f64::NAN,dy:0.}).is_err());
  assert!(parameters(EngineEdit::Scale{x:0.,y:0.,factor:0.}).is_err());assert!(parameters(EngineEdit::Rotate{x:0.,y:0.,angle:360.}).is_err());
  assert!(valid_handle("AB12"));assert!(!valid_handle("../file"));assert!(!valid_handle("ab"));
 }
 #[test]fn typed_gis_creation_and_capture_limits(){
  let point=serde_json::json!({"type":"Point","coordinates":[106.7,11.0]});
  assert_eq!(gis_definition(&point,&GisCreate::Circle{radius:2.}).unwrap()["type"],"Circle");
  assert!(gis_definition(&point,&GisCreate::Circle{radius:f64::NAN}).is_err());
  assert!(gis_definition(&point,&GisCreate::Arc{radius:1.,start:0.,end:360.}).is_err());
  assert!(gis_definition(&point,&GisCreate::Block{name:"*Model_Space".into(),scale:1.,rotation:0.}).is_err());
  assert!(gis_definition(&point,&GisCreate::Block{name:"Tree".into(),scale:1.,rotation:45.}).is_ok());
  let poly=serde_json::json!({"type":"Polygon","coordinates":[[[0.,0.],[1.,0.],[0.,1.],[0.,0.]]]});
  assert_eq!(gis_definition(&poly,&GisCreate::Hatch).unwrap()["solid"],true);
  let mut holes=poly.clone();holes["coordinates"].as_array_mut().unwrap().push(serde_json::json!([[0.1,0.1],[0.2,0.1],[0.1,0.2],[0.1,0.1]]));
  assert!(gis_definition(&holes,&GisCreate::Hatch).is_err());
  assert!(gis_definition(&poly,&GisCreate::Line).is_err());
  assert!(matrix(&serde_json::json!([1.,0.,0.,-1.,0.,0.])).is_ok());
  assert!(matrix(&serde_json::json!([1.,1.,1.,1.,0.,0.])).is_err());
 }
 #[test]
 #[ignore = "requires exact packaged OpenVietCAD executable"]
 fn packaged_engine_render_create_and_history(){
  let exe=PathBuf::from(std::env::var_os("OVG_CAD_ENGINE_BINARY").expect("packaged engine path")).canonicalize().unwrap();
  let dir=tempfile::tempdir().unwrap();let dst=dir.path().join("native.dxf");
  let mut e=Engine::start(&exe,dir.path()).unwrap();e.call(serde_json::json!({"op":"new"})).unwrap();
  let doc=e.call(serde_json::json!({"protocol":1,"op":"state"})).unwrap()["document_id"].as_u64().unwrap();
  let h=create_entity(&mut e,doc,serde_json::json!({"type":"Line","start":[0,0],"end":[10,0]})).unwrap();
  let point=serde_json::json!({"type":"Point","coordinates":[30,30]});
  create_entity(&mut e,doc,gis_definition(&point,&GisCreate::Circle{radius:3.}).unwrap()).unwrap();
  let frame=capture(&mut e,doc,dir.path(),Some([-5.,-5.,45.,45.]),Some(&h),CaptureRenderer::Cpu).unwrap();
  assert!(frame["png"].as_array().unwrap().len()>33);
  assert!(frame["entities"].as_array().unwrap().iter().any(|v|v["handle"]==h));
  let second=capture(&mut e,doc,dir.path(),Some([0.,-2.,20.,15.]),Some(&h),CaptureRenderer::Cpu).unwrap();
  assert_ne!(frame["pixel_to_world"],second["pixel_to_world"]);
  assert_eq!(e.entities("full").unwrap().len(),2);
  let steps=[EngineStep::Transform{entity:h.clone(),edit:EngineEdit::Move{dx:5.,dy:2.}},EngineStep::Undo,EngineStep::Redo];
  execute_steps(&mut e,doc,&steps).unwrap();
  let hash=verified_save(&mut e,doc,&dst).unwrap();assert_eq!(digest(&dst,MAX).unwrap().1,hash);drop(e);
  let mut e=Engine::start(&exe,dir.path()).unwrap();e.open(&dst).unwrap();let entities=e.entities("full").unwrap();
  assert_eq!(entities[&h]["start"],serde_json::json!([5.,2.,0.]));assert_eq!(entities.len(),2);
 }
 #[test]
 #[ignore = "requires exact packaged OpenVietCAD and physical GPU"]
 fn gpu_hardware_qualification(){
  let exe=PathBuf::from(std::env::var_os("OVG_CAD_ENGINE_BINARY").expect("packaged engine path")).canonicalize().unwrap();
  let dir=tempfile::tempdir().unwrap();let mut e=Engine::start(&exe,dir.path()).unwrap();e.call(serde_json::json!({"op":"new"})).unwrap();
  let doc=e.call(serde_json::json!({"protocol":1,"op":"state"})).unwrap()["document_id"].as_u64().unwrap();
  let h=create_entity(&mut e,doc,serde_json::json!({"type":"Line","start":[0,0],"end":[10,10]})).unwrap();
  for bounds in [[-5.,-5.,15.,15.],[0.,0.,5.,5.]]{
   let frame=capture(&mut e,doc,dir.path(),Some(bounds),Some(&h),CaptureRenderer::Gpu).unwrap();
   assert_eq!(frame["renderer"],"gpu");assert_eq!(frame["gpu_fallback"],false);assert_eq!(frame["gpu_software"],false);
   assert!(frame["gpu_adapter"].as_str().is_some_and(|v|!v.is_empty()));assert!(frame["png"].as_array().unwrap().len()>33);
  }
 }
 #[test]
 #[ignore = "requires exact packaged OpenVietCAD executable"]
 fn packaged_engine_warm_viewport_cache(){
  let exe=PathBuf::from(std::env::var_os("OVG_CAD_ENGINE_BINARY").expect("packaged engine path")).canonicalize().unwrap();
  let d=tempfile::tempdir().unwrap();let base=d.path().join("source.dxf");
  let mut e=Engine::start(&exe,d.path()).unwrap();e.call(serde_json::json!({"op":"new"})).unwrap();
  let doc=e.call(serde_json::json!({"protocol":1,"op":"state"})).unwrap()["document_id"].as_u64().unwrap();
  create_entity(&mut e,doc,serde_json::json!({"type":"Line","start":[0,0],"end":[10,10]})).unwrap();let hash=verified_save(&mut e,doc,&base).unwrap();drop(e);
  let key=ViewportKey{owner:Uuid::new_v4(),asset:Uuid::new_v4(),revision:1,sha:hash};
  let first=capture_cached(&exe,key.clone(),None,None,CaptureRenderer::Cpu,||{
   let dir=tempfile::tempdir().map_err(|_|"STORAGE_UNAVAILABLE")?;let path=dir.path().join("input.dxf");
   fs::copy(&base,&path).map_err(|_|"STORAGE_UNAVAILABLE")?;Ok((dir,path))
  }).unwrap();
  let second=capture_cached(&exe,key.clone(),Some([0.,0.,5.,5.]),None,CaptureRenderer::Cpu,||Err("UNEXPECTED_RESTAGE")).unwrap();
  assert_eq!(first["reused"],false);assert_eq!(second["reused"],true);assert_ne!(first["pixel_to_world"],second["pixel_to_world"]);
  close_viewport(Some(key.owner));assert!(!ENGINE_BUSY.load(Ordering::Acquire));
 }
 #[test]
 #[ignore = "requires exact packaged OpenVietCAD executable"]
 fn packaged_engine_history_across_restart(){
  let exe=PathBuf::from(std::env::var_os("OVG_CAD_ENGINE_BINARY").expect("packaged engine path")).canonicalize().unwrap();
  let dir=tempfile::tempdir().unwrap();let base=dir.path().join("base.dxf");let one=dir.path().join("one.dxf");let two=dir.path().join("two.dxf");let three=dir.path().join("three.dxf");
  let mut e=Engine::start(&exe,dir.path()).unwrap();e.call(serde_json::json!({"op":"new"})).unwrap();
  let doc=e.call(serde_json::json!({"protocol":1,"op":"state"})).unwrap()["document_id"].as_u64().unwrap();
  let h=create_entity(&mut e,doc,serde_json::json!({"type":"Line","start":[0,0],"end":[10,0]})).unwrap();
  verified_save(&mut e,doc,&base).unwrap();drop(e);
  let step=EngineStep::Transform{entity:h.clone(),edit:EngineEdit::Move{dx:5.,dy:2.}};
  let mut e=Engine::start(&exe,dir.path()).unwrap();let doc=e.open(&base).unwrap();
  execute_steps(&mut e,doc,&[step.clone()]).unwrap();verified_save(&mut e,doc,&one).unwrap();drop(e);
  let receipts=vec![vec![step.clone()]];
  continue_history(&exe,dir.path(),&one,&base,&receipts,&[EngineStep::Undo],&two).unwrap();
  let mut e=Engine::start(&exe,dir.path()).unwrap();e.open(&two).unwrap();assert_eq!(e.entities("full").unwrap()[&h]["start"],serde_json::json!([0.,0.,0.]));drop(e);
  let rejected=dir.path().join("rejected.dxf");
  let wrong_step=EngineStep::Transform{entity:h.clone(),edit:EngineEdit::Move{dx:6.,dy:2.}};
  assert_eq!(
   continue_history(&exe,dir.path(),&one,&base,&[vec![wrong_step]],&[EngineStep::Undo],&rejected),
   Err("CAD_HISTORY_REPLAY_MISMATCH"),
  );
  assert!(!rejected.exists());
  let receipts=vec![vec![step],vec![EngineStep::Undo]];
  continue_history(&exe,dir.path(),&two,&base,&receipts,&[EngineStep::Redo],&three).unwrap();
  let mut e=Engine::start(&exe,dir.path()).unwrap();e.open(&three).unwrap();assert_eq!(e.entities("full").unwrap()[&h]["start"],serde_json::json!([5.,2.,0.]));
 }
 #[test]
 #[ignore = "requires exact packaged OpenVietCAD executable"]
 fn packaged_engine_roundtrip(){
  let exe=PathBuf::from(std::env::var_os("OVG_CAD_ENGINE_BINARY").expect("packaged engine path")).canonicalize().unwrap();
  let dir=tempfile::tempdir().unwrap();let input=dir.path().join("fixture.dxf");let output=dir.path().join("edited.dxf");
  let mut e=Engine::start(&exe,dir.path()).unwrap();
  e.call(serde_json::json!({"op":"new"})).unwrap();
  let doc=e.call(serde_json::json!({"protocol":1,"op":"state"})).unwrap()["document_id"].as_u64().unwrap();
  let created=e.mutate(doc,serde_json::json!({"op":"entities_create","entities":[{"type":"Line","start":[0,0],"end":[10,0]},{"type":"Circle","center":[30,30],"radius":3}]})).unwrap();
  let h=created["handles"][0].as_str().unwrap().to_owned();
  let r=e.mutate(doc,serde_json::json!({"op":"save_verified","path":input.to_str().unwrap(),"target_version":"2013","overwrite":false,"allow_lossy":false})).unwrap();
  assert_eq!(r["verified"],true);drop(e);
  let sha=transform(&exe,dir.path(),&input,&output,&h,EngineEdit::Move{dx:5.,dy:2.}).unwrap();assert_eq!(digest(&output,MAX).unwrap().1,sha);
  let mut e=Engine::start(&exe,dir.path()).unwrap();e.open(&output).unwrap();let entities=e.entities("full").unwrap();
  assert_eq!(entities[&h]["start"],serde_json::json!([5.,2.,0.]));assert_eq!(entities.len(),2);
 }

}
