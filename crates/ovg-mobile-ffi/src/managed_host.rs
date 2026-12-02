//! Native-only managed cache host. No exported constructor, key, trust root,
//! arbitrary clock, or unsigned snapshot is accepted from Dart or plugins.
//! The platform enrollment/lease issuer must be qualified before activation.
use std::{path::{Path,PathBuf},sync::Mutex,time::{Instant,SystemTime,UNIX_EPOCH}};
use ovg_managed_mobile::{Scope,Error,connection::{ConnectionController,ConnectionStatus,LinkState,SyncMode,TickResult},lease::{Clock,Lease},store::Store,sync::{Commit,Receipt,SyncPlan,SyncWork}};
use zeroize::Zeroizing;
use sha2::{Digest,Sha256};
use ed25519_dalek::{Signature,VerifyingKey};
use ovg_project_store::media::MediaKeys;
use uuid::Uuid;

const MAX_BYTES:usize=16*1024*1024;

/// Process-scoped monotonic clock. A restart requires a freshly verified
/// lease; persisted wall time cannot recreate an anchor.
pub(crate) struct HostClock { boot_id:String, start:Instant }
impl HostClock {
 pub(crate) fn new()->Self {Self{boot_id:Uuid::new_v4().to_string(),start:Instant::now()}}
 pub(crate) fn now(&self)->Result<Clock,Error>{
  let wall=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_|Error::Locked)?;
  Ok(Clock{boot_id:self.boot_id.clone(),monotonic_ms:u64::try_from(self.start.elapsed().as_millis()).map_err(|_|Error::Locked)?,wall_ms:i64::try_from(wall.as_millis()).map_err(|_|Error::Locked)?})
 }
}

