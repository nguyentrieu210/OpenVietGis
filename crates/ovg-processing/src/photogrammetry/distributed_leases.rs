//! In-memory coordinator lease ledger. Trusted authenticated worker registry,
//! artifact verification and stop confirmation are external. Serialize access
//! under one coordinator lock; expired work stays reserved until confirmed dead.
use super::{distributed as dispatch,Budget};
use std::collections::{BTreeMap,BTreeSet};
#[derive(Debug,Clone,Copy,PartialEq,Eq)]pub enum State{Running,Quarantined}
#[derive(Debug,Clone)]pub struct Lease{
 pub id:String,pub worker:String,pub project:String,pub job:String,pub input_sha256:String,
 pub build_sha256:String,pub demand:Budget,pub deadline_ms:u64,pub state:State,
}
#[derive(Debug,Clone)]pub struct Receipt{pub lease:String,pub worker:String,pub project:String,pub job:String,
 pub input_sha256:String,pub build_sha256:String,pub artifact_sha256:String,pub artifact_bytes:u64}
#[derive(Debug)]pub enum Error{Invalid,Limit,Busy,Stale,Expired,Unverified,Dispatch(dispatch::Error)}
type JobKey=(String,String);
type ConsentKey=(String,String,String,String,String);
pub struct Ledger{active:BTreeMap<String,Lease>,used:BTreeSet<String>,completed:BTreeSet<JobKey>,
 consumed:BTreeSet<ConsentKey>,last_ms:u64,max_leases:usize}
