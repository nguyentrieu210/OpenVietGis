//! Native-only managed cache host. No exported constructor, key, trust root,
//! arbitrary clock, or unsigned snapshot is accepted from Dart or plugins.
//! The platform enrollment/lease issuer must be qualified before activation.
use std::{path::{Path,PathBuf},sync::Mutex,time::{Instant,SystemTime,UNIX_EPOCH}};
use ovg_managed_mobile::{Scope,Error,lease::{Clock,Lease},store::Store,sync::{Commit,Receipt}};
use zeroize::Zeroizing;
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
  Ok(Self{store:Mutex::new(Some(store)),scope,clock})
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
 pub(crate) fn delta(&self,start:i64,bytes:&[u8])->Result<(),Error>{self.access(|s,c|s.apply_delta(c,start,bytes))}
 pub(crate) fn enqueue(&self,bytes:&[u8])->Result<(),Error>{
  if bytes.len()>MAX_BYTES{return Err(Error::Limit);}
  let intent:Commit=serde_json::from_slice(bytes).map_err(|_|Error::Invalid)?;
  self.access(|s,c|s.enqueue(c,&intent))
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
pub(crate) fn detach()->Result<(),Error>{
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
 #[test]
 fn inactive_authority_cannot_read_or_write(){
  detach().unwrap();
  assert!(matches!(with_active(|host|host.cursor()),Err(Error::Locked)));
  assert!(matches!(with_active(|host|host.status(None,25)),Err(Error::Locked)));
  detach().unwrap();
 }
}