/// Private native entry point: the caller is a reviewed platform host which
/// has already verified the signed lease and obtained an OS-unwrapped key.
/// Neither the lease verifier nor the key source is a Flutter API.
pub(crate) struct ManagedHost {
 store:Mutex<Option<Store>>,
 scope:Scope,
 clock:HostClock,
 link:Mutex<Link>,
}
/// Session-local scheduling state shared with Desktop. It grants no authority, resets no lease and does no I/O.
/// shortcut: a tick left open by a crashed caller stays open until set_offline/configure_sync, when to add a deadline.
struct Link{controller:ConnectionController,tick_open:bool}
/// One scheduling decision. Rust performs no network I/O on mobile: the caller runs the existing authority/send path
/// for `plan.next`, then reports the result through `tick_finish`.
pub(crate) struct Tick{pub status:ConnectionStatus,pub plan:Option<SyncPlan>,pub allow_upload:bool}
pub(crate) fn plan_json(plan:&SyncPlan)->serde_json::Value{
 serde_json::json!({"progress":plan.progress,"next":plan.next.as_ref().map(|w|match w{
  SyncWork::Reconcile(id)=>serde_json::json!({"kind":"reconcile","operation_id":id}),
  SyncWork::Send(id)=>serde_json::json!({"kind":"send","operation_id":id}),
 })})
}
pub(crate) fn parse_tick_result(s:&str)->Result<TickResult,Error>{
 Ok(match s{"progress"=>TickResult::Progress,"idle"=>TickResult::Idle,"retry"=>TickResult::Retry,"review"=>TickResult::Review,"local_error"=>TickResult::LocalError,_=>return Err(Error::Invalid)})
}
fn path_for(root:&Path,scope:&Scope)->Result<PathBuf,Error>{
 if !root.is_absolute()||!std::fs::symlink_metadata(root)?.is_dir(){return Err(Error::Invalid);}
 let hash=scope.digest()?.iter().map(|b|format!("{b:02x}")).collect::<String>();
 let dir=root.canonicalize()?.join("managed-v1");
 match std::fs::create_dir(&dir){Ok(())=>{},Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>{},Err(e)=>return Err(e.into())}
 if !std::fs::symlink_metadata(&dir)?.is_dir(){return Err(Error::Invalid);}
 let file=dir.join(format!("{hash}.db"));
 // Reject symlinks/non-files in SQLite's database and sidecar paths.
 for suffix in ["","-wal","-shm","-journal"]{
  let p=dir.join(format!("{hash}.db{suffix}"));
  match std::fs::symlink_metadata(p){Ok(m) if !m.file_type().is_file()=>return Err(Error::Invalid),Ok(_)=>{},Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},Err(e)=>return Err(e.into())}
 }
 Ok(file)
}
impl ManagedHost {
 pub(crate) fn open(root:&Path,scope:Scope,lease:Lease,key:Zeroizing<[u8;32]>,clock:HostClock)->Result<Self,Error>{
  let path=path_for(root,&scope)?;
  let store=Store::open(&path,key,scope.clone(),lease,&clock.now()?)?;
  let seed=(scope.session.as_u128() as u64)^((scope.session.as_u128()>>64) as u64);
  Ok(Self{store:Mutex::new(Some(store)),scope,clock,link:Mutex::new(Link{controller:ConnectionController::new(seed),tick_open:false})})
 }
 pub(crate) fn matches_scope(&self,scope:&Scope)->bool{&self.scope==scope}
 fn access<T>(&self,action:impl FnOnce(&mut Store,&Clock)->Result<T,Error>)->Result<T,Error>{
  let mut guard=self.store.lock().map_err(|_|Error::Locked)?;
  let clock=match self.clock.now(){Ok(c)=>c,Err(e)=>{guard.take();return Err(e)}};
  let store=guard.as_mut().ok_or(Error::Locked)?;
  let result=action(store,&clock);
  if matches!(&result,Err(Error::Locked|Error::Scope|Error::Reset)){guard.take();}
  result
 }
 pub(crate) fn install(&self,bytes:&[u8])->Result<(),Error>{self.access(|s,c|s.install_snapshot(c,bytes))}
 pub(crate) fn cursor(&self)->Result<i64,Error>{self.access(|s,c|s.cursor(c))}
 pub(crate) fn feature(&self,layer:Uuid,id:&str)->Result<Option<ovg_managed_mobile::sync::Feature>,Error>{self.access(|s,c|s.feature(c,layer,id))}
 pub(crate) fn pinned_feature_page(&self,layer:Uuid,after:Option<&str>,limit:usize)->Result<serde_json::Value,Error>{
  self.access(|s,c|{
   let pins=s.layer_pins(c,layer)?;
   let rows=s.feature_page(c,layer,after,limit)?;
   let cursor=s.cursor(c)?;
   Ok(serde_json::json!({"layer_id":layer,"items":rows,"pins":pins,"cursor":cursor.to_string(),"crs":4326}))
  })
 }
 pub(crate) fn feature_page(&self,layer:Uuid,after:Option<&str>,limit:usize)->Result<Vec<ovg_managed_mobile::sync::Feature>,Error>{self.access(|s,c|s.feature_page(c,layer,after,limit))}
 pub(crate) fn delta(&self,start:i64,bytes:&[u8])->Result<(),Error>{self.access(|s,c|s.apply_delta(c,start,bytes))}
 pub(crate) fn enqueue(&self,bytes:&[u8])->Result<(),Error>{
  if bytes.len()>MAX_BYTES{return Err(Error::Limit);}
  let intent:Commit=serde_json::from_slice(bytes).map_err(|_|Error::Invalid)?;
  self.access(|s,c|s.enqueue(c,&intent))
 }
 pub(crate) fn edit_allowed(&self)->Result<bool,Error>{self.access(|s,c|s.edit_allowed(c))}
 /// Authority-validated evidence only (a freshly verified enrollment). Never call this from a Dart-driven path.
 pub(crate) fn mark_verified(&self)->Result<(),Error>{
  self.access(|_,c|{self.link()?.controller.verified(c.monotonic_ms);Ok(())})
 }
 /// Bounded failure report from the transport owner: only Offline, ServerUnavailable or ProtocolError. It does not
 /// need or touch an open tick, grants no authority and cannot mark the link Online.
 pub(crate) fn report_link(&self,state:LinkState)->Result<ConnectionStatus,Error>{
  if !matches!(state,LinkState::Offline|LinkState::ServerUnavailable|LinkState::ProtocolError){return Err(Error::Invalid);}
  self.access(|s,c|{
   let left=s.lease_remaining_ms(c)?;let mut l=self.link()?;
   l.controller.observe_failure(state);
   Ok(l.controller.status(c.monotonic_ms,left))
  })
 }
 fn link(&self)->Result<std::sync::MutexGuard<'_,Link>,Error>{self.link.lock().map_err(|_|Error::Locked)}
 /// Local-only inspection over the installed snapshot's own sources, never a renderer-supplied selection.
 pub(crate) fn sync_plan(&self,allow_upload:bool)->Result<SyncPlan,Error>{
  self.access(|s,c|{let sources=s.cached_sources(c)?;s.sync_plan(c,&sources,allow_upload)})
 }
 pub(crate) fn connection_status(&self)->Result<ConnectionStatus,Error>{
  self.access(|s,c|{let left=s.lease_remaining_ms(c)?;Ok(self.link()?.controller.status(c.monotonic_ms,left))})
 }
 pub(crate) fn set_offline(&self,offline:bool)->Result<ConnectionStatus,Error>{
  self.access(|s,c|{
   let left=s.lease_remaining_ms(c)?;let mut l=self.link()?;
   l.controller.set_offline(offline,c.monotonic_ms);l.tick_open=false;
   Ok(l.controller.status(c.monotonic_ms,left))
  })
 }
 pub(crate) fn configure_sync(&self,enabled:bool,allow_upload:bool)->Result<ConnectionStatus,Error>{
  if !enabled&&allow_upload{return Err(Error::Invalid);}
  self.access(|s,c|{
   let left=s.lease_remaining_ms(c)?;let mut l=self.link()?;
   // Manual offline is reported as Conflict: Locked/Scope/Reset would detach the authority.
   if enabled&&l.controller.manual_offline(){return Err(Error::Conflict);}
   if allow_upload&&!s.edit_allowed(c)?{return Err(Error::Invalid);}
   let mode=match(enabled,allow_upload){(false,_)=>SyncMode::Manual,(true,false)=>SyncMode::ReadOnly,(true,true)=>SyncMode::Upload};
   l.controller.configure(mode,c.monotonic_ms);l.tick_open=false;
   Ok(l.controller.status(c.monotonic_ms,left))
  })
 }
 /// Opens at most one tick. Only a due, plan-able tick is opened; `plan.next` is the single bounded step to run.
 pub(crate) fn tick_begin(&self)->Result<Tick,Error>{
  self.access(|s,c|{
   let left=s.lease_remaining_ms(c)?;let mut l=self.link()?;
   let due=if l.tick_open{None}else{l.controller.due(c.monotonic_ms)};
   let Some(allow_upload)=due else{return Ok(Tick{status:l.controller.status(c.monotonic_ms,left),plan:None,allow_upload:false})};
   let sources=s.cached_sources(c)?;
   let plan=s.sync_plan(c,&sources,allow_upload)?;
   l.tick_open=true;
   Ok(Tick{status:l.controller.status(c.monotonic_ms,left),plan:Some(plan),allow_upload})
  })
 }
 /// Closes the open tick with the caller's observed result. Without an open tick this is refused, so a caller
 /// cannot rewrite the retry schedule on its own.
 pub(crate) fn tick_finish(&self,result:TickResult)->Result<ConnectionStatus,Error>{
  self.access(|s,c|{
   let left=s.lease_remaining_ms(c)?;let mut l=self.link()?;
   if !l.tick_open{return Err(Error::Conflict);}
   l.tick_open=false;l.controller.finish_tick(c.monotonic_ms,result);
   Ok(l.controller.status(c.monotonic_ms,left))
  })
 }
 pub(crate) fn inspect_intent(&self,id:&str)->Result<serde_json::Value,Error>{self.access(|s,c|s.inspect_intent(c,id))}
 pub(crate) fn signed_receipt(&self,payload:&[u8],signature:&[u8])->Result<(),Error>{
  if payload.len()>65536{return Err(Error::Limit);}
  let(key,key_id)=trust(&self.scope)?;
  let sig:[u8;64]=signature.try_into().map_err(|_|Error::Invalid)?;
  key.verify_strict(payload,&Signature::from_bytes(&sig)).map_err(|_|Error::Locked)?;
  let value:serde_json::Value=serde_json::from_slice(payload).map_err(|_|Error::Invalid)?;
  if value["profile"]!="ovg-mobile-receipt-v1"||value["key_id"]!=key_id||value["scope"]!=serde_json::to_value(&self.scope).map_err(|_|Error::Invalid)?{return Err(Error::Scope);}
  let receipt:Receipt=serde_json::from_value(value["receipt"].clone()).map_err(|_|Error::Invalid)?;
  // The pinned key, profile, scope and a stored receipt all passed: the only network-derived evidence that
  // may mark the link Online. It decays back to Unverified after 30 s inside the controller.
  self.access(|s,c|{s.receipt(c,&receipt)?;self.link()?.controller.verified(c.monotonic_ms);Ok(())})
 }
 pub(crate) fn status(&self,after:Option<&str>,limit:usize)->Result<Vec<serde_json::Value>,Error>{self.access(|s,c|s.outbox_status(c,after,limit))}
 pub(crate) fn begin_send(&self,id:&str)->Result<Vec<u8>,Error>{self.access(|s,c|s.begin_send(c,id))}
 pub(crate) fn unknown(&self,id:&str)->Result<(),Error>{self.access(|s,c|s.unknown(c,id))}
 pub(crate) fn conflict(&self,id:&str)->Result<(),Error>{self.access(|s,c|s.conflict(c,id))}
 pub(crate) fn discard(&self,id:&str)->Result<(),Error>{self.access(|s,c|s.discard(c,id))}
 pub(crate) fn replace_conflict(&self,id:&str,bytes:&[u8])->Result<(),Error>{
  if bytes.len()>MAX_BYTES{return Err(Error::Limit);}
  let intent:Commit=serde_json::from_slice(bytes).map_err(|_|Error::Invalid)?;
  self.access(|s,c|s.replace_conflict(c,id,&intent))
 }
 pub(crate) fn receipt(&self,bytes:&[u8])->Result<(),Error>{
  if bytes.len()>65536{return Err(Error::Limit);}
  let receipt:Receipt=serde_json::from_slice(bytes).map_err(|_|Error::Invalid)?;
  self.access(|s,c|s.receipt(c,&receipt))
 }
 /// True while queued, uncertain, conflict, awaiting-delta, historical or draft work remains.
 pub(crate) fn unlink_blocked(&self)->Result<bool,Error>{
  self.access(|s,c|{let sources=s.cached_sources(c)?;Ok(s.sync_plan(c,&sources,false)?.progress.unlink_blocked())})
 }
 pub(crate) fn lock(&self)->Result<(),Error>{
  if let Some(store)=self.store.lock().map_err(|_|Error::Locked)?.take(){store.lock()?;}
  Ok(())
 }
}