fn consent_key(c:&dispatch::Consent)->ConsentKey{(c.project.clone(),c.job.clone(),c.worker.clone(),c.destination.clone(),c.input_manifest_sha256.clone())}
impl Ledger{
 pub fn new(max_leases:usize)->Result<Self,Error>{
 if max_leases==0||max_leases>100000{return Err(Error::Limit);}
 Ok(Self{active:BTreeMap::new(),used:BTreeSet::new(),completed:BTreeSet::new(),consumed:BTreeSet::new(),last_ms:0,max_leases})
 }
 fn clock(&mut self,now:u64)->Result<(),Error>{if now<self.last_ms{return Err(Error::Invalid);}self.last_ms=now;Ok(())}
 /// A worker slot is exclusive for the entire lease, including quarantine.
 /// Remote consent is consumed once per exact project/job/worker/destination/input.
 pub fn dispatch(&mut self,id:&str,job:&dispatch::Job<'_>,workers:&[dispatch::Worker],builds:&BTreeSet<String>,
 consents:&[dispatch::Consent],now:u64,deadline:u64)->Result<Lease,Error>{
 self.clock(now)?;
 if !super::valid_id(id)||deadline<=now||deadline-now>86_400_000||self.used.contains(id){return Err(Error::Invalid);}
 if self.used.len()>=self.max_leases||workers.len()>4096||consents.len()>4096{return Err(Error::Limit);}
 let mut seen=BTreeSet::new();for w in workers{if !super::valid_id(&w.id)||!seen.insert(&w.id){return Err(Error::Invalid);}}
 if self.completed.contains(&(job.project.into(),job.id.into()))||
 self.active.values().any(|a|a.project==job.project&&a.job==job.id){return Err(Error::Busy);}
 let occupied:BTreeSet<_>=self.active.values().map(|a|a.worker.as_str()).collect();
 let candidates:Vec<_>=workers.iter().filter(|w|!occupied.contains(w.id.as_str())&&deadline<=w.qualification_expires_ms).cloned().collect();
 let permitted:Vec<_>=consents.iter().filter(|c|deadline<=c.expires_ms&&!self.consumed.contains(&consent_key(c))).cloned().collect();
 let w=dispatch::select(job,&candidates,builds,&permitted,now).map_err(Error::Dispatch)?;
 let consumed=if w.remote{
 let c=permitted.iter().find(|c|c.project==job.project&&c.job==job.id&&c.worker==w.id&&c.destination==w.location&&
 c.input_manifest_sha256==job.input_manifest_sha256&&job.transfer_bytes<=c.allowed_bytes).ok_or(Error::Invalid)?;
 Some(consent_key(c))
 }else{None};
 let lease=Lease{id:id.into(),worker:w.id.clone(),project:job.project.into(),job:job.id.into(),input_sha256:job.input_manifest_sha256.into(),
 build_sha256:w.build_sha256.clone(),demand:job.demand,deadline_ms:deadline,state:State::Running};
 if let Some(c)=consumed{self.consumed.insert(c);}
 self.used.insert(id.into());self.active.insert(id.into(),lease.clone());Ok(lease)
 }
 pub fn lease(&self,id:&str)->Option<&Lease>{self.active.get(id)}
 /// Expiry does NOT release the slot. Caller must stop/reconcile the worker.
 pub fn expire(&mut self,now:u64)->Result<Vec<String>,Error>{
 self.clock(now)?;let mut expired=Vec::new();
 for l in self.active.values_mut(){if l.state==State::Running&&now>=l.deadline_ms{l.state=State::Quarantined;expired.push(l.id.clone());}}Ok(expired)
 }
 pub fn quarantine(&mut self,id:&str)->Result<(),Error>{
 let l=self.active.get_mut(id).ok_or(Error::Stale)?;l.state=State::Quarantined;Ok(())
 }
 /// trusted_stop is an external supervisor attestation, not a worker claim.
 pub fn confirm_stop(&mut self,id:&str,worker:&str,trusted_stop:bool)->Result<(),Error>{
 let l=self.active.get(id).ok_or(Error::Stale)?;
 if l.worker!=worker||l.state!=State::Quarantined{return Err(Error::Stale);}
 if !trusted_stop{return Err(Error::Unverified);}self.active.remove(id);Ok(())
 }
 /// Only verified immutable output and trusted worker termination allow success.
 /// Caller must publish the exact artifact transactionally before acknowledgement.
 pub fn finish(&mut self,r:&Receipt,now:u64,verified:bool,trusted_stop:bool)->Result<(),Error>{
 self.clock(now)?;
 let l=self.active.get(&r.lease).ok_or(Error::Stale)?;
 if l.state!=State::Running||l.worker!=r.worker||l.project!=r.project||l.job!=r.job||
 l.input_sha256!=r.input_sha256||l.build_sha256!=r.build_sha256{return Err(Error::Stale);}
 if now>=l.deadline_ms{self.active.get_mut(&r.lease).unwrap().state=State::Quarantined;return Err(Error::Expired);}
 if !verified||!trusted_stop||!super::digest(&r.artifact_sha256)||r.artifact_bytes==0||r.artifact_bytes>l.demand.scratch_bytes{return Err(Error::Unverified);}
 let key=(l.project.clone(),l.job.clone());self.active.remove(&r.lease);self.completed.insert(key);Ok(())
 }
}
#[cfg(test)]mod tests{
 use super::*;use crate::photogrammetry::{Operation,Device,Precision};
 fn budget()->Budget{Budget{host_bytes:100,device_bytes:0,scratch_bytes:100,threads:2}}
 fn worker(remote:bool)->dispatch::Worker{dispatch::Worker{id:"w".into(),project:"p".into(),location:"vn".into(),build_sha256:"a".repeat(64),
 authenticated:true,revoked:false,qualification_expires_ms:100,operations:[Operation::InspectImages].into_iter().collect(),
 device:Device::Cpu,precision:Precision::F32,available:budget(),remote}}
 fn job<'a>(id:&'a str,d:&'a str)->dispatch::Job<'a>{dispatch::Job{project:"p",id,input_manifest_sha256:d,transfer_bytes:10,operation:Operation::InspectImages,
 device:Device::Cpu,precision:Precision::F32,demand:budget(),offline:false}}
 fn builds()->BTreeSet<String>{["a".repeat(64)].into_iter().collect()}
 #[test]fn expiry_quarantines_worker_until_confirmed(){
 let d="b".repeat(64);let mut l=Ledger::new(10).unwrap();let w=[worker(false)];
 l.dispatch("a",&job("j",&d),&w,&builds(),&[],1,10).unwrap();assert_eq!(l.expire(10).unwrap(),vec!["a"]);
 assert!(l.dispatch("b",&job("k",&d),&w,&builds(),&[],10,20).is_err());
 assert!(l.confirm_stop("a","w",false).is_err());l.confirm_stop("a","w",true).unwrap();
 assert!(l.dispatch("b",&job("k",&d),&w,&builds(),&[],10,20).is_ok());
 }
 #[test]fn remote_consent_cannot_be_replayed(){
 let d="b".repeat(64);let mut l=Ledger::new(10).unwrap();let w=[worker(true)];
 let c=[dispatch::Consent{project:"p".into(),job:"j".into(),worker:"w".into(),destination:"vn".into(),input_manifest_sha256:d.clone(),allowed_bytes:10,expires_ms:90}];
 l.dispatch("a",&job("j",&d),&w,&builds(),&c,1,10).unwrap();l.quarantine("a").unwrap();l.confirm_stop("a","w",true).unwrap();
 assert!(l.dispatch("b",&job("j",&d),&w,&builds(),&c,2,20).is_err());
 }
 #[test]fn receipt_must_bind_exact_lease_and_verified_output(){
 let d="b".repeat(64);let mut l=Ledger::new(10).unwrap();let w=[worker(false)];
 l.dispatch("a",&job("j",&d),&w,&builds(),&[],1,10).unwrap();
 let mut r=Receipt{lease:"a".into(),worker:"w".into(),project:"p".into(),job:"j".into(),input_sha256:d.clone(),build_sha256:"a".repeat(64),artifact_sha256:"c".repeat(64),artifact_bytes:20};
 assert!(l.finish(&r,2,false,true).is_err());r.worker="wrong".into();assert!(l.finish(&r,2,true,true).is_err());
 r.worker="w".into();l.finish(&r,2,true,true).unwrap();assert!(l.dispatch("b",&job("j",&d),&w,&builds(),&[],3,20).is_err());
 }
}
