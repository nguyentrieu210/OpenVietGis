//! Separate encrypted transaction domain. No automatic retry on ambiguous receipts.
use super::{Scope,Error,hash,rev,feature_id,lease::{Action,Lease,Clock},sync::{Bootstrap,Delta,Commit,Receipt,HistoricalFence}};
use rusqlite::{Connection,params,OptionalExtension,TransactionBehavior};
use zeroize::Zeroizing;
use std::path::Path;
use uuid::Uuid;
const MAX:usize=16*1024*1024;
/// Small protected UI checkpoint, independent from server features/outbox.
pub const WORKBENCH_MAX:usize=48*1024;
const MAX_SAFE_REV:u64=(1u64<<53)-1;
pub struct WorkbenchRecord {pub revision:u64,pub body:Vec<u8>,pub has_form:bool}
pub struct RecoveryDraftRecord {pub revision:u64,pub draft:Option<(String,Vec<u8>)>}

pub struct Store{db:Option<Connection>,scope:Scope,lease:Lease,locked:bool}
impl Store{
 pub fn open(path:&Path,key:Zeroizing<[u8;32]>,scope:Scope,lease:Lease,clock:&Clock)->Result<Self,Error>{
  lease.check(clock,&scope,lease.claims().permission_epoch,Action::Read)?;
  if !path.is_absolute()||key.iter().all(|b|*b==0)||std::fs::symlink_metadata(path).is_ok_and(|m|!m.file_type().is_file()){return Err(Error::Invalid);}
  let mut db=encrypted_connection(path,&key,rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE|rusqlite::OpenFlags::SQLITE_OPEN_CREATE)?;
  let count:i64=db.query_row("SELECT count(*) FROM sqlite_master WHERE type='table'",[],|r|r.get(0)).map_err(|_|Error::Locked)?;
  if count==0{
   let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
   tx.execute_batch("CREATE TABLE meta(id INTEGER PRIMARY KEY CHECK(id=1),scope BLOB NOT NULL,epoch INTEGER NOT NULL,cursor INTEGER NOT NULL,package_digest TEXT NOT NULL,ready INTEGER NOT NULL); CREATE TABLE layers(layer TEXT PRIMARY KEY,source TEXT NOT NULL,content TEXT NOT NULL,schema TEXT NOT NULL); CREATE TABLE features(layer TEXT NOT NULL REFERENCES layers(layer),id TEXT NOT NULL,body BLOB NOT NULL,PRIMARY KEY(layer,id)); CREATE TABLE outbox(id TEXT PRIMARY KEY,source TEXT NOT NULL,payload BLOB NOT NULL,digest BLOB NOT NULL,state TEXT NOT NULL,receipt BLOB); CREATE TABLE delta_pages(start INTEGER PRIMARY KEY,end INTEGER NOT NULL,digest BLOB NOT NULL);")?;
   tx.execute("INSERT INTO meta VALUES(1,?1,?2,0,?3,0)",params![scope.digest()?.as_slice(),lease.claims().permission_epoch,lease.claims().package_digest])?;tx.commit()?;
  }
  let (stored,epoch,digest):(Vec<u8>,i64,String)=db.query_row("SELECT scope,epoch,package_digest FROM meta WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
  if stored!=scope.digest()?||epoch!=lease.claims().permission_epoch{return Err(Error::Scope);}
  // Migrate only after authenticated SQLCipher scope/epoch validation.
  ensure_recovery_tables(&db)?;
  let dirty:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM workbench_state WHERE has_form=1) OR EXISTS(SELECT 1 FROM recovery_draft WHERE old_id IS NOT NULL) OR EXISTS(SELECT 1 FROM recovery_outbox WHERE state NOT IN ('acknowledged','discarded','superseded'))",[],|r|r.get(0))?;
  if dirty&&!lease.claims().can_edit{return Err(Error::Conflict);}
  if digest!=lease.claims().package_digest{
   // A fresh signed read-only package may replace the same scoped cache.
   // Invalidate the old view before staging; never erase an unsent intent.
   let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
   let pending:i64=tx.query_row("SELECT count(*) FROM outbox WHERE state NOT IN ('acknowledged','discarded','superseded')",[],|r|r.get(0))?;
   if pending!=0&&!lease.claims().can_edit{return Err(Error::Conflict);}
   tx.execute("UPDATE meta SET package_digest=?1,ready=0 WHERE id=1",[&lease.claims().package_digest])?;
   tx.commit()?;
  }
  db.pragma_update(None,"journal_mode","WAL")?;db.pragma_update(None,"synchronous","FULL")?;
  db.pragma_update(None,"max_page_count",131072)?;
  db.execute("UPDATE outbox SET state='unknown' WHERE state='sending'",[])?;
  Ok(Self{db:Some(db),scope,lease,locked:false})
 }
 fn guard(&mut self,clock:&Clock,action:Action)->Result<(),Error>{
  if self.locked{return Err(Error::Locked);}
  if self.lease.check(clock,&self.scope,self.lease.claims().permission_epoch,action).is_err(){self.revoke();return Err(Error::Locked);}Ok(())
 }
 /// Edit plus, per operation actually present, Create and Delete (allow_deletes counts as Delete). A lease that lacks a
 /// claim fails exactly like a missing edit claim: the store is revoked.
 fn guard_commit(&mut self,clock:&Clock,commit:&Commit)->Result<(),Error>{
  self.guard(clock,Action::Edit)?;
  let has=|kind:&str|commit.operations.iter().any(|o|o["op_type"]==kind);
  if has("create"){self.guard(clock,Action::Create)?;}
  if has("delete")||commit.allow_deletes{self.guard(clock,Action::Delete)?;}
  Ok(())
 }
 pub fn lock(mut self)->Result<(),Error>{self.locked=true;match self.db.take(){Some(db)=>db.close().map_err(|(_,e)|Error::Db(e)),None=>Ok(())}}
 /// Candidate signed snapshot payload, exact bytes hash bound by verified lease.
 /// Complete bounded package only; partial pages never become ready.
 pub fn install_snapshot(&mut self,clock:&Clock,bytes:&[u8])->Result<(),Error>{
  self.guard(clock,Action::Read)?;if bytes.len()>MAX{return Err(Error::Limit);}
  let hex=hash(bytes).iter().map(|b|format!("{b:02x}")).collect::<String>();
  if hex!=self.lease.claims().package_digest{return Err(Error::Locked);}
  let pages:Vec<Bootstrap>=serde_json::from_slice(bytes).map_err(|_|Error::Invalid)?;
  if pages.is_empty()||pages.len()>128{return Err(Error::Invalid);}
  let cursor=pages[0].cursor;let epoch=self.lease.claims().permission_epoch;
  let tx=self.db.as_mut().ok_or(Error::Locked)?.transaction_with_behavior(TransactionBehavior::Immediate)?;
  let (ready,old_cursor):(bool,i64)=tx.query_row("SELECT ready,cursor FROM meta WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?)))?;
  if cursor<old_cursor||ready&&old_cursor!=cursor{return Err(Error::Conflict);}
  let pending:i64=tx.query_row("SELECT count(*) FROM outbox WHERE state NOT IN ('acknowledged','discarded','superseded')",[],|r|r.get(0))?;
  if pending!=0&&!self.lease.claims().can_edit{return Err(Error::Conflict);}
  tx.execute_batch("DELETE FROM features; DELETE FROM layers; DELETE FROM delta_pages;")?;
  for p in pages{
   if p.has_more||p.next_offset.is_some()||!p.cacheable||p.cursor!=cursor||cursor<0||p.permission_epoch!=epoch||!rev(&p.content_revision)||!rev(&p.schema_revision)||p.layer_id.is_nil()||p.source_id.is_nil()||p.features.len()>5000{return Err(Error::Invalid);}
   let l=p.layer_id.to_string();tx.execute("INSERT INTO layers VALUES(?1,?2,?3,?4)",params![l,p.source_id.to_string(),p.content_revision,p.schema_revision])?;
   for f in p.features{if !f.valid(){return Err(Error::Invalid);}tx.execute("INSERT INTO features VALUES(?1,?2,?3)",params![l,f.feature_id,serde_json::to_vec(&f).map_err(|_|Error::Invalid)?])?;}
  }
  // Preserve every unresolved intent. A new signed snapshot may invalidate
  // its base revision, but cannot turn unknown/sending into a retry.
  tx.execute("UPDATE outbox SET state='conflict' WHERE state='queued' AND NOT EXISTS(SELECT 1 FROM layers l WHERE l.source=outbox.source AND l.content=json_extract(CAST(outbox.payload AS TEXT),'$.base_content_revision') AND l.schema=json_extract(CAST(outbox.payload AS TEXT),'$.base_schema_revision'))",[])?;
  tx.execute("UPDATE meta SET cursor=?1,ready=1 WHERE id=1",[cursor])?;tx.commit()?;Ok(())
 }
 pub fn feature(&mut self,clock:&Clock,layer:Uuid,id:&str)->Result<Option<super::sync::Feature>,Error>{
  self.guard(clock,Action::Read)?;if !feature_id(id){return Err(Error::Invalid);}
  let b:Option<Vec<u8>>=self.db.as_ref().ok_or(Error::Locked)?.query_row("SELECT body FROM features WHERE layer=?1 AND id=?2 AND EXISTS(SELECT 1 FROM meta WHERE ready=1)",params![layer.to_string(),id],|r|r.get(0)).optional()?;
  b.map(|b|serde_json::from_slice(&b).map_err(|_|Error::Invalid)).transpose()
 }
 /// Pins from the authenticated local snapshot, never from online UI metadata.
 pub fn layer_pins(&mut self,clock:&Clock,layer:Uuid)->Result<serde_json::Value,Error>{
  self.guard(clock,Action::Read)?;
  let db=self.db.as_ref().ok_or(Error::Locked)?;
  let (source,content,schema):(String,String,String)=db.query_row("SELECT source,content,schema FROM layers WHERE layer=?1 AND EXISTS(SELECT 1 FROM meta WHERE id=1 AND ready=1)",[layer.to_string()],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?.ok_or(Error::Reset)?;
  if Uuid::parse_str(&source).is_err()||!rev(&content)||!rev(&schema){return Err(Error::Invalid);}
  Ok(serde_json::json!({"source_id":source,"content_revision":content,"schema_revision":schema}))
 }
 /// Sources of the installed snapshot, so a host never takes a selection from its renderer. Sorted, at most 128.
 pub fn cached_sources(&mut self,clock:&Clock)->Result<Vec<Uuid>,Error>{
  self.guard(clock,Action::Read)?;
  let db=self.db.as_ref().ok_or(Error::Locked)?;
  let mut stmt=db.prepare("SELECT DISTINCT source FROM layers WHERE EXISTS(SELECT 1 FROM meta WHERE id=1 AND ready=1) ORDER BY source LIMIT 129")?;
  let rows=stmt.query_map([],|r|r.get::<_,String>(0))?;
  let mut out=Vec::new();
  for row in rows{out.push(Uuid::parse_str(&row?).map_err(|_|Error::Invalid)?);}
  if out.is_empty(){return Err(Error::Reset);}
  if out.len()>128{return Err(Error::Limit);}
  Ok(out)
 }
 pub fn feature_page(&mut self,clock:&Clock,layer:Uuid,after:Option<&str>,limit:usize)->Result<Vec<super::sync::Feature>,Error>{
  self.guard(clock,Action::Read)?;
  if layer.is_nil()||!(1..=50).contains(&limit)||after.is_some_and(|s|!feature_id(s)){return Err(Error::Invalid);}
  let db=self.db.as_ref().ok_or(Error::Locked)?;
  let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM layers WHERE layer=?1 AND EXISTS(SELECT 1 FROM meta WHERE ready=1))",[layer.to_string()],|r|r.get(0))?;
  if !exists{return Err(Error::Scope);}
  let mut stmt=db.prepare("SELECT body FROM features WHERE layer=?1 AND (?2 IS NULL OR id>?2) ORDER BY id LIMIT ?3")?;
  let rows=stmt.query_map(params![layer.to_string(),after,limit as i64],|r|r.get::<_,Vec<u8>>(0))?;
  let mut output=Vec::new();let mut bytes=0usize;
  for row in rows{let raw=row?;bytes+=raw.len();if bytes>4*1024*1024{return Err(Error::Limit);}
   let value:super::sync::Feature=serde_json::from_slice(&raw).map_err(|_|Error::Invalid)?;if !value.valid(){return Err(Error::Invalid);}output.push(value);}
  Ok(output)
 }
 pub fn cursor(&mut self,clock:&Clock)->Result<i64,Error>{self.guard(clock,Action::Read)?;Ok(self.db.as_ref().ok_or(Error::Locked)?.query_row("SELECT cursor FROM meta WHERE id=1 AND ready=1",[],|r|r.get(0)).map_err(|_|Error::Reset)?)}
 pub fn apply_delta(&mut self,clock:&Clock,start:i64,bytes:&[u8])->Result<(),Error>{
  self.guard(clock,Action::Read)?;if bytes.len()>MAX{return Err(Error::Limit);}
  let d:Delta=serde_json::from_slice(bytes).map_err(|_|Error::Invalid)?;
  if d.reset_required||d.permission_epoch!=self.lease.claims().permission_epoch{self.revoke();return Err(Error::Reset);}
  if start<0||d.next_cursor<start||d.changes.len()>500||d.has_more&&d.next_cursor==start{return Err(Error::Invalid);}
  let current=self.cursor(clock)?;
  let tx=self.db.as_mut().ok_or(Error::Locked)?.transaction_with_behavior(TransactionBehavior::Immediate)?;
  if current!=start{
   let old:Option<(i64,Vec<u8>)>=tx.query_row("SELECT end,digest FROM delta_pages WHERE start=?1",[start],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
   if old.is_some_and(|(end,h)|end==d.next_cursor&&h==hash(bytes)&&end<=current){return Ok(());}return Err(Error::Reset);
  }
  let mut previous=start;let mut seen=std::collections::HashSet::new();let mut count=0;
  for c in d.changes{
   if c.cursor<previous||c.cursor<=start||c.cursor>d.next_cursor||!rev(&c.content_revision)||!seen.insert((c.cursor,c.layer_id)){return Err(Error::Invalid);}previous=c.cursor;
   let layer=c.layer_id.to_string();let source=c.source_id.to_string();
   let pinned:Option<(String,String)>=tx.query_row("SELECT source,content FROM layers WHERE layer=?1",[&layer],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
   // The server streams every project source. A layer outside this signed snapshot is not ours to track, unless
   // its source feeds a pinned layer (queued intents there would keep a stale base): that, or a pinned layer that
   // moved to another source, still requires a reset.
   let reset=match &pinned{
    Some((pinned_source,_))=>*pinned_source!=source,
    None=>tx.query_row("SELECT EXISTS(SELECT 1 FROM layers WHERE source=?1)",[&source],|r|r.get::<_,bool>(0))?,
   };
   if reset{return Err(Error::Reset);}
   // Bounded and validated even when skipped: a page is accepted whole or not at all.
   count+=c.upserts.len()+c.removals.len();if count>5000{return Err(Error::Limit);}
   let mut ids=std::collections::HashSet::new();
   for f in &c.upserts{if !f.valid()||!ids.insert(f.feature_id.clone()){return Err(Error::Invalid);}}
   for id in &c.removals{if !feature_id(id)||!ids.insert(id.clone()){return Err(Error::Invalid);}}
   let Some((_,old))=pinned else{continue};
   for f in c.upserts{tx.execute("INSERT INTO features VALUES(?1,?2,?3) ON CONFLICT(layer,id) DO UPDATE SET body=excluded.body",params![layer,f.feature_id,serde_json::to_vec(&f).map_err(|_|Error::Invalid)?])?;}
   for id in c.removals{tx.execute("DELETE FROM features WHERE layer=?1 AND id=?2",params![layer,id])?;}
   // Ours only if this group is exactly one changeset that we hold an accepted receipt for, written on the
   // revision we had pinned. Anything else (coalesced, missing ID, unreceipted) is treated as foreign.
   let own=c.coalesced_changesets==Some(1)&&match c.changeset_id{
    Some(id)=>tx.query_row("SELECT EXISTS(SELECT 1 FROM outbox WHERE source=?1 AND state='acknowledged' AND json_extract(CAST(receipt AS TEXT),'$.changeset_id')=?2 AND json_extract(CAST(receipt AS TEXT),'$.resulting_content_revision')=?3 AND json_extract(CAST(payload AS TEXT),'$.base_content_revision')=?4)",params![source,id.to_string(),c.content_revision,old],|r|r.get(0))?,
    None=>false,
   };
   tx.execute("UPDATE layers SET content=?1 WHERE layer=?2",params![c.content_revision,layer])?;
   if own{rebase_queue(&tx,&source,&old,&c.content_revision)?;}
   else{tx.execute("UPDATE outbox SET state='conflict' WHERE source=?1 AND state='queued'",[&source])?;}
  }
  if d.next_cursor>start{tx.execute("INSERT INTO delta_pages VALUES(?1,?2,?3)",params![start,d.next_cursor,hash(bytes).as_slice()])?;}
  tx.execute("UPDATE meta SET cursor=?1 WHERE id=1",[d.next_cursor])?;tx.commit()?;Ok(())
 }
 pub fn edit_allowed(&mut self,clock:&Clock)->Result<bool,Error>{self.guard(clock,Action::Read)?;Ok(self.lease.claims().can_edit)}
 pub fn lease_remaining_ms(&mut self,clock:&Clock)->Result<u64,Error>{
  self.guard(clock,Action::Read)?;
  self.lease.remaining_ms(clock,&self.scope,self.lease.claims().permission_epoch)
 }

 pub fn inspect_intent(&mut self,clock:&Clock,id:&str)->Result<serde_json::Value,Error>{
  self.guard(clock,Action::Read)?;
  let (payload,state):(Vec<u8>,String)=self.db.as_ref().ok_or(Error::Locked)?.query_row("SELECT payload,state FROM outbox WHERE id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?)))?;
  if payload.len()>65536{return Err(Error::Limit);}
  let commit:Commit=serde_json::from_slice(&payload).map_err(|_|Error::Invalid)?;
  Ok(serde_json::json!({"intent":commit,"state":state}))
 }
 /// After fresh signed authority for the SAME principal, atomically move
 /// the live cache to the new session and preserve old immutable operations.
 /// The previous scope comes from authenticated native escrow, never IPC.
 /// Idempotence handles a crash between publishing the new recovery record
 /// and the DB transaction. No historical operation can become queued again.
 pub fn recover_session(path:&Path,key:Zeroizing<[u8;32]>,previous:&Scope,next:&Scope,lease:&Lease,clock:&Clock,bytes:&[u8])->Result<(),Error>{
  Self::recovery_transaction(path,&key,previous,next,lease,clock,bytes,true)
 }
 pub fn check_recovery(path:&Path,key:&[u8;32],previous:&Scope,next:&Scope,lease:&Lease,clock:&Clock,bytes:&[u8])->Result<(),Error>{
  Self::recovery_transaction(path,key,previous,next,lease,clock,bytes,false)
 }
 pub fn recovery_database_scope(path:&Path,key:&[u8;32],current:&Scope,previous:Option<&Scope>)->Result<Scope,Error>{
  let db=encrypted_connection(path,key,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
  let stored:Vec<u8>=db.query_row("SELECT scope FROM meta WHERE id=1",[],|r|r.get(0))?;
  if stored==current.digest()?{return Ok(current.clone())}
  if let Some(old)=previous{if same_recovery_owner(old,current)&&stored==old.digest()?{return Ok(old.clone())}}
  Err(Error::Scope)
 }
 fn recovery_transaction(path:&Path,key:&[u8;32],previous:&Scope,next:&Scope,lease:&Lease,clock:&Clock,bytes:&[u8],commit:bool)->Result<(),Error>{
  previous.validate()?;next.validate()?;
  if !same_recovery_owner(previous,next)||previous.session==next.session{return Err(Error::Scope);}
  lease.check(clock,next,lease.claims().permission_epoch,Action::Read)?;
  if !path.is_absolute()||!path.is_file()||key.iter().all(|v|*v==0){return Err(Error::Invalid);}
  if bytes.len()>MAX||hash(bytes).iter().map(|v|format!("{v:02x}")).collect::<String>()!=lease.claims().package_digest{return Err(Error::Locked);}
  let pages:Vec<Bootstrap>=serde_json::from_slice(bytes).map_err(|_|Error::Invalid)?;
  if pages.is_empty()||pages.len()>8||pages.iter().map(|p|p.features.len()).sum::<usize>()>5000{return Err(Error::Invalid);}
  let epoch=lease.claims().permission_epoch;let cursor=pages[0].cursor;
  let mut pins=std::collections::BTreeMap::new();
  for p in &pages{
   if p.has_more||p.next_offset.is_some()||!p.cacheable||p.cursor!=cursor||cursor<0||p.permission_epoch!=epoch||!rev(&p.content_revision)||!rev(&p.schema_revision)||p.layer_id.is_nil()||p.source_id.is_nil()||p.features.iter().any(|f|!f.valid())||pins.insert(p.layer_id.to_string(),p.source_id.to_string()).is_some(){return Err(Error::Invalid);}
  }
  let mut db=encrypted_connection(path,key,rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
  db.pragma_update(None,"journal_mode","WAL")?;db.pragma_update(None,"synchronous","FULL")?;db.pragma_update(None,"max_page_count",131072)?;
  let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
  let (stored,old_epoch,old_cursor,old_digest,ready):(Vec<u8>,i64,i64,String,bool)=tx.query_row("SELECT scope,epoch,cursor,package_digest,ready FROM meta WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))?;
  if stored==next.digest()?{
   // Already committed. Never reinstall/re-anchor the original bootstrap or
   // roll back newer deltas/operations after a normal process restart.
   if old_epoch!=epoch||old_digest!=lease.claims().package_digest||!ready{return Err(Error::Scope);}
   return Ok(());
  }
  // A changed permission epoch requires a separately reviewed recovery policy.
  if stored!=previous.digest()?||old_epoch!=epoch||!ready||cursor<old_cursor{return Err(Error::Scope);}
  let old_pins={
   let mut stmt=tx.prepare("SELECT layer,source FROM layers ORDER BY layer")?;
   let rows=stmt.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?;
   rows.collect::<Result<std::collections::BTreeMap<_,_>,_>>()?
  };
  if old_pins!=pins{return Err(Error::Scope);}
  ensure_recovery_tables(&tx)?;
  let protected:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM workbench_state WHERE has_form=1) OR EXISTS(SELECT 1 FROM recovery_draft WHERE old_id IS NOT NULL) OR EXISTS(SELECT 1 FROM outbox WHERE state NOT IN ('acknowledged','discarded','superseded')) OR EXISTS(SELECT 1 FROM recovery_outbox WHERE state NOT IN ('acknowledged','discarded','superseded'))",[],|r|r.get(0))?;
  if protected&&!lease.claims().can_edit{return Err(Error::Conflict);}
  // Validate original operation bytes before copying. Bound the accumulated
  // archive instead of deleting unresolved rows to make space.
  let total:i64=tx.query_row("SELECT (SELECT count(*) FROM outbox)+(SELECT count(*) FROM recovery_outbox)",[],|r|r.get(0))?;
  if total>10000{return Err(Error::Limit);}
  {
   let mut stmt=tx.prepare("SELECT id,source,payload,digest,state FROM outbox")?;
   let mut rows=stmt.query([])?;
   while let Some(row)=rows.next()?{
    let id:String=row.get(0)?;let source:String=row.get(1)?;let payload:Vec<u8>=row.get(2)?;let digest:Vec<u8>=row.get(3)?;let state:String=row.get(4)?;
    let commit:Commit=serde_json::from_slice(&payload).map_err(|_|Error::Invalid)?;
    commit.validate()?;
    let prefix=format!("desktop-{}-",previous.session);
    let suffix=id.strip_prefix(&prefix).and_then(|s|Uuid::parse_str(s).ok()).filter(|v|!v.is_nil());
    if suffix.is_none()||commit.allow_deletes||commit.operations.len()>16||commit.session_id!=previous.session||commit.operation_id!=id||commit.source_id.to_string()!=source||!pins.values().any(|v|v==&source)||digest!=hash(&payload)||payload.len()>65536||!matches!(state.as_str(),"queued"|"sending"|"unknown"|"conflict"|"acknowledged"|"discarded"|"superseded"){return Err(Error::Scope);}
   }
  }
  tx.execute("INSERT INTO recovery_outbox(id,session,source,payload,digest,state,receipt) SELECT id,?1,source,payload,digest,CASE WHEN state='sending' THEN 'unknown' ELSE state END,receipt FROM outbox",[previous.session.to_string()])?;
  tx.execute_batch("DELETE FROM outbox; DELETE FROM features; DELETE FROM layers; DELETE FROM delta_pages;")?;
  for p in pages{
   let layer=p.layer_id.to_string();tx.execute("INSERT INTO layers VALUES(?1,?2,?3,?4)",params![layer,p.source_id.to_string(),p.content_revision,p.schema_revision])?;
   for f in p.features{tx.execute("INSERT INTO features VALUES(?1,?2,?3)",params![layer,f.feature_id,serde_json::to_vec(&f).map_err(|_|Error::Invalid)?])?;}
  }
  tx.execute("UPDATE meta SET scope=?1,epoch=?2,cursor=?3,package_digest=?4,ready=1 WHERE id=1",params![next.digest()?.as_slice(),epoch,cursor,&lease.claims().package_digest])?;
  if commit{tx.commit()?}else{tx.rollback()?}Ok(())
 }
 pub fn recovery_count(&mut self,clock:&Clock)->Result<u64,Error>{
  self.guard(clock,Action::Read)?;
  let count:i64=self.db.as_ref().ok_or(Error::Locked)?.query_row("SELECT count(*) FROM recovery_outbox",[],|r|r.get(0))?;
  u64::try_from(count).map_err(|_|Error::Invalid)
 }
 pub fn recovery_page(&mut self,clock:&Clock,after:Option<&str>,limit:usize)->Result<Vec<serde_json::Value>,Error>{
  self.guard(clock,Action::Read)?;
  if !(1..=100).contains(&limit)||after.is_some_and(|s|s.is_empty()||s.len()>128){return Err(Error::Invalid);}
  let db=self.db.as_ref().ok_or(Error::Locked)?;
  let mut stmt=db.prepare("SELECT id,session,source,state FROM recovery_outbox WHERE (?1 IS NULL OR id>?1) AND EXISTS(SELECT 1 FROM layers WHERE source=recovery_outbox.source) AND EXISTS(SELECT 1 FROM meta WHERE ready=1) ORDER BY id LIMIT ?2")?;
  let rows=stmt.query_map(params![after,limit as i64],|r|Ok(serde_json::json!({"operation_id":r.get::<_,String>(0)?,"session":r.get::<_,String>(1)?,"source_id":r.get::<_,String>(2)?,"state":r.get::<_,String>(3)?})))?;
  Ok(rows.collect::<Result<Vec<_>,_>>()?)
 }
 pub fn recovery_inspect(&mut self,clock:&Clock,id:&str)->Result<serde_json::Value,Error>{
  self.guard(clock,Action::Read)?;
  if id.is_empty()||id.len()>128{return Err(Error::Invalid);}
  let db=self.db.as_ref().ok_or(Error::Locked)?;
  let (session,source,len,state):(String,String,i64,String)=db.query_row("SELECT session,source,length(payload),state FROM recovery_outbox WHERE id=?1 AND EXISTS(SELECT 1 FROM layers WHERE source=recovery_outbox.source) AND EXISTS(SELECT 1 FROM meta WHERE ready=1)",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?.ok_or(Error::Scope)?;
  if !(1..=65536).contains(&len){return Err(Error::Limit);}
  let (body,digest):(Vec<u8>,Vec<u8>)=db.query_row("SELECT payload,digest FROM recovery_outbox WHERE id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?)))?;
  let commit:Commit=serde_json::from_slice(&body).map_err(|_|Error::Invalid)?;
  commit.validate()?;
  if digest!=hash(&body)||commit.session_id.to_string()!=session||commit.source_id.to_string()!=source||commit.operation_id!=id{return Err(Error::Scope);}
  Ok(serde_json::json!({"intent":commit,"state":state}))
 }
 /// Read exact archived request bytes for a read-only receipt comparison.
 /// An accepted receipt is the only way to clear historical uncertainty.
 pub fn historical_request(&mut self,clock:&Clock,id:&str)->Result<Vec<u8>,Error>{
  let value=self.recovery_inspect(clock,id)?;
  if !matches!(value["state"].as_str(),Some("unknown"|"acknowledged"|"queued"|"conflict"|"not_applied")){return Err(Error::Conflict);}
  let db=self.db.as_ref().ok_or(Error::Locked)?;
  Ok(db.query_row("SELECT payload FROM recovery_outbox WHERE id=?1",[id],|r|r.get(0))?)
 }
 pub fn historical_receipt(&mut self,clock:&Clock,r:&Receipt)->Result<(),Error>{
  self.guard(clock,Action::Read)?;
  if r.status!="accepted"||!rev(&r.resulting_content_revision)||r.event_cursor<0||r.changeset_id.is_nil(){return Err(Error::Invalid);}
  let checked=self.recovery_inspect(clock,&r.operation_id)?;
  let request:Commit=serde_json::from_value(checked["intent"].clone()).map_err(|_|Error::Invalid)?;
  if request.session_id==self.scope.session||request.source_id!=r.source_id||request.operations.len()!=r.operation_count as usize{return Err(Error::Conflict);}
  let tx=self.db.as_mut().ok_or(Error::Locked)?.transaction_with_behavior(TransactionBehavior::Immediate)?;
  let (state,old):(String,Option<Vec<u8>>)=tx.query_row("SELECT state,receipt FROM recovery_outbox WHERE id=?1",[&r.operation_id],|row|Ok((row.get(0)?,row.get(1)?)))?;
  let body=serde_json::to_vec(r).map_err(|_|Error::Invalid)?;
  if state=="acknowledged"{return if old==Some(body){Ok(())}else{Err(Error::Conflict)};}
  if !matches!(state.as_str(),"unknown"|"queued"|"conflict"){return Err(Error::Conflict);}
  tx.execute("UPDATE recovery_outbox SET state='acknowledged',receipt=?1 WHERE id=?2",params![body,r.operation_id])?;
  // Do not advance the active cursor or replace current feature geometry.
  tx.commit()?;Ok(())
 }

 /// Store only a terminal non-execution proof obtained by the native
 /// authenticated transport. The local digest binds this proof to immutable
 /// archived bytes; no missing receipt or renderer flag may create one.
 pub fn historical_fence(&mut self,clock:&Clock,proof:&HistoricalFence)->Result<(),Error>{
  self.guard(clock,Action::Edit)?;
  let old=self.recovery_inspect(clock,&proof.operation_id)?;
  let request:Commit=serde_json::from_value(old["intent"].clone()).map_err(|_|Error::Invalid)?;
  if proof.status!="not_applied"||proof.previous_session!=request.session_id||
    proof.previous_session==self.scope.session||proof.source_id!=request.source_id||
    proof.permission_epoch!=self.lease.claims().permission_epoch||!rev(&proof.request_sha256){return Err(Error::Conflict);}
  let body=serde_json::to_vec(proof).map_err(|_|Error::Invalid)?;
  let tx=self.db.as_mut().ok_or(Error::Locked)?.transaction_with_behavior(TransactionBehavior::Immediate)?;
  let (state,digest):(String,Vec<u8>)=tx.query_row("SELECT state,digest FROM recovery_outbox WHERE id=?1",[&proof.operation_id],|r|Ok((r.get(0)?,r.get(1)?)))?;
  if state=="not_applied"{
   let saved:Option<(Vec<u8>,Vec<u8>)>=tx.query_row("SELECT request_digest,proof FROM recovery_fences WHERE old_id=?1",[&proof.operation_id],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
   return if saved==Some((digest,body)){Ok(())}else{Err(Error::Conflict)};
  }
  if !matches!(state.as_str(),"unknown"|"queued"|"conflict"){return Err(Error::Conflict);}
  tx.execute("INSERT INTO recovery_fences(old_id,request_digest,original_state,proof) VALUES(?1,?2,?3,?4)",params![proof.operation_id,digest,state,body])?;
  tx.execute("UPDATE recovery_outbox SET state='not_applied' WHERE id=?1",[&proof.operation_id])?;
  tx.commit()?;Ok(())
 }
 /// A tombstone retains the monotonically increasing revision after
 /// clearing a draft. A stale IPC save cannot recreate the old editor.
 pub fn recovery_draft(&mut self,clock:&Clock)->Result<RecoveryDraftRecord,Error>{
  self.guard(clock,Action::Read)?;
  let db=self.db.as_ref().ok_or(Error::Locked)?;
  let record=read_recovery_draft(db)?;
  if record.draft.is_some()&&!self.lease.claims().can_edit{return Err(Error::Conflict);}
  Ok(record)
 }
 pub fn save_recovery_draft(&mut self,clock:&Clock,expected:u64,old_id:&str,body:&[u8])->Result<u64,Error>{
  self.guard(clock,Action::Edit)?;
  let tx=self.db.as_mut().ok_or(Error::Locked)?.transaction_with_behavior(TransactionBehavior::Immediate)?;
  let record=read_recovery_draft(&tx)?;
  if record.revision!=expected||record.draft.as_ref().is_some_and(|(id,_)|id!=old_id){return Err(Error::Conflict);}
  if body.is_empty()||body.len()>WORKBENCH_MAX{return Err(Error::Limit);}
  let allowed:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM recovery_outbox o JOIN recovery_fences f ON o.id=f.old_id WHERE o.id=?1 AND o.state='not_applied' AND o.digest=f.request_digest AND EXISTS(SELECT 1 FROM layers WHERE source=o.source))",[old_id],|r|r.get(0))?;
  if !allowed{return Err(Error::Conflict);}
  let revision=write_recovery_draft(&tx,expected,Some((old_id,body)))?;
  tx.commit()?;Ok(revision)
 }
 pub fn discard_recovery_draft(&mut self,clock:&Clock,expected:u64)->Result<u64,Error>{
  self.guard(clock,Action::Edit)?;
  let tx=self.db.as_mut().ok_or(Error::Locked)?.transaction_with_behavior(TransactionBehavior::Immediate)?;
  let record=read_recovery_draft(&tx)?;
  if record.revision!=expected||record.draft.is_none(){return Err(Error::Conflict);}
  let revision=write_recovery_draft(&tx,expected,None)?;
  tx.commit()?;Ok(revision)
 }
 /// One explicit reviewed replacement, in the current session, linked to
 /// immutable historical provenance. The old bytes are NEVER requeued.
 pub fn replace_historical(&mut self,clock:&Clock,id:&str,replacement:&Commit)->Result<(),Error>{
  self.replace_historical_inner(clock,id,replacement,None).map(|_|())
 }
 pub fn submit_recovery_draft(&mut self,clock:&Clock,id:&str,replacement:&Commit,expected:u64)->Result<u64,Error>{
  self.replace_historical_inner(clock,id,replacement,Some(expected))?.ok_or(Error::Invalid)
 }
 fn replace_historical_inner(&mut self,clock:&Clock,id:&str,replacement:&Commit,draft_revision:Option<u64>)->Result<Option<u64>,Error>{
  self.guard_commit(clock,replacement)?;
  replacement.validate()?;
  let prefix=format!("desktop-{}-",self.scope.session);
  if replacement.session_id!=self.scope.session||replacement.allow_deletes||
   !replacement.operation_id.strip_prefix(&prefix).is_some_and(|s|Uuid::parse_str(s).is_ok_and(|id|!id.is_nil()&&id.to_string()==s))||
   replacement.operations.len()>16||id==replacement.operation_id{return Err(Error::Scope);}
  let body=serde_json::to_vec(replacement).map_err(|_|Error::Invalid)?;
  if body.len()>65536{return Err(Error::Limit);}
  let old=self.recovery_inspect(clock,id)?;
  let original:Commit=serde_json::from_value(old["intent"].clone()).map_err(|_|Error::Invalid)?;
  if original.source_id!=replacement.source_id||original.session_id==self.scope.session||original.operations.len()!=replacement.operations.len(){return Err(Error::Conflict);}
  // Review may change geometry/attributes, not introduce unrelated features
  // or silently convert creation into update/deletion.
  let targets=|c:&Commit|c.operations.iter().map(|op|(op["op_type"].as_str().unwrap_or("").to_owned(),op["feature_id"].as_str().unwrap_or("").to_owned())).collect::<std::collections::BTreeSet<_>>();
  if targets(&original)!=targets(replacement)||targets(replacement).len()!=replacement.operations.len(){return Err(Error::Conflict);}
  let tx=self.db.as_mut().ok_or(Error::Locked)?.transaction_with_behavior(TransactionBehavior::Immediate)?;
  let draft=read_recovery_draft(&tx)?;
  if let Some(expected)=draft_revision{
   if draft.revision!=expected||draft.draft.as_ref().is_none_or(|(old,_)|old!=id){return Err(Error::Conflict);}
  }else if draft.draft.as_ref().is_some_and(|(old,_)|old==id){return Err(Error::Conflict);}
  let source=replacement.source_id.to_string();
  let (state,old_digest):(String,Vec<u8>)=tx.query_row("SELECT state,digest FROM recovery_outbox WHERE id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?)))?;
  if state=="superseded"{
   let existing:Option<(String,Vec<u8>)>=tx.query_row("SELECT new_id,replacement_digest FROM recovery_replacements WHERE old_id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
   return if draft_revision.is_none()&&existing==Some((replacement.operation_id.clone(),hash(&body).to_vec())){Ok(None)}else{Err(Error::Conflict)};
  }
  if state!="not_applied"{return Err(Error::Unknown);}
  let fence:Option<(Vec<u8>,Vec<u8>)>=tx.query_row("SELECT request_digest,proof FROM recovery_fences WHERE old_id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
  let (digest,proof)=fence.ok_or(Error::Conflict)?;
  let proof:HistoricalFence=serde_json::from_slice(&proof).map_err(|_|Error::Invalid)?;
  if digest!=old_digest||proof.status!="not_applied"||proof.operation_id!=id||proof.previous_session!=original.session_id||proof.source_id!=original.source_id||proof.permission_epoch!=self.lease.claims().permission_epoch||!rev(&proof.request_sha256){return Err(Error::Conflict);}
  if historical_uncertainty(&tx,&source)?{return Err(Error::Unknown);}
  let blocked:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM outbox WHERE source=?1 AND state IN ('sending','unknown'))",[&source],|r|r.get(0))?;
  if blocked{return Err(Error::Unknown);}
  let valid:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM layers WHERE source=?1 AND content=?2 AND schema=?3 AND EXISTS(SELECT 1 FROM meta WHERE ready=1))",params![source,replacement.base_content_revision,replacement.base_schema_revision],|r|r.get(0))?;
  if !valid{return Err(Error::Conflict);}
  for op in &replacement.operations{
   let present:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM features f JOIN layers l ON f.layer=l.layer WHERE l.source=?1 AND f.id=?2)",params![source,op["feature_id"].as_str().ok_or(Error::Invalid)?],|r|r.get(0))?;
   if present!=(op["op_type"]=="update"){return Err(Error::Conflict);}
  }
  let exists:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM outbox WHERE id=?1) OR EXISTS(SELECT 1 FROM recovery_outbox WHERE id=?1)",[&replacement.operation_id],|r|r.get(0))?;
  if exists{return Err(Error::Conflict);}
  tx.execute("INSERT INTO outbox VALUES(?1,?2,?3,?4,'queued',NULL)",params![replacement.operation_id,source,body,hash(&body).as_slice()])?;
  tx.execute("INSERT INTO recovery_replacements(old_id,new_id,replacement_digest) VALUES(?1,?2,?3)",params![id,replacement.operation_id,hash(&body).as_slice()])?;
  tx.execute("UPDATE recovery_outbox SET state='superseded' WHERE id=?1",[id])?;
  let revision=if let Some(expected)=draft_revision{Some(write_recovery_draft(&tx,expected,None)?)}else{None};
  tx.commit()?;Ok(revision)
 }

 /// Persist view/form data only within the authenticated SQLCipher scope.
 /// No caller-selected table, path, identity, or SQL. Revision 0 means empty.
 pub fn workbench_state(&mut self,clock:&Clock)->Result<Option<WorkbenchRecord>,Error>{
  self.guard(clock,Action::Read)?;
  let db=self.db.as_ref().ok_or(Error::Locked)?;
  let ready:bool=db.query_row("SELECT ready FROM meta WHERE id=1",[],|r|r.get(0))?;
  if !ready{return Err(Error::Reset);}
  let row:Option<(i64,i64,bool)>=db.query_row("SELECT revision,length(body),has_form FROM workbench_state WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
  let Some((revision,len,has_form))=row else{return Ok(None)};
  if revision<=0||revision>MAX_SAFE_REV as i64||len<=0||len as u64>WORKBENCH_MAX as u64{return Err(Error::Invalid);}
  if has_form&&!self.lease.claims().can_edit{return Err(Error::Conflict);}
  let body:Vec<u8>=db.query_row("SELECT body FROM workbench_state WHERE id=1",[],|r|r.get(0))?;
  Ok(Some(WorkbenchRecord{revision:revision as u64,body,has_form}))
 }
 pub fn save_workbench_state(&mut self,clock:&Clock,expected:u64,body:&[u8],has_form:bool)->Result<u64,Error>{
  self.guard(clock,Action::Read)?;
  let can_edit=self.lease.claims().can_edit;
  let tx=self.db.as_mut().ok_or(Error::Locked)?.transaction_with_behavior(TransactionBehavior::Immediate)?;
  let revision=write_workbench(&tx,expected,body,has_form,can_edit)?;
  tx.commit()?;Ok(revision)
 }
 pub fn enqueue(&mut self,clock:&Clock,commit:&Commit)->Result<(),Error>{
  self.guard_commit(clock,commit)?;
  let data=checked_commit(commit,&self.scope)?;
  let tx=self.db.as_mut().ok_or(Error::Locked)?.transaction_with_behavior(TransactionBehavior::Immediate)?;
  enqueue_row(&tx,commit,&data)?;
  tx.commit()?;Ok(())
 }
 /// Queue the exact native-validated form and replace the UI checkpoint in
 /// ONE durable transaction. A stale CAS, conflict or crash cannot erase the
 /// form while leaving its intent absent, or queue a second copy.
 pub fn enqueue_workbench(&mut self,clock:&Clock,commit:&Commit,expected:u64,next:&[u8])->Result<u64,Error>{
  self.guard_commit(clock,commit)?;
  let data=checked_commit(commit,&self.scope)?;
  let tx=self.db.as_mut().ok_or(Error::Locked)?.transaction_with_behavior(TransactionBehavior::Immediate)?;
  if expected==0||expected>=MAX_SAFE_REV{return Err(Error::Conflict);}
  let pending:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM workbench_state WHERE revision=?1 AND has_form=1)",[expected as i64],|r|r.get(0))?;
  if !pending{return Err(Error::Conflict);}
  let exists:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM outbox WHERE id=?1)",[&commit.operation_id],|r|r.get(0))?;
  if exists{return Err(Error::Conflict);}
  let revision=write_workbench(&tx,expected,next,false,true)?;
  enqueue_row(&tx,commit,&data)?;
  tx.commit()?;Ok(revision)
 }
 /// Mark sending before returning bytes. On process death open() changes sending to unknown.
 pub fn begin_send(&mut self,clock:&Clock,id:&str)->Result<Vec<u8>,Error>{
  self.guard(clock,Action::Edit)?;let tx=self.db.as_mut().ok_or(Error::Locked)?.transaction_with_behavior(TransactionBehavior::Immediate)?;
  let data:Vec<u8>=tx.query_row("SELECT payload FROM outbox WHERE id=?1 AND state='queued'",[id],|r|r.get(0)).optional()?.ok_or(Error::Unknown)?;
  let commit:Commit=serde_json::from_slice(&data).map_err(|_|Error::Invalid)?;
  commit.validate()?;
  if commit.session_id!=self.scope.session{return Err(Error::Scope);}
  let source=commit.source_id.to_string();
  if historical_uncertainty(&tx,&source)?{return Err(Error::Unknown);}
  // Only one in-flight or uncertain operation per source. Never send a
  // queued intent against a newer base revision or before cache readiness.
  let blocked:i64=tx.query_row("SELECT count(*) FROM outbox WHERE source=?1 AND state IN ('sending','unknown')", [&source], |r|r.get(0))?;
  if blocked!=0{return Err(Error::Unknown);}
  let current:i64=tx.query_row("SELECT count(*) FROM layers WHERE source=?1 AND content=?2 AND schema=?3 AND EXISTS(SELECT 1 FROM meta WHERE ready=1)",params![source,commit.base_content_revision,commit.base_schema_revision],|r|r.get(0))?;
  if current==0{
   tx.execute("UPDATE outbox SET state='conflict' WHERE id=?1",[id])?;
   tx.commit()?;return Err(Error::Conflict);
  }
  tx.execute("UPDATE outbox SET state='sending' WHERE id=?1",[id])?;tx.commit()?;Ok(data)
 }
 /// Explicit retry of an uncertain intent: the exact stored bytes under the SAME operation ID. The server replays
 /// an identical (operation, digest, actor) commit instead of applying it twice. No local base check: if the first
 /// attempt landed, the replica may already contain it, and only the server can tell.
 pub fn begin_resend(&mut self,clock:&Clock,id:&str)->Result<Vec<u8>,Error>{
  self.guard(clock,Action::Edit)?;let tx=self.db.as_mut().ok_or(Error::Locked)?.transaction_with_behavior(TransactionBehavior::Immediate)?;
  let data:Vec<u8>=tx.query_row("SELECT payload FROM outbox WHERE id=?1 AND state='unknown'",[id],|r|r.get(0)).optional()?.ok_or(Error::Conflict)?;
  let commit:Commit=serde_json::from_slice(&data).map_err(|_|Error::Invalid)?;
  commit.validate()?;
  if commit.session_id!=self.scope.session{return Err(Error::Scope);}
  // Same gates as begin_send, minus the base check: never while history on this source is uncertain or the cache
  // waits for a fresh snapshot. Neither refusal changes the intent's state.
  if historical_uncertainty(&tx,&commit.source_id.to_string())?{return Err(Error::Unknown);}
  let ready:bool=tx.query_row("SELECT ready FROM meta WHERE id=1",[],|r|r.get(0))?;
  if !ready{return Err(Error::Reset);}
  tx.execute("UPDATE outbox SET state='sending' WHERE id=?1",[id])?;tx.commit()?;Ok(data)
 }
 /// Bounded queue status for a conflict-resolution UI. No raw edit body,
 /// geometry, credentials, or receipt contents leave the encrypted store.
 pub fn outbox_status(&mut self,clock:&Clock,after:Option<&str>,limit:usize)->Result<Vec<serde_json::Value>,Error>{
  self.guard(clock,Action::Read)?;
  if !(1..=100).contains(&limit)||after.is_some_and(|v|v.is_empty()||v.len()>128){return Err(Error::Invalid);}
  let db=self.db.as_ref().ok_or(Error::Locked)?;
  let mut stmt=db.prepare("SELECT id,source,state FROM outbox WHERE (?1 IS NULL OR id>?1) ORDER BY id LIMIT ?2")?;
  let rows=stmt.query_map(params![after,limit as i64],|r|Ok(serde_json::json!({"operation_id":r.get::<_,String>(0)?,"source_id":r.get::<_,String>(1)?,"state":r.get::<_,String>(2)?})))?;
  Ok(rows.collect::<Result<Vec<_>,_>>()?)
 }
 /// Inspect exactly the authorized source set in one local read transaction.
 /// No payloads or protected feature bodies are returned. Never use a receipt
 /// to advance the replica cursor; retain explicit pending/review states.
 pub fn sync_plan(&mut self,clock:&Clock,sources:&[Uuid],allow_upload:bool)->Result<super::sync::SyncPlan,Error>{
  use super::sync::{SyncPlan,SyncProgress,SyncWork};
  self.guard(clock,Action::Read)?;
  let unique:std::collections::HashSet<_>=sources.iter().collect();
  if sources.is_empty()||sources.len()>128||unique.len()!=sources.len()||sources.iter().any(Uuid::is_nil){return Err(Error::Invalid);}
  let selection=serde_json::to_string(sources).map_err(|_|Error::Invalid)?;
  let db=self.db.as_mut().ok_or(Error::Locked)?;
  let tx=db.transaction_with_behavior(TransactionBehavior::Deferred)?;
  let cursor:i64=tx.query_row("SELECT cursor FROM meta WHERE id=1 AND ready=1",[],|r|r.get(0)).optional()?.ok_or(Error::Reset)?;
  if cursor<0{return Err(Error::Invalid);}
  let allowed:i64=tx.query_row("SELECT count(DISTINCT source) FROM layers WHERE source IN (SELECT value FROM json_each(?1))",[&selection],|r|r.get(0))?;
  if allowed!=sources.len() as i64{return Err(Error::Scope);}
  let mut progress=SyncProgress{cursor,..Default::default()};
  {
   let mut stmt=tx.prepare("SELECT state,count(*) FROM outbox WHERE source IN (SELECT value FROM json_each(?1)) GROUP BY state")?;
   let rows=stmt.query_map([&selection],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?)))?;
   for row in rows{let(state,count)=row?;let count=u64::try_from(count).map_err(|_|Error::Invalid)?;match state.as_str(){
    "queued"=>progress.queued=count,
    "sending"|"unknown"=>progress.uncertain=progress.uncertain.checked_add(count).ok_or(Error::Limit)?,
    "conflict"=>progress.conflicts=count,
    "acknowledged"|"discarded"|"superseded"=>{},
    _=>return Err(Error::Invalid),
   }}
  }
  // Include historical receipts only for sources in the currently authorized
  // selection. Corrupt/malformed receipts cannot certify a synchronized view.
  {
   let mut stmt=tx.prepare("SELECT id,source,CASE WHEN length(receipt)<=4096 THEN receipt END FROM outbox WHERE state='acknowledged' AND source IN (SELECT value FROM json_each(?1)) UNION ALL SELECT id,source,CASE WHEN length(receipt)<=4096 THEN receipt END FROM recovery_outbox WHERE state='acknowledged' AND source IN (SELECT value FROM json_each(?1)) LIMIT 4097")?;
   let mut rows=stmt.query([&selection])?;
   let mut inspected=0usize;
   while let Some(row)=rows.next()?{
    inspected+=1;if inspected>4096{return Err(Error::Limit);}
    let id:String=row.get(0)?;let source:String=row.get(1)?;
    let data:Option<Vec<u8>>=row.get(2)?;
    let data=data.filter(|b|b.len()<=4096).ok_or(Error::Invalid)?;
    let receipt:Receipt=serde_json::from_slice(&data).map_err(|_|Error::Invalid)?;
    if receipt.status!="accepted"||receipt.operation_id!=id||receipt.source_id.to_string()!=source||!rev(&receipt.resulting_content_revision)||receipt.event_cursor<0||receipt.changeset_id.is_nil()||receipt.operation_count==0{return Err(Error::Invalid);}
    if receipt.event_cursor>cursor{progress.awaiting_delta=progress.awaiting_delta.checked_add(1).ok_or(Error::Limit)?;}
   }
  }
  let historical_pending:i64=tx.query_row("SELECT count(*) FROM recovery_outbox WHERE state NOT IN ('acknowledged','discarded','superseded') AND source IN (SELECT value FROM json_each(?1))",[&selection],|r|r.get(0))?;
  progress.historical_pending=u64::try_from(historical_pending).map_err(|_|Error::Invalid)?;
  // Draft checkpoints are project-wide but expose neither layer nor body.
  progress.draft_pending=tx.query_row("SELECT EXISTS(SELECT 1 FROM workbench_state WHERE has_form=1) OR EXISTS(SELECT 1 FROM recovery_draft WHERE old_id IS NOT NULL)",[],|r|r.get(0))?;
  // Initial conservative profile: finish uncertainty and review before new
  // uploads, and do not send against an acknowledged-but-unapplied replica.
  let next=if progress.uncertain>0{
   tx.query_row("SELECT id FROM outbox WHERE state='unknown' AND source IN (SELECT value FROM json_each(?1)) ORDER BY id LIMIT 1",[&selection],|r|r.get::<_,String>(0)).optional()?.map(SyncWork::Reconcile)
  }else if allow_upload&&self.lease.claims().can_edit&&progress.historical_pending==0&&progress.conflicts==0&&progress.awaiting_delta==0{
   tx.query_row("SELECT id FROM outbox WHERE state='queued' AND source IN (SELECT value FROM json_each(?1)) ORDER BY id LIMIT 1",[&selection],|r|r.get::<_,String>(0)).optional()?.map(SyncWork::Send)
  }else{None};
  tx.commit()?;Ok(SyncPlan{progress,next})
 }
 /// Explicit user discard. Unknown/sending edits must be reconciled by a
 /// receipt; their outcome cannot be assumed. Keep operation IDs reserved.
 pub fn discard(&mut self,clock:&Clock,id:&str)->Result<(),Error>{
  self.guard(clock,Action::Edit)?;
  if self.db.as_ref().ok_or(Error::Locked)?.execute("UPDATE outbox SET state='discarded' WHERE id=?1 AND state IN ('queued','conflict')",[id])?!=1{return Err(Error::Conflict);}Ok(())
 }
 /// Replace a conflicted intent with an explicitly reviewed, newly identified
 /// commit. The old operation and immutable payload are retained for audit.
 pub fn replace_conflict(&mut self,clock:&Clock,old_id:&str,replacement:&Commit)->Result<(),Error>{
  self.guard_commit(clock,replacement)?;replacement.validate()?;
  if replacement.session_id!=self.scope.session||old_id==replacement.operation_id{return Err(Error::Scope);}
  let payload=serde_json::to_vec(replacement).map_err(|_|Error::Invalid)?;
  if payload.len()>MAX{return Err(Error::Limit);}
  let tx=self.db.as_mut().ok_or(Error::Locked)?.transaction_with_behavior(TransactionBehavior::Immediate)?;
  let old:Option<String>=tx.query_row("SELECT source FROM outbox WHERE id=?1 AND state='conflict'",[old_id],|r|r.get(0)).optional()?;
  let source=replacement.source_id.to_string();
  if old.as_deref()!=Some(source.as_str()){return Err(Error::Conflict);}
  let blocked:i64=tx.query_row("SELECT count(*) FROM outbox WHERE source=?1 AND state IN ('sending','unknown')",[&source],|r|r.get(0))?;
  if blocked!=0{return Err(Error::Unknown);}
  let valid:i64=tx.query_row("SELECT count(*) FROM layers WHERE source=?1 AND content=?2 AND schema=?3 AND EXISTS(SELECT 1 FROM meta WHERE ready=1)",params![source,replacement.base_content_revision,replacement.base_schema_revision],|r|r.get(0))?;
  if valid==0{return Err(Error::Conflict);}
  let exists:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM outbox WHERE id=?1)",[&replacement.operation_id],|r|r.get(0))?;
  if exists{return Err(Error::Conflict);}
  tx.execute("INSERT INTO outbox VALUES(?1,?2,?3,?4,'queued',NULL)",params![replacement.operation_id,source,payload,hash(&payload).as_slice()])?;
  tx.execute("UPDATE outbox SET state='superseded' WHERE id=?1",[old_id])?;
  tx.commit()?;Ok(())
 }
 pub fn revoke(&mut self){self.locked=true;drop(self.db.take());}
 pub fn state(&mut self,clock:&Clock,id:&str)->Result<String,Error>{
  self.guard(clock,Action::Read)?;Ok(self.db.as_ref().ok_or(Error::Locked)?.query_row("SELECT state FROM outbox WHERE id=?1",[id],|r|r.get(0))?)
 }
 pub fn conflict(&mut self,clock:&Clock,id:&str)->Result<(),Error>{
  self.guard(clock,Action::Read)?;
  if self.db.as_ref().ok_or(Error::Locked)?.execute("UPDATE outbox SET state='conflict' WHERE id=?1 AND state='sending'",[id])?!=1{return Err(Error::Conflict);}Ok(())
 }
 pub fn unknown(&mut self,clock:&Clock,id:&str)->Result<(),Error>{self.guard(clock,Action::Read)?;if self.db.as_ref().ok_or(Error::Locked)?.execute("UPDATE outbox SET state='unknown' WHERE id=?1 AND state='sending'",[id])?!=1{return Err(Error::Conflict);}Ok(())}
 pub fn receipt(&mut self,clock:&Clock,r:&Receipt)->Result<(),Error>{
  self.guard(clock,Action::Read)?;if r.status!="accepted"||!rev(&r.resulting_content_revision)||r.event_cursor<0||r.changeset_id.is_nil(){return Err(Error::Invalid);}
  let tx=self.db.as_mut().ok_or(Error::Locked)?.transaction_with_behavior(TransactionBehavior::Immediate)?;
  let (payload,state,old):(Vec<u8>,String,Option<Vec<u8>>)=tx.query_row("SELECT payload,state,receipt FROM outbox WHERE id=?1",[&r.operation_id],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?)))?;
  let c:Commit=serde_json::from_slice(&payload).map_err(|_|Error::Invalid)?;
  if c.source_id!=r.source_id||c.operations.len()!=r.operation_count as usize{return Err(Error::Conflict);}
  let data=serde_json::to_vec(r).map_err(|_|Error::Invalid)?;
  if state=="acknowledged"{return if old==Some(data){Ok(())}else{Err(Error::Conflict)};}
  if state!="sending"&&state!="unknown"{return Err(Error::Conflict);}
  tx.execute("UPDATE outbox SET state='acknowledged',receipt=?1 WHERE id=?2",params![data,r.operation_id])?;
  // A receipt is not a delta: do not advance cursor or replace base geometry.
  tx.commit()?;Ok(())
 }
}

// Only private, fixed SQL helpers. Both methods above use the same transaction
// and scope gate; a caller cannot turn a UI checkpoint into a server write.
fn write_workbench(tx:&rusqlite::Transaction<'_>,expected:u64,body:&[u8],has_form:bool,can_edit:bool)->Result<u64,Error>{
 if body.is_empty()||body.len()>WORKBENCH_MAX||expected>=MAX_SAFE_REV{return Err(Error::Limit);}
 let ready:bool=tx.query_row("SELECT ready FROM meta WHERE id=1",[],|r|r.get(0))?;
 if !ready{return Err(Error::Reset);}
 let previous:Option<(i64,bool)>=tx.query_row("SELECT revision,has_form FROM workbench_state WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
 if previous.map_or(0,|p|p.0)!=expected as i64{return Err(Error::Conflict);}
 if (has_form||previous.is_some_and(|p|p.1))&&!can_edit{return Err(Error::Conflict);}
 let revision=expected+1;
 tx.execute("INSERT INTO workbench_state(id,revision,body,has_form) VALUES(1,?1,?2,?3) ON CONFLICT(id) DO UPDATE SET revision=excluded.revision,body=excluded.body,has_form=excluded.has_form",params![revision as i64,body,has_form])?;
 Ok(revision)
}
fn checked_commit(commit:&Commit,scope:&Scope)->Result<Vec<u8>,Error>{
 commit.validate()?;
 if commit.session_id!=scope.session{return Err(Error::Scope);}
 let data=serde_json::to_vec(commit).map_err(|_|Error::Invalid)?;
 if data.len()>MAX{return Err(Error::Limit);}
 Ok(data)
}
fn enqueue_row(tx:&rusqlite::Transaction<'_>,commit:&Commit,data:&[u8])->Result<(),Error>{
 let valid:i64=tx.query_row("SELECT count(*) FROM layers WHERE source=?1 AND content=?2 AND schema=?3 AND EXISTS(SELECT 1 FROM meta WHERE ready=1)",params![commit.source_id.to_string(),commit.base_content_revision,commit.base_schema_revision],|r|r.get(0))?;
 if valid==0{return Err(Error::Conflict);}
 let old:Option<Vec<u8>>=tx.query_row("SELECT digest FROM outbox WHERE id=?1",[&commit.operation_id],|r|r.get(0)).optional()?;
 if let Some(h)=old{if h==hash(data){return Ok(());}return Err(Error::Conflict);}
 tx.execute("INSERT INTO outbox VALUES(?1,?2,?3,?4,'queued',NULL)",params![commit.operation_id,commit.source_id.to_string(),data,hash(data).as_slice()])?;
 Ok(())
}
/// Our own changeset alone moved `source` from `old` to `new`: carry never-sent intents written on `old` forward.
/// Intents on any other base are flagged exactly like after a foreign change; those already on `new` stay.
fn rebase_queue(tx:&rusqlite::Transaction<'_>,source:&str,old:&str,new:&str)->Result<(),Error>{
 let rows={
  let mut stmt=tx.prepare("SELECT id,payload FROM outbox WHERE source=?1 AND state='queued'")?;
  let rows=stmt.query_map([source],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Vec<u8>>(1)?)))?.collect::<Result<Vec<_>,_>>()?;
  rows
 };
 for (id,payload) in rows{
  let mut commit:Commit=serde_json::from_slice(&payload).map_err(|_|Error::Invalid)?;
  if commit.base_content_revision==new{continue;}
  if commit.base_content_revision!=old{tx.execute("UPDATE outbox SET state='conflict' WHERE id=?1",[&id])?;continue;}
  commit.base_content_revision=new.to_owned();
  let data=serde_json::to_vec(&commit).map_err(|_|Error::Invalid)?;
  tx.execute("UPDATE outbox SET payload=?1,digest=?2 WHERE id=?3",params![data,hash(&data).as_slice(),id])?;
 }
 Ok(())
}