/// Single active native authority. A reviewed host may publish an already
/// opened store; Dart cannot construct one or switch its scope.
static ACTIVE:Mutex<Option<ManagedHost>>=Mutex::new(None);
pub(crate) fn attach(host:ManagedHost)->Result<(),Error>{
 let mut active=ACTIVE.lock().map_err(|_|Error::Locked)?;
 if active.is_some(){return Err(Error::Conflict);}
 *active=Some(host);Ok(())
}
pub(crate) fn with_active<T>(action:impl FnOnce(&ManagedHost)->Result<T,Error>)->Result<T,Error>{
 let mut active=ACTIVE.lock().map_err(|_|Error::Locked)?;
 let result=action(active.as_ref().ok_or(Error::Locked)?);
 if matches!(&result,Err(Error::Locked|Error::Scope|Error::Reset)){active.take();}
 result
}
/// Explicit user Unlink. The check and the detach happen under one ACTIVE lock, so nothing can be staged in between.
/// Refusal is the typed `UNLINK_BLOCKED`. Nothing is deleted, no network I/O happens and no Standalone store is opened.
pub(crate) fn unlink(scope:&Scope)->Result<(),String>{
 let mut active=ACTIVE.lock().map_err(|_|Error::Locked.to_string())?;
 let host=active.as_ref().ok_or_else(||Error::Locked.to_string())?;
 if !host.matches_scope(scope){return Err(Error::Scope.to_string());}
 match host.unlink_blocked(){
  Ok(true)=>return Err("UNLINK_BLOCKED".into()),
  Ok(false)=>{},
  Err(e)=>{if matches!(e,Error::Locked|Error::Scope|Error::Reset){active.take();}return Err(e.to_string());}
 }
 PENDING.lock().map_err(|_|Error::Locked.to_string())?.take();
 if let Some(host)=active.take(){host.lock().map_err(|e|e.to_string())?;}
 Ok(())
}
pub(crate) fn detach()->Result<(),Error>{
 PENDING.lock().map_err(|_|Error::Locked)?.take();
 let mut active=ACTIVE.lock().map_err(|_|Error::Locked)?;
 if let Some(host)=active.take(){host.lock()?;}Ok(())
}

