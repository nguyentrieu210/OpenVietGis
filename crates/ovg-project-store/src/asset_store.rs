//! Portable project-owned assets. Data chunks live in the same SQLite transaction
//! domain as vectors, so native backup/restore includes them automatically.
use super::*;
use std::io::{Read,Write};
use std::sync::atomic::{AtomicBool,Ordering};
const CHUNK:usize=1024*1024;
const MAX:u64=512*1024*1024;
const TOTAL:u64=2*1024*1024*1024;
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub struct AssetMeta{pub id:Uuid,pub kind:String,pub epsg:Option<u32>,pub bytes:u64,pub sha256:String}
fn native_cad(kind:&str)->bool{matches!(kind,"cad-native-dwg"|"cad-native-dxf")}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub struct CadVersion{pub asset:Uuid,pub parent:Uuid,pub parent_sha:String}
fn profile(kind:&str,epsg:Option<u32>)->bool{match kind{
 "cad"=>epsg==Some(4326),"cad-native-dwg"|"cad-native-dxf"=>epsg.is_none(),"las"|"laz"|"copc"=>epsg.is_some_and(|e|e>0),"glb"|"mbtiles"|"tiff"|"tiles3d"=>epsg.is_none(),_=>false
}}
fn size_limit(kind:&str)->u64{if kind=="tiles3d"{128*1024*1024}else{MAX}}
fn cancelled(c:&AtomicBool)->Result<()>{if c.load(Ordering::Acquire){Err(Error::Conflict)}else{Ok(())}}
fn valid_payload_owner(db:&Connection,owner:&str,kind:&str,bytes:u64,sha:&str)->Result<bool>{
 Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM project_asset a WHERE a.id=?1 AND a.kind=?2 AND a.bytes=?3 AND a.sha256=?4 AND NOT EXISTS(SELECT 1 FROM cad_payload_alias c WHERE c.asset=a.id))",params![owner,kind,bytes,sha],|r|r.get(0))?)
}
fn valid_commands(v:&serde_json::Value)->bool{
 let Some(steps)=v.as_array()else{return false};if steps.is_empty()||steps.len()>16{return false}
 steps.iter().all(|s|match s["type"].as_str(){
  Some("undo"|"redo")=>s.as_object().is_some_and(|o|o.len()==1),
  Some("transform")=>{
   let handle=s["entity"].as_str().is_some_and(|h|!h.is_empty()&&h.len()<=16&&h.bytes().all(|c|c.is_ascii_hexdigit()&&!c.is_ascii_lowercase()));
   let e=&s["edit"];let fields:&[&str]=match e["type"].as_str(){Some("move")=>&["dx","dy"],Some("rotate")=>&["x","y","angle"],Some("scale")=>&["x","y","factor"],_=>return false};
   handle&&s.as_object().is_some_and(|o|o.len()==3)&&e.as_object().is_some_and(|o|o.len()==fields.len()+1)&&fields.iter().all(|k|e[*k].as_f64().is_some_and(|n|n.is_finite()&&n.abs()<=1e12))
  },_=>false
 })
}
impl Store{
 pub fn assets(&self)->Result<Vec<AssetMeta>>{
  let db=self.db.lock().map_err(lock_err)?;
  let mut q=db.prepare("SELECT id,kind,epsg,bytes,sha256 FROM project_asset ORDER BY id LIMIT 33")?;
  let rows=q.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))?;
  let mut out=Vec::new();for r in rows{let (id,kind,epsg,bytes,sha256)=r?;out.push(AssetMeta{id:Uuid::parse_str(&id).map_err(|_|Error::Invalid)?,kind,epsg,bytes,sha256})}
  if out.len()>32{return Err(Error::Limit)}Ok(out)
 }
 /// Caller supplies an already validated private snapshot, never an external live file.
 pub fn attach_asset(&self,id:Uuid,kind:&str,epsg:Option<u32>,path:&Path,expected:u64,cancel:&AtomicBool)->Result<AssetMeta>{
  self.attach_checked(id,kind,epsg,path,expected,cancel,None,None)
 }
 /// Immutable CAD document version; preserve native coordinates without
 /// claiming WGS84. Parent digest and project revision are checked atomically.
 pub fn attach_cad_version(&self,id:Uuid,kind:&str,path:&Path,expected:u64,expected_sha:&str,parent:Option<(Uuid,&str)>,cancel:&AtomicBool)->Result<AssetMeta>{
  if !native_cad(kind)||expected_sha.len()!=64{return Err(Error::Invalid)}
  self.attach_checked(id,kind,None,path,expected,cancel,Some(expected_sha),parent)
 }
 fn attach_checked(&self,id:Uuid,kind:&str,epsg:Option<u32>,path:&Path,expected:u64,cancel:&AtomicBool,expected_sha:Option<&str>,parent:Option<(Uuid,&str)>)->Result<AssetMeta>{
  let mut db=self.db.lock().map_err(lock_err)?;let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
  next(&tx,expected)?;
  let asset=Self::attach_tx(&tx,id,kind,epsg,path,cancel,expected_sha,parent)?;
  tx.commit()?;Ok(asset)
 }
 pub(super) fn attach_tx(tx:&rusqlite::Transaction<'_>,id:Uuid,kind:&str,epsg:Option<u32>,path:&Path,cancel:&AtomicBool,expected_sha:Option<&str>,parent:Option<(Uuid,&str)>)->Result<AssetMeta>{
  if id.is_nil()||!profile(kind,epsg){return Err(Error::Invalid)}
  let meta=std::fs::symlink_metadata(path).map_err(|_|Error::Storage)?;
  if !meta.file_type().is_file()||meta.len()==0||meta.len()>size_limit(kind){return Err(Error::Limit)}
  let mut input=std::fs::File::open(path).map_err(|_|Error::Storage)?;
  let (count,used):(u64,u64)=tx.query_row("SELECT count(*),coalesce(sum(bytes),0) FROM project_asset",[],|r|Ok((r.get(0)?,r.get(1)?)))?;
  if count>=32||used.saturating_add(meta.len())>TOTAL{return Err(Error::Limit)}
  if let Some((p,sha))=parent{
   let old:Option<(String,String)>=tx.query_row("SELECT kind,sha256 FROM project_asset WHERE id=?1",[p.to_string()],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
   if old.as_ref().is_none_or(|(k,h)|k!=kind||h!=sha)||p==id||expected_sha==Some(sha){return Err(Error::Conflict)}
  }
  let key=id.to_string();
  tx.execute("INSERT INTO project_asset VALUES(?1,?2,?3,?4,?5)",params![key,kind,epsg,meta.len(),"0".repeat(64)])?;
  let mut hash=Sha256::new();let mut size=0u64;let mut seq=0u32;let mut buf=vec![0u8;CHUNK];
  loop{
   cancelled(cancel)?;let mut n=0;
   while n<CHUNK{let k=input.read(&mut buf[n..]).map_err(|_|Error::Storage)?;if k==0{break}n+=k;}
   if n==0{break}
   size+=n as u64;if size>meta.len(){return Err(Error::Conflict)}
   hash.update(&buf[..n]);tx.execute("INSERT INTO project_asset_chunk VALUES(?1,?2,?3)",params![key,seq,&buf[..n]])?;seq+=1;
  }
  if size!=meta.len(){return Err(Error::Conflict)}
  let sha256=format!("{:x}",hash.finalize());
  if expected_sha.is_some_and(|s|s!=sha256){return Err(Error::Conflict)}
  tx.execute("UPDATE project_asset SET sha256=?1 WHERE id=?2",params![sha256,key])?;
  if let Some((p,sha))=parent{tx.execute("INSERT INTO cad_version VALUES(?1,?2,?3)",params![key,p.to_string(),sha])?;}
  cancelled(cancel)?;
  Ok(AssetMeta{id,kind:kind.into(),epsg,bytes:size,sha256})
 }
 /// Restore an existing immutable payload without copying its bytes in SQLite.
 /// The logical version and direct parent remain distinct. No alias chains.
 pub(super) fn attach_cad_alias_tx(tx:&rusqlite::Transaction<'_>,id:Uuid,source:Uuid,parent:Uuid,parent_sha:&str,sha:&str,path:&Path,cancel:&AtomicBool)->Result<AssetMeta>{
  if id.is_nil()||source==parent||id==source||id==parent||sha.len()!=64||sha==parent_sha{return Err(Error::Conflict)}
  let (kind,bytes,actual):(String,u64,String)=tx.query_row("SELECT kind,bytes,sha256 FROM project_asset WHERE id=?1",[source.to_string()],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
  if kind!="cad-native-dxf"||actual!=sha{return Err(Error::Conflict)}
  let (pk,ps):(String,String)=tx.query_row("SELECT kind,sha256 FROM project_asset WHERE id=?1",[parent.to_string()],|r|Ok((r.get(0)?,r.get(1)?)))?;
  if pk!=kind||ps!=parent_sha{return Err(Error::Conflict)}
  let (count,used):(u64,u64)=tx.query_row("SELECT count(*),coalesce(sum(bytes),0) FROM project_asset",[],|r|Ok((r.get(0)?,r.get(1)?)))?;
  if count>=32||used.saturating_add(bytes)>TOTAL{return Err(Error::Limit)}
  let owner:String=tx.query_row("SELECT owner FROM cad_payload_alias WHERE asset=?1",[source.to_string()],|r|r.get(0)).optional()?.unwrap_or_else(||source.to_string());
  if !valid_payload_owner(tx,&owner,&kind,bytes,sha)?{return Err(Error::Invalid)}
  if !std::fs::symlink_metadata(path).map_err(|_|Error::Storage)?.file_type().is_file(){return Err(Error::Invalid)}
  let mut f=std::fs::File::open(path).map_err(|_|Error::Storage)?;let mut h=Sha256::new();let mut n=0u64;let mut buf=vec![0;CHUNK];
  loop{cancelled(cancel)?;let k=f.read(&mut buf).map_err(|_|Error::Storage)?;if k==0{break}n+=k as u64;if n>bytes{return Err(Error::Conflict)}h.update(&buf[..k]);}
  if n!=bytes||format!("{:x}",h.finalize())!=sha{return Err(Error::Conflict)}
  let key=id.to_string();
  tx.execute("INSERT INTO project_asset VALUES(?1,?2,NULL,?3,?4)",params![key,kind,bytes,sha])?;
  tx.execute("INSERT INTO cad_version VALUES(?1,?2,?3)",params![key,parent.to_string(),parent_sha])?;
  tx.execute("INSERT INTO cad_payload_alias VALUES(?1,?2)",params![key,owner])?;
  cancelled(cancel)?;Ok(AssetMeta{id,kind,epsg:None,bytes,sha256:sha.into()})
 }
 /// Native batch receipt commits with its immutable child, never separately.
 pub fn attach_cad_command_version(&self,id:Uuid,kind:&str,path:&Path,expected:u64,sha:&str,parent:Uuid,parent_sha:&str,commands:&serde_json::Value,cancel:&AtomicBool)->Result<AssetMeta>{
  if !native_cad(kind)||sha.len()!=64||!valid_commands(commands){return Err(Error::Invalid)}
  let encoded=serde_json::to_string(commands).map_err(|_|Error::Invalid)?;
  if encoded.len()>32768{return Err(Error::Limit)}
  let mut db=self.db.lock().map_err(lock_err)?;let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
  next(&tx,expected)?;let asset=Self::attach_tx(&tx,id,kind,None,path,cancel,Some(sha),Some((parent,parent_sha)))?;
  tx.execute("INSERT INTO cad_command_receipt VALUES(?1,?2)",params![id.to_string(),encoded])?;
  cancelled(cancel)?;tx.commit()?;Ok(asset)
 }
 pub fn cad_commands(&self,id:Uuid,expected:u64)->Result<Option<serde_json::Value>>{
  let db=self.db.lock().map_err(lock_err)?;if rev(&db)?!=expected{return Err(Error::Conflict)}
  let raw:Option<String>=db.query_row("SELECT commands_json FROM cad_command_receipt WHERE asset=?1",[id.to_string()],|r|r.get(0)).optional()?;
  raw.map(|s|{if s.len()>32768{return Err(Error::Limit)}let v=serde_json::from_str(&s).map_err(|_|Error::Invalid)?;if !valid_commands(&v){return Err(Error::Invalid)}Ok(v)}).transpose()
 }
 pub fn cad_history_usage(&self,expected:u64)->Result<serde_json::Value>{
  let db=self.db.lock().map_err(lock_err)?;if rev(&db)?!=expected{return Err(Error::Conflict)}
  let (count,logical):(u64,u64)=db.query_row("SELECT count(*),coalesce(sum(bytes),0) FROM project_asset",[],|r|Ok((r.get(0)?,r.get(1)?)))?;
  let (aliases,saved):(u64,u64)=db.query_row("SELECT count(*),coalesce(sum(a.bytes),0) FROM cad_payload_alias c JOIN project_asset a ON a.id=c.asset",[],|r|Ok((r.get(0)?,r.get(1)?)))?;
  Ok(serde_json::json!({"assets":count,"logical_bytes":logical,"physical_payload_bytes":logical.checked_sub(saved).ok_or(Error::Invalid)?,"deduplicated_bytes":saved,"aliases":aliases,"asset_limit":32,"logical_limit":TOTAL}))
 }
 pub fn materialize_asset(&self,id:Uuid,dest:&Path,cancel:&AtomicBool)->Result<AssetMeta>{
  let db=self.db.lock().map_err(lock_err)?;
  let key=id.to_string();
  let (kind,epsg,bytes,sha256):(String,Option<u32>,u64,String)=db.query_row("SELECT kind,epsg,bytes,sha256 FROM project_asset WHERE id=?1",[&key],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
  if bytes==0||bytes>size_limit(&kind)||!profile(&kind,epsg){return Err(Error::Invalid)}
  let mut tmp=tempfile::NamedTempFile::new_in(dest.parent().ok_or(Error::Invalid)?).map_err(|_|Error::Storage)?;
  let mut hash=Sha256::new();let mut total=0u64;let mut seq=0u32;
  let owner:Option<String>=db.query_row("SELECT owner FROM cad_payload_alias WHERE asset=?1",[&key],|r|r.get(0)).optional()?;
  let physical=if let Some(owner)=owner{
   if !valid_payload_owner(&db,&owner,&kind,bytes,&sha256)?||db.query_row("SELECT EXISTS(SELECT 1 FROM project_asset_chunk WHERE asset=?1)",[&key],|r|r.get::<_,bool>(0))?{return Err(Error::Invalid)}owner
  }else{key};
  let mut q=db.prepare("SELECT seq,data FROM project_asset_chunk WHERE asset=?1 ORDER BY seq")?;
  let mut rows=q.query([physical])?;
  while let Some(r)=rows.next()?{
   cancelled(cancel)?;let n:u32=r.get(0)?;let b:Vec<u8>=r.get(1)?;
   if n!=seq||b.is_empty()||b.len()>CHUNK||total%CHUNK as u64!=0{return Err(Error::Invalid)}
   total+=b.len()as u64;if total>bytes{return Err(Error::Invalid)}
   hash.update(&b);tmp.write_all(&b).map_err(|_|Error::Storage)?;seq+=1;
  }
  if total!=bytes||format!("{:x}",hash.finalize())!=sha256{return Err(Error::Invalid)}
  cancelled(cancel)?;tmp.as_file().sync_all().map_err(|_|Error::Storage)?;
  tmp.persist_noclobber(dest).map_err(|_|Error::Storage)?;
  Ok(AssetMeta{id,kind,epsg,bytes,sha256})
 }
 pub fn cad_versions(&self)->Result<Vec<CadVersion>>{
  let db=self.db.lock().map_err(lock_err)?;
  let mut q=db.prepare("SELECT asset,parent,parent_sha FROM cad_version ORDER BY asset LIMIT 33")?;
  let mut rows=q.query([])?;let mut out=Vec::new();
  while let Some(r)=rows.next()?{out.push(CadVersion{asset:Uuid::parse_str(&r.get::<_,String>(0)?).map_err(|_|Error::Invalid)?,parent:Uuid::parse_str(&r.get::<_,String>(1)?).map_err(|_|Error::Invalid)?,parent_sha:r.get(2)?});}
  if out.len()>32{return Err(Error::Limit)}Ok(out)
 }
 pub fn detach_asset(&self,id:Uuid,expected:u64)->Result<u64>{
  let mut db=self.db.lock().map_err(lock_err)?;let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
  if tx.query_row("SELECT EXISTS(SELECT 1 FROM cad_version WHERE parent=?1)",[id.to_string()],|r|r.get::<_,bool>(0))?{return Err(Error::Relation)}
  let n=next(&tx,expected)?;
  if tx.execute("DELETE FROM project_asset WHERE id=?1",[id.to_string()])?!=1{return Err(Error::Invalid)}
  tx.commit()?;Ok(n)
 }
}

pub(crate) fn verify_assets(db:&Connection)->Result<bool>{
 let mut q=db.prepare("SELECT id,kind,epsg,bytes,sha256 FROM project_asset ORDER BY id LIMIT 33")?;
 let mut rows=q.query([])?;let mut count=0;let mut all=0u64;
 while let Some(r)=rows.next()?{
  count+=1;let id:String=r.get(0)?;let kind:String=r.get(1)?;let epsg:Option<u32>=r.get(2)?;let size:u64=r.get(3)?;let digest:String=r.get(4)?;
  all=all.saturating_add(size);
  if count>32||all>TOTAL||size==0||size>size_limit(&kind)||!profile(&kind,epsg)||Uuid::parse_str(&id).ok().is_none_or(|u|u.is_nil()||u.to_string()!=id){return Ok(false)}
  let owner:Option<String>=db.query_row("SELECT owner FROM cad_payload_alias WHERE asset=?1",[&id],|r|r.get(0)).optional()?;
  if let Some(owner)=owner{
   if kind!="cad-native-dxf"||!valid_payload_owner(db,&owner,&kind,size,&digest)?||db.query_row("SELECT EXISTS(SELECT 1 FROM project_asset_chunk WHERE asset=?1)",[&id],|r|r.get::<_,bool>(0))?{return Ok(false)}
   continue // Physical owner is fully hashed in this same verification pass.
  }
  let mut chunks=db.prepare("SELECT seq,data FROM project_asset_chunk WHERE asset=?1 ORDER BY seq")?;
  let mut chunks=chunks.query([id])?;let mut seq=0u32;let mut bytes=0u64;let mut hash=Sha256::new();
  while let Some(c)=chunks.next()?{
   let n:u32=c.get(0)?;let data:Vec<u8>=c.get(1)?;
   if seq!=n||data.is_empty()||data.len()>CHUNK||bytes%CHUNK as u64!=0{return Ok(false)}
   bytes+=data.len()as u64;if bytes>size{return Ok(false)}
   hash.update(&data);seq+=1;
  }
  if bytes!=size||format!("{:x}",hash.finalize())!=digest{return Ok(false)}
 }
 let mut q=db.prepare("SELECT c.asset,c.parent,c.parent_sha,a.kind,p.kind,p.sha256,a.sha256 FROM cad_version c JOIN project_asset a ON a.id=c.asset JOIN project_asset p ON p.id=c.parent")?;
 let mut rows=q.query([])?;let mut parents=std::collections::HashMap::new();
 while let Some(r)=rows.next()?{
  let a:String=r.get(0)?;let p:String=r.get(1)?;let sha:String=r.get(2)?;let k:String=r.get(3)?;let pk:String=r.get(4)?;let ps:String=r.get(5)?;let own:String=r.get(6)?;
  if !native_cad(&k)||k!=pk||sha!=ps||own==ps||a==p||parents.insert(a,p).is_some(){return Ok(false)}
 }
 let mut q=db.prepare("SELECT commands_json FROM cad_command_receipt")?;let mut rows=q.query([])?;
 while let Some(r)=rows.next()?{let raw:String=r.get(0)?;if raw.len()>32768||!serde_json::from_str(&raw).ok().is_some_and(|v|valid_commands(&v)){return Ok(false)}}
 for id in parents.keys(){let mut seen=HashSet::new();let mut at=id;while let Some(parent)=parents.get(at){if !seen.insert(at)||seen.len()>32{return Ok(false)}at=parent;}}
 Ok(true)
}