// Only the authenticated native host provides the old and new scopes. New
// OAuth session/device IDs are expected; the stable human owner never changes.
pub fn same_recovery_owner(a:&Scope,b:&Scope)->bool{
 a.origin==b.origin&&a.issuer==b.issuer&&a.subject==b.subject&&a.organization==b.organization&&a.project==b.project
}
fn ensure_recovery_tables(db:&Connection)->Result<(),Error>{
 db.execute_batch("CREATE TABLE IF NOT EXISTS workbench_state(id INTEGER PRIMARY KEY CHECK(id=1), revision INTEGER NOT NULL CHECK(revision>0), body BLOB NOT NULL, has_form INTEGER NOT NULL CHECK(has_form IN (0,1))); CREATE TABLE IF NOT EXISTS recovery_outbox(id TEXT PRIMARY KEY,session TEXT NOT NULL,source TEXT NOT NULL,payload BLOB NOT NULL,digest BLOB NOT NULL,state TEXT NOT NULL,receipt BLOB); CREATE TABLE IF NOT EXISTS recovery_fences(old_id TEXT PRIMARY KEY REFERENCES recovery_outbox(id),request_digest BLOB NOT NULL,original_state TEXT NOT NULL,proof BLOB NOT NULL); CREATE TABLE IF NOT EXISTS recovery_replacements(old_id TEXT PRIMARY KEY REFERENCES recovery_outbox(id),new_id TEXT NOT NULL UNIQUE,replacement_digest BLOB NOT NULL); CREATE TABLE IF NOT EXISTS recovery_draft(id INTEGER PRIMARY KEY CHECK(id=1),revision INTEGER NOT NULL CHECK(revision>0),old_id TEXT REFERENCES recovery_outbox(id),body BLOB,CHECK((old_id IS NULL)=(body IS NULL)));")?;Ok(())
}
fn read_recovery_draft(db:&Connection)->Result<RecoveryDraftRecord,Error>{
 let ready:bool=db.query_row("SELECT ready FROM meta WHERE id=1",[],|r|r.get(0))?;
 if !ready{return Err(Error::Reset);}
 let row:Option<(i64,Option<String>,Option<i64>)>=db.query_row("SELECT revision,old_id,length(body) FROM recovery_draft WHERE id=1",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
 let Some((revision,id,len))=row else{return Ok(RecoveryDraftRecord{revision:0,draft:None})};
 if revision<=0||revision>MAX_SAFE_REV as i64{return Err(Error::Invalid);}
 let draft=match(id,len){
  (None,None)=>None,
  (Some(id),Some(len)) if !id.is_empty()&&id.len()<=128&&len>0&&len as u64<=WORKBENCH_MAX as u64=>{
   let body=db.query_row("SELECT body FROM recovery_draft WHERE id=1",[],|r|r.get(0))?;
   Some((id,body))
  },
  _=>return Err(Error::Invalid),
 };
 Ok(RecoveryDraftRecord{revision:revision as u64,draft})
}
fn write_recovery_draft(tx:&rusqlite::Transaction<'_>,expected:u64,draft:Option<(&str,&[u8])>)->Result<u64,Error>{
 if expected>=MAX_SAFE_REV{return Err(Error::Limit);}
 if read_recovery_draft(tx)?.revision!=expected{return Err(Error::Conflict);}
 let revision=expected+1;
 let (id,body)=match draft{Some((id,body))=>(Some(id),Some(body)),None=>(None,None)};
 tx.execute("INSERT INTO recovery_draft(id,revision,old_id,body) VALUES(1,?1,?2,?3) ON CONFLICT(id) DO UPDATE SET revision=excluded.revision,old_id=excluded.old_id,body=excluded.body",params![revision as i64,id,body])?;
 Ok(revision)
}
fn historical_uncertainty(db:&Connection,source:&str)->Result<bool,Error>{
 Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM recovery_outbox WHERE source=?1 AND state IN ('sending','unknown'))",[source],|r|r.get(0))?)
}
fn encrypted_connection(path:&Path,key:&[u8;32],flags:rusqlite::OpenFlags)->Result<Connection,Error>{
 let db=Connection::open_with_flags(path,flags)?;
  // Key must be the first SQL statement. rusqlite 0.41 pragma_update
  // queries pragma_pragma_list before setting it, which cannot open an
  // existing encrypted database. Only encode fixed-size key bytes as hex.
  let mut raw=Zeroizing::new(String::with_capacity(84));raw.push_str("PRAGMA key = \"x'");
  for b in key.iter(){use std::fmt::Write;write!(&mut *raw,"{b:02x}").map_err(|_|Error::Invalid)?;}raw.push_str("'\";");
  db.execute_batch(raw.as_str()).map_err(|_|Error::Locked)?;
  drop(raw);
  let cipher:String=db.query_row("PRAGMA cipher_version",[],|r|r.get(0)).map_err(|_|Error::Locked)?;
  if cipher.is_empty(){return Err(Error::Locked);}
  // SQLCipher extension PRAGMAs are not all in SQLite's pragma_pragma_list.
  // rusqlite 0.41 validates names against that list. Use fixed SQL only;
  // keep memory wiping enabled and never interpolate user input here.
  db.execute_batch("PRAGMA cipher_memory_security = ON;")?;
  db.pragma_update(None,"temp_store","MEMORY")?;
  db.pragma_update(None,"foreign_keys","ON")?;
 Ok(db)
}