#[cfg(test)]
mod tests {
 use super::*;
 fn scope()->Scope{
  Scope{origin:"https://gis.example.invalid".into(),issuer:"test".into(),subject:Uuid::new_v4(),organization:Uuid::new_v4(),project:Uuid::new_v4(),device:Uuid::new_v4(),session:Uuid::new_v4()}
 }
 #[test]
 fn native_cache_paths_are_scoped_and_separate(){
  let root=std::env::temp_dir().join(format!("ovg-native-host-{}",Uuid::new_v4()));
  std::fs::create_dir(&root).unwrap();
  let a=scope();let mut b=a.clone();b.project=Uuid::new_v4();
  let first=path_for(&root,&a).unwrap();let second=path_for(&root,&b).unwrap();
  assert_ne!(first,second);
  assert_eq!(first,path_for(&root,&a).unwrap());
  assert_eq!(first.parent().unwrap().file_name().unwrap(),"managed-v1");
  std::fs::create_dir(&first).unwrap();
  assert!(path_for(&root,&a).is_err());
  std::fs::remove_dir_all(root).unwrap();
 }
 #[test]
 fn process_clock_is_not_reusable_across_native_hosts(){
  let a=HostClock::new();let b=HostClock::new();
  let first=a.now().unwrap();let second=a.now().unwrap();
  assert_eq!(first.boot_id,second.boot_id);
  assert!(second.monotonic_ms>=first.monotonic_ms);
  assert_ne!(first.boot_id,b.now().unwrap().boot_id);
 }
 /// The single ACTIVE authority is process-global: tests that attach or detach it must not interleave.
 static ACTIVE_TESTS:Mutex<()>=Mutex::new(());
 fn linked_host(edit:bool)->(ManagedHost,PathBuf){
  use ed25519_dalek::{SigningKey,Signer};
  use ovg_managed_mobile::{lease::Claims,sync::{Bootstrap,Feature}};
  let root=std::env::temp_dir().join(format!("ovg-native-link-{}",Uuid::new_v4()));
  std::fs::create_dir(&root).unwrap();
  let scope=scope();
  let package=serde_json::to_vec(&[Bootstrap{layer_id:Uuid::new_v4(),source_id:Uuid::new_v4(),content_revision:"a".repeat(64),schema_revision:"b".repeat(64),cursor:10,permission_epoch:1,cacheable:true,features:vec![Feature{feature_id:"f1".into(),geometry:serde_json::json!({"type":"Point","coordinates":[106.0,10.0]}),properties:serde_json::json!({"name":"x"}),content_revision:"a".repeat(64)}],has_more:false,next_offset:None}]).unwrap();
  let digest:String=Sha256::digest(&package).iter().map(|b|format!("{b:02x}")).collect();
  let clock=HostClock::new();let anchor=clock.now().unwrap();
  let claims=Claims{version:1,scope:scope.clone(),key_id:"fixture".into(),package_digest:digest,permission_epoch:1,issued_ms:1000,expires_ms:600_000,can_edit:edit,can_create:false,can_delete:false,can_export:false};
  let payload=serde_json::to_vec(&claims).unwrap();let key=SigningKey::from_bytes(&[7;32]);
  let lease=Lease::verify(&payload,&key.sign(&payload).to_bytes(),&key.verifying_key(),"fixture",&scope,2000,anchor).unwrap();
  let host=ManagedHost::open(&root,scope,lease,Zeroizing::new([9;32]),clock).unwrap();
  host.install(&package).unwrap();
  (host,root)
 }
 #[test]
 fn connection_controls_enforce_consent_offline_and_lease_edit_rules_without_detaching(){
  let (host,root)=linked_host(false);
  let s=host.connection_status().unwrap();
  assert!(s.mode==SyncMode::Manual&&!s.manual_offline&&s.next_tick_in_ms.is_none()&&s.lease_remaining_ms>0);
  // Upload needs sync enabled and an edit lease; both refusals are plain Invalid, never a detach.
  assert!(matches!(host.configure_sync(false,true),Err(Error::Invalid)));
  assert!(matches!(host.configure_sync(true,true),Err(Error::Invalid)));
  assert!(host.configure_sync(true,false).unwrap().mode==SyncMode::ReadOnly);
  let s=host.set_offline(true).unwrap();
  assert!(s.manual_offline&&s.mode==SyncMode::Manual);
  assert!(matches!(host.configure_sync(true,false),Err(Error::Conflict)));
  assert!(!host.set_offline(false).unwrap().manual_offline);
  assert_eq!(host.cursor().unwrap(),10,"refusals leave the authority attached");
  host.lock().unwrap();std::fs::remove_dir_all(root).unwrap();
 }
 #[test]
 fn link_state_is_driven_only_by_verified_evidence_and_bounded_failure_reports(){
  let (host,root)=linked_host(true);
  // A fresh install-time host starts Unverified here because linked_host does not go through enrollment.
  assert!(host.connection_status().unwrap().link==LinkState::Unverified);
  host.mark_verified().unwrap();
  assert!(host.connection_status().unwrap().link==LinkState::Online);
  // 30 s later, with no new evidence, the controller reports Unverified again.
  let later=host.clock.now().unwrap().monotonic_ms+30_000;
  assert!(host.link().unwrap().controller.status(later,1).link==LinkState::Unverified);
  // Failure reports need no open tick and never open or close one.
  assert!(host.report_link(LinkState::Offline).unwrap().link==LinkState::Offline);
  assert!(host.report_link(LinkState::ServerUnavailable).unwrap().link==LinkState::ServerUnavailable);
  assert!(host.report_link(LinkState::ProtocolError).unwrap().link==LinkState::ProtocolError);
  assert!(matches!(host.tick_finish(TickResult::Idle),Err(Error::Conflict)));
  // Anything else is refused as Invalid (not a detach); a report can never claim Online.
  for bad in [LinkState::Online,LinkState::Unverified,LinkState::Reconnecting,LinkState::ManualOffline]{
   assert!(matches!(host.report_link(bad),Err(Error::Invalid)));
  }
  assert_eq!(host.cursor().unwrap(),10);
  // Manual offline wins over any failure report and over verification.
  host.set_offline(true).unwrap();
  host.mark_verified().unwrap();
  assert!(host.report_link(LinkState::Offline).unwrap().link==LinkState::ManualOffline);
  host.lock().unwrap();std::fs::remove_dir_all(root).unwrap();
 }
 #[test]
 fn sync_tick_opens_one_bounded_step_and_only_an_open_tick_can_be_reported(){
  let (host,root)=linked_host(true);
  let p=host.sync_plan(false).unwrap();
  assert!(p.progress.cursor==10&&p.progress.queued==0&&p.next.is_none());
  assert!(plan_json(&p)["next"].is_null());
  // Manual mode: nothing is due and a report without an open tick is refused.
  let t=host.tick_begin().unwrap();
  assert!(t.plan.is_none()&&!t.allow_upload);
  assert!(matches!(host.tick_finish(TickResult::Idle),Err(Error::Conflict)));
  host.configure_sync(true,false).unwrap();
  let t=host.tick_begin().unwrap();
  assert!(t.plan.is_some()&&!t.allow_upload);
  // A second begin while one is open schedules nothing.
  assert!(host.tick_begin().unwrap().plan.is_none());
  let s=host.tick_finish(TickResult::Idle).unwrap();
  assert!(s.failures==0&&s.next_tick_in_ms.is_some_and(|n|n>0));
  assert!(matches!(host.tick_finish(TickResult::Idle),Err(Error::Conflict)));
  assert!(host.tick_begin().unwrap().plan.is_none(),"idle interval has not elapsed");
  assert!(matches!(parse_tick_result("later"),Err(Error::Invalid)));
  // Upload consent is only offered with an edit lease.
  host.configure_sync(true,true).unwrap();
  assert!(host.tick_begin().unwrap().allow_upload);
  host.lock().unwrap();std::fs::remove_dir_all(root).unwrap();
 }
 #[test]
 fn unlink_refuses_unresolved_work_then_detaches_without_deleting_data(){
  let _serial=ACTIVE_TESTS.lock().unwrap_or_else(|e|e.into_inner());
  detach().unwrap();
  let (host,root)=linked_host(true);
  let scope=host.scope.clone();
  let mut other=scope.clone();other.project=Uuid::new_v4();
  attach(host).unwrap();
  // Wrong scope never reaches the store.
  assert_eq!(unlink(&other),Err("SCOPE_MISMATCH".to_owned()));
  assert!(with_active(|h|h.cursor()).is_ok());
  // A staged edit blocks Unlink and leaves the authority attached.
  let source=with_active(|h|h.access(|s,c|s.cached_sources(c))).unwrap()[0];
  let commit=ovg_managed_mobile::sync::Commit{session_id:scope.session,source_id:source,base_content_revision:"a".repeat(64),base_schema_revision:Some("b".repeat(64)),operation_id:format!("mobile-{}-1",scope.session),allow_deletes:false,operations:vec![serde_json::json!({"op_type":"update","feature_id":"f1","properties":{"name":"y"}})]};
  with_active(|h|h.enqueue(&serde_json::to_vec(&commit).unwrap())).unwrap();
  assert_eq!(unlink(&scope),Err("UNLINK_BLOCKED".to_owned()));
  assert!(with_active(|h|h.cursor()).is_ok());
  // Once the edit is discarded, Unlink detaches; the encrypted store stays on disk.
  with_active(|h|h.discard(&commit.operation_id)).unwrap();
  assert_eq!(unlink(&scope),Ok(()));
  assert!(matches!(with_active(|h|h.cursor()),Err(Error::Locked)));
  assert!(std::fs::read_dir(root.join("managed-v1")).unwrap().next().is_some());
  std::fs::remove_dir_all(root).unwrap();
 }
 #[test]
 fn inactive_authority_cannot_read_or_write(){
  let _serial=ACTIVE_TESTS.lock().unwrap_or_else(|e|e.into_inner());
  detach().unwrap();
  assert!(matches!(with_active(|host|host.cursor()),Err(Error::Locked)));
  assert!(matches!(with_active(|host|host.status(None,25)),Err(Error::Locked)));
  detach().unwrap();
 }
}

