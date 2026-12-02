//! Versioned exact-byte signed envelope. No self-issued lease or wall clock trust.
use super::{Scope,Error,rev};
use ed25519_dalek::{Signature,VerifyingKey};
use serde::{Serialize,Deserialize};
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claims{pub version:u8,pub scope:Scope,pub key_id:String,pub package_digest:String,pub permission_epoch:i64,pub issued_ms:i64,pub expires_ms:i64,pub can_edit:bool,
 /// Per-action claims. v1 payloads omit them and parse as false: absence never grants anything.
 #[serde(default)] pub can_create:bool,#[serde(default)] pub can_delete:bool,#[serde(default)] pub can_export:bool}
/// What a caller is about to do under the lease. `From<bool>` keeps the former `edit` flag call sites (true = Edit).
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Action{Read,Edit,Create,Delete,Export}
impl From<bool> for Action{fn from(edit:bool)->Self{if edit{Self::Edit}else{Self::Read}}}
impl Claims{
 /// Deny by default: only an explicit true claim permits a non-read action.
 pub fn allows(&self,action:Action)->bool{match action{Action::Read=>true,Action::Edit=>self.can_edit,Action::Create=>self.can_create,Action::Delete=>self.can_delete,Action::Export=>self.can_export}}
}
#[derive(Clone,Debug)]
pub struct Clock{pub boot_id:String,pub monotonic_ms:u64,pub wall_ms:i64}
pub struct Lease{claims:Claims,anchor:Clock,server_ms:i64}
impl Lease{
 pub fn verify(payload:&[u8],signature:&[u8;64],key:&VerifyingKey,key_id:&str,scope:&Scope,server_ms:i64,anchor:Clock)->Result<Self,Error>{
  if payload.len()>8192||anchor.boot_id.is_empty()||server_ms<=0{return Err(Error::Invalid);}
  key.verify_strict(payload,&Signature::from_bytes(signature)).map_err(|_|Error::Locked)?;
  let c:Claims=serde_json::from_slice(payload).map_err(|_|Error::Invalid)?;
  scope.validate()?;
  if &c.scope!=scope||c.key_id!=key_id{return Err(Error::Scope);}
  if c.version!=1||!rev(&c.package_digest)||c.permission_epoch<1||c.issued_ms<=0||c.issued_ms>server_ms||c.expires_ms<=server_ms||c.expires_ms.checked_sub(c.issued_ms).is_none_or(|n|n>86400000){return Err(Error::Locked);}
  Ok(Self{claims:c,anchor,server_ms})
 }
 pub fn check(&self,clock:&Clock,scope:&Scope,epoch:i64,action:impl Into<Action>)->Result<(),Error>{
  let action=action.into();
  if &self.claims.scope!=scope||epoch!=self.claims.permission_epoch{return Err(Error::Scope);}
  let elapsed=clock.monotonic_ms.checked_sub(self.anchor.monotonic_ms).and_then(|n|i64::try_from(n).ok()).ok_or(Error::Locked)?;
  if clock.boot_id!=self.anchor.boot_id||clock.wall_ms<self.anchor.wall_ms||self.server_ms.checked_add(elapsed).is_none_or(|t|t>=self.claims.expires_ms)|| !self.claims.allows(action){return Err(Error::Locked);}Ok(())
 }
 /// Time remaining according to the SAME verified anchor used by check.
 /// A display/read operation never re-anchors the signed lease.
 pub fn remaining_ms(&self,clock:&Clock,scope:&Scope,epoch:i64)->Result<u64,Error>{
  self.check(clock,scope,epoch,false)?;
  let elapsed=clock.monotonic_ms.checked_sub(self.anchor.monotonic_ms).and_then(|n|i64::try_from(n).ok()).ok_or(Error::Locked)?;
  let current=self.server_ms.checked_add(elapsed).ok_or(Error::Locked)?;
  u64::try_from(self.claims.expires_ms.checked_sub(current).ok_or(Error::Locked)?).map_err(|_|Error::Locked)
 }
 pub fn claims(&self)->&Claims{&self.claims}
}