/// Compile-time deployment pins: never trust a key supplied by a response.
fn trust(scope:&Scope)->Result<(VerifyingKey,&'static str),Error>{
 if Some(scope.origin.as_str())!=option_env!("OVG_MOBILE_OFFLINE_TRUST_ORIGIN")||scope.origin!=scope.issuer{return Err(Error::Locked);}
 let raw=option_env!("OVG_MOBILE_OFFLINE_TRUST_KEY_HEX").ok_or(Error::Locked)?;
 let id=option_env!("OVG_MOBILE_OFFLINE_TRUST_KEY_ID").filter(|s|!s.is_empty()).ok_or(Error::Locked)?;
 if raw.len()!=64||!raw.is_ascii(){return Err(Error::Locked);}
 let mut key=[0u8;32];
 for(i,b)in key.iter_mut().enumerate(){*b=u8::from_str_radix(&raw[2*i..2*i+2],16).map_err(|_|Error::Locked)?;}
 Ok((VerifyingKey::from_bytes(&key).map_err(|_|Error::Locked)?,id))
}
struct Pending { scope:Scope, challenge:String, clock:HostClock }
static PENDING:Mutex<Option<Pending>>=Mutex::new(None);
pub(crate) fn begin_enrollment(scope:Scope)->Result<String,Error>{
 scope.validate()?;trust(&scope)?;
 if !crate::media_keys::PlatformKeys::available(){return Err(Error::Locked);}
 let mut pending=PENDING.lock().map_err(|_|Error::Locked)?;
 if ACTIVE.lock().map_err(|_|Error::Locked)?.is_some(){return Err(Error::Conflict);}
 let challenge=Uuid::new_v4().simple().to_string();
 *pending=Some(Pending{scope,challenge:challenge.clone(),clock:HostClock::new()});
 Ok(challenge)
}
pub(crate) fn install_enrollment(root:&Path,scope:&Scope,payload:&[u8],signature:&[u8],proof:&[u8],package:&[u8])->Result<(),Error>{
 let mut pending=PENDING.lock().map_err(|_|Error::Locked)?;
 let p=pending.take().ok_or(Error::Locked)?;
 if &p.scope!=scope||p.clock.start.elapsed().as_secs()>60||payload.len()>8192||package.len()>10*1024*1024{return Err(Error::Locked);}
 let (key,key_id)=trust(scope)?;
 let sig:[u8;64]=signature.try_into().map_err(|_|Error::Invalid)?;
 let proof_sig:[u8;64]=proof.try_into().map_err(|_|Error::Invalid)?;
 let digest=Sha256::digest(payload).iter().map(|b|format!("{b:02x}")).collect::<String>();
 let proof_message=format!("ovg-mobile-offline-v1:{}:{}",p.challenge,digest);
 key.verify_strict(proof_message.as_bytes(),&Signature::from_bytes(&proof_sig)).map_err(|_|Error::Locked)?;
 let claims:ovg_managed_mobile::lease::Claims=serde_json::from_slice(payload).map_err(|_|Error::Invalid)?;
 let anchor=p.clock.now()?;
 let elapsed=i64::try_from(anchor.monotonic_ms).map_err(|_|Error::Locked)?;
 let server_ms=claims.issued_ms.checked_add(elapsed).ok_or(Error::Locked)?;
 let lease=Lease::verify(payload,&sig,&key,key_id,scope,server_ms,anchor)?;
 let mut h=Sha256::new();h.update(b"ovg-managed-sqlcipher-key-v1");h.update(scope.digest()?);
 let digest=h.finalize();let mut bytes=[0u8;16];bytes.copy_from_slice(&digest[..16]);bytes[6]=(bytes[6]&15)|0x80;bytes[8]=(bytes[8]&63)|0x80;
 let key_scope=Uuid::from_bytes(bytes);
 crate::media_keys::PlatformKeys::provision(key_scope).map_err(|_|Error::Locked)?;
 let raw_key=crate::media_keys::PlatformKeys.key_for(key_scope).map_err(|_|Error::Locked)?;
 let host=ManagedHost::open(root,scope.clone(),lease,raw_key,p.clock)?;
 host.install(package)?;
 host.mark_verified()?;
 attach(host)
}
