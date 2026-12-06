use ovg_managed_mobile::{Scope,Error,lease::{Claims,Clock,Lease},store::Store,sync::{Bootstrap,Feature,Commit,Receipt,Delta,Change}};
use ed25519_dalek::{SigningKey,Signer};
use zeroize::Zeroizing;
use serde_json::json;
use sha2::{Digest,Sha256};
use uuid::Uuid;
fn scope()->Scope{Scope{origin:"https://gis.example.invalid".into(),issuer:"instance-test".into(),subject:Uuid::new_v4(),organization:Uuid::new_v4(),project:Uuid::new_v4(),device:Uuid::new_v4(),session:Uuid::new_v4()}}
fn clock()->Clock{Clock{boot_id:"boot1".into(),monotonic_ms:100,wall_ms:1700000000000}}
fn lease(s:&Scope,bytes:&[u8])->Lease{
 let key=SigningKey::from_bytes(&[7;32]);let c=Claims{version:1,scope:s.clone(),key_id:"fixture".into(),package_digest:Sha256::digest(bytes).iter().map(|b|format!("{b:02x}")).collect(),permission_epoch:1,issued_ms:1000,expires_ms:60000,can_edit:true,can_create:false,can_delete:false,can_export:false};
 let b=serde_json::to_vec(&c).unwrap();Lease::verify(&b,&key.sign(&b).to_bytes(),&key.verifying_key(),"fixture",s,2000,clock()).unwrap()
}
/// Same as lease() but with the create claim, for tests whose point is a rejection other than the missing claim.
fn lease_create(s:&Scope,bytes:&[u8])->Lease{
 let key=SigningKey::from_bytes(&[7;32]);let c=Claims{version:1,scope:s.clone(),key_id:"fixture".into(),package_digest:Sha256::digest(bytes).iter().map(|b|format!("{b:02x}")).collect(),permission_epoch:1,issued_ms:1000,expires_ms:60000,can_edit:true,can_create:true,can_delete:false,can_export:false};
 let b=serde_json::to_vec(&c).unwrap();Lease::verify(&b,&key.sign(&b).to_bytes(),&key.verifying_key(),"fixture",s,2000,clock()).unwrap()
}
fn fixture()->(Scope,Uuid,Uuid,Vec<u8>){
 let s=scope();let l=Uuid::new_v4();let src=Uuid::new_v4();
 let bytes=serde_json::to_vec(&[Bootstrap{layer_id:l,source_id:src,content_revision:"a".repeat(64),schema_revision:"b".repeat(64),cursor:10,permission_epoch:1,cacheable:true,features:vec![Feature{feature_id:"feature1".into(),geometry:json!({"type":"Point","coordinates":[106.,10.]}),properties:json!({"name":"secret-fixture-xyz"}),content_revision:"a".repeat(64)}],has_more:false,next_offset:None}]).unwrap();
 (s,l,src,bytes)
}
fn temp()->std::path::PathBuf{let p=std::env::temp_dir().join(format!("ovg-managed-{}",Uuid::new_v4()));std::fs::create_dir(&p).unwrap();p}
fn open(p:&std::path::Path,s:&Scope,b:&[u8])->Store{Store::open(p,Zeroizing::new([9;32]),s.clone(),lease(s,b),&clock()).unwrap()}
#[test]
fn encrypted_snapshot_delta_receipt_and_unknown_recovery(){
 let (s,l,src,b)=fixture();let d=temp();let p=d.join("private.db");
 let mut db=open(&p,&s,&b);let c=clock();
 assert!(db.install_snapshot(&c,b"tampered").is_err());db.install_snapshot(&c,&b).unwrap();
 assert_eq!(db.cursor(&c).unwrap(),10);assert!(db.feature(&c,l,"feature1").unwrap().is_some());
 let op=Commit{session_id:s.session,source_id:src,base_content_revision:"a".repeat(64),base_schema_revision:Some("b".repeat(64)),operation_id:"mobile-op1".into(),allow_deletes:false,operations:vec![json!({"op_type":"update","feature_id":"feature1","properties":{"name":"edited"}})]};
 db.enqueue(&c,&op).unwrap();db.enqueue(&c,&op).unwrap();let sent=db.begin_send(&c,&op.operation_id).unwrap();assert_eq!(sent,serde_json::to_vec(&op).unwrap());drop(db);
 let mut db=open(&p,&s,&b);assert_eq!(db.state(&c,&op.operation_id).unwrap(),"unknown");assert!(db.begin_send(&c,&op.operation_id).is_err());
 let receipt=Receipt{status:"accepted".into(),operation_id:op.operation_id.clone(),source_id:src,resulting_content_revision:"c".repeat(64),event_cursor:14,changeset_id:Uuid::new_v4(),operation_count:1};
 db.receipt(&c,&receipt).unwrap();db.receipt(&c,&receipt).unwrap();assert_eq!(db.cursor(&c).unwrap(),10);
 let delta=Delta{reset_required:false,next_cursor:14,permission_epoch:1,has_more:false,changes:vec![Change{cursor:14,layer_id:l,source_id:src,content_revision:"c".repeat(64),upserts:vec![],removals:vec!["feature1".into()],changeset_id:None,coalesced_changesets:None}]};
 let data=serde_json::to_vec(&delta).unwrap();
 assert!(db.apply_delta(&c,11,&data).is_err());assert_eq!(db.cursor(&c).unwrap(),10);
 db.apply_delta(&c,10,&data).unwrap();db.apply_delta(&c,10,&data).unwrap();assert_eq!(db.cursor(&c).unwrap(),14);assert!(db.feature(&c,l,"feature1").unwrap().is_none());assert!(db.install_snapshot(&c,&b).is_err());
 for item in std::fs::read_dir(&d).unwrap(){let path=item.unwrap().path();let bytes=std::fs::read(path).unwrap();assert!(!bytes.windows(b"secret-fixture-xyz".len()).any(|w|w==b"secret-fixture-xyz"));}
 assert!(Store::open(&p,Zeroizing::new([8;32]),s.clone(),lease(&s,&b),&c).is_err());
 let mut reboot=c.clone();reboot.boot_id="boot2".into();assert!(db.cursor(&reboot).is_err());assert!(db.cursor(&c).is_err());
 db.lock().unwrap();std::fs::remove_dir_all(d).unwrap();
}
#[test]
fn lease_tamper_scope_and_expiry(){
 let (s,_,_,b)=fixture();let l=lease(&s,&b);let c=clock();
 assert!(l.check(&c,&s,1,true).is_ok());assert!(l.check(&c,&scope(),1,false).is_err());assert!(l.check(&c,&s,2,false).is_err());
 let mut expired=c.clone();expired.monotonic_ms+=60000;assert!(l.check(&expired,&s,1,false).is_err());
 let mut rollback=c.clone();rollback.wall_ms-=1;assert!(l.check(&rollback,&s,1,false).is_err());
}
#[test]
fn store_enforces_create_and_delete_claims_per_operation_before_any_write(){
 let (s,_,src,b)=fixture();let d=temp();let c=clock();
 let commit=|ops:Vec<serde_json::Value>,deletes:bool,id:&str|Commit{session_id:s.session,source_id:src,base_content_revision:"a".repeat(64),base_schema_revision:Some("b".repeat(64)),operation_id:id.into(),allow_deletes:deletes,operations:ops};
 let update=json!({"op_type":"update","feature_id":"feature1","properties":{"name":"edited"}});
 let create=json!({"op_type":"create","feature_id":"feature2","geometry":{"type":"Point","coordinates":[106.,10.]},"properties":{}});
 let delete=json!({"op_type":"delete","feature_id":"feature1"});
 // The fixture lease has can_edit only: update passes, create and delete are denied (and revoke the store).
 let mut db=open(&d.join("a.db"),&s,&b);db.install_snapshot(&c,&b).unwrap();
 db.enqueue(&c,&commit(vec![update.clone()],false,"mobile-u")).unwrap();
 assert!(db.enqueue(&c,&commit(vec![create],false,"mobile-c")).is_err());assert!(db.cursor(&c).is_err());
 let mut db=open(&d.join("b.db"),&s,&b);db.install_snapshot(&c,&b).unwrap();
 assert!(db.enqueue(&c,&commit(vec![delete],true,"mobile-d")).is_err());assert!(db.cursor(&c).is_err());
 // allow_deletes alone, without any delete operation, is also a Delete request.
 let mut db=open(&d.join("c.db"),&s,&b);db.install_snapshot(&c,&b).unwrap();
 assert!(db.enqueue(&c,&commit(vec![update],true,"mobile-e")).is_err());assert!(db.cursor(&c).is_err());
 std::fs::remove_dir_all(d).unwrap();
}
#[test]
fn cached_sources_come_from_the_installed_snapshot_only(){
 let (s,_,src,b)=fixture();let d=temp();let p=d.join("private.db");let c=clock();let mut db=open(&p,&s,&b);
 assert!(db.cached_sources(&c).is_err(),"nothing is listed before a snapshot is installed");
 db.install_snapshot(&c,&b).unwrap();
 assert_eq!(db.cached_sources(&c).unwrap(),vec![src]);
 let sources=db.cached_sources(&c).unwrap();let plan=db.sync_plan(&c,&sources,false).unwrap();
 assert!(!plan.progress.unlink_blocked()&&plan.next.is_none());
 db.lock().unwrap();std::fs::remove_dir_all(d).unwrap();
}
#[test]
fn unlink_is_blocked_by_every_unresolved_progress_counter_and_the_draft_flag(){
 use ovg_managed_mobile::sync::SyncProgress;
 assert!(!SyncProgress{cursor:7,..Default::default()}.unlink_blocked());
 let base=SyncProgress::default();
 for blocked in [SyncProgress{queued:1,..base.clone()},SyncProgress{uncertain:1,..base.clone()},SyncProgress{conflicts:1,..base.clone()},SyncProgress{awaiting_delta:1,..base.clone()},SyncProgress{historical_pending:1,..base.clone()},SyncProgress{draft_pending:true,..base.clone()}]{assert!(blocked.unlink_blocked(),"{blocked:?}");}
}
#[test]
fn lease_per_action_claims_are_deny_by_default_and_v1_compatible(){
 use ovg_managed_mobile::lease::Action;
 let (s,_,_,b)=fixture();let c=clock();
 // A v1 payload written before the per-action claims existed parses with all three false.
 let key=SigningKey::from_bytes(&[7;32]);
 let mut v1=serde_json::to_value(Claims{version:1,scope:s.clone(),key_id:"fixture".into(),package_digest:Sha256::digest(&b).iter().map(|x|format!("{x:02x}")).collect(),permission_epoch:1,issued_ms:1000,expires_ms:60000,can_edit:true,can_create:false,can_delete:false,can_export:false}).unwrap();
 for k in ["can_create","can_delete","can_export"]{v1.as_object_mut().unwrap().remove(k);}
 let payload=serde_json::to_vec(&v1).unwrap();
 let l=Lease::verify(&payload,&key.sign(&payload).to_bytes(),&key.verifying_key(),"fixture",&s,2000,c.clone()).unwrap();
 assert!((l.claims().can_create,l.claims().can_delete,l.claims().can_export)==(false,false,false));
 assert!(l.check(&c,&s,1,Action::Read).is_ok()&&l.check(&c,&s,1,Action::Edit).is_ok());
 for denied in [Action::Create,Action::Delete,Action::Export]{assert!(l.check(&c,&s,1,denied).is_err(),"{denied:?}");}
 // Each explicit claim unlocks exactly its own action.
 for (action,pick) in [(Action::Create,0),(Action::Delete,1),(Action::Export,2)]{
  let flags=[pick==0,pick==1,pick==2];
  let claims=Claims{version:1,scope:s.clone(),key_id:"fixture".into(),package_digest:Sha256::digest(&b).iter().map(|x|format!("{x:02x}")).collect(),permission_epoch:1,issued_ms:1000,expires_ms:60000,can_edit:false,can_create:flags[0],can_delete:flags[1],can_export:flags[2]};
  let p=serde_json::to_vec(&claims).unwrap();
  let l=Lease::verify(&p,&key.sign(&p).to_bytes(),&key.verifying_key(),"fixture",&s,2000,c.clone()).unwrap();
  assert!(l.check(&c,&s,1,action).is_ok());
  for other in [Action::Edit,Action::Create,Action::Delete,Action::Export].into_iter().filter(|o|*o!=action){assert!(l.check(&c,&s,1,other).is_err(),"{action:?} must not unlock {other:?}");}
 }
}
#[test]
fn deterministic_100_unknown_ack_restarts(){
 let (s,_,src,b)=fixture();let d=temp();let p=d.join("private.db");let c=clock();let mut db=open(&p,&s,&b);db.install_snapshot(&c,&b).unwrap();
 for i in 0..100{
  let op=Commit{session_id:s.session,source_id:src,base_content_revision:"a".repeat(64),base_schema_revision:Some("b".repeat(64)),operation_id:format!("op-{i}"),allow_deletes:false,operations:vec![json!({"op_type":"update","feature_id":"feature1","properties":{"n":i}})]};
  db.enqueue(&c,&op).unwrap();db.begin_send(&c,&op.operation_id).unwrap();
  if i%2==0{db.unknown(&c,&op.operation_id).unwrap();}else{drop(db);db=open(&p,&s,&b);}
  assert!(matches!(db.begin_send(&c,&op.operation_id),Err(Error::Unknown)));
  let r=Receipt{status:"accepted".into(),operation_id:op.operation_id,source_id:src,resulting_content_revision:"c".repeat(64),event_cursor:11,changeset_id:Uuid::new_v4(),operation_count:1};
  db.receipt(&c,&r).unwrap();db.receipt(&c,&r).unwrap();assert_eq!(db.cursor(&c).unwrap(),10);
 }
 drop(db);std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn conflicts_require_explicit_new_intent_and_unknown_is_never_replayed(){
 let (s,l,src,b)=fixture();let d=temp();let p=d.join("private.db");let c=clock();let mut db=open(&p,&s,&b);db.install_snapshot(&c,&b).unwrap();
 let make=|id:&str,rev:&str|Commit{session_id:s.session,source_id:src,base_content_revision:rev.repeat(64),base_schema_revision:Some("b".repeat(64)),operation_id:id.into(),allow_deletes:false,operations:vec![json!({"op_type":"update","feature_id":"feature1","properties":{"name":"reviewed"}})]};
 let first=make("first","a");let second=make("second","a");
 db.enqueue(&c,&first).unwrap();db.enqueue(&c,&second).unwrap();
 db.begin_send(&c,"first").unwrap();db.unknown(&c,"first").unwrap();
 assert!(matches!(db.begin_send(&c,"second"),Err(Error::Unknown)));
 assert!(db.discard(&c,"first").is_err());
 assert!(db.replace_conflict(&c,"first",&make("replacement","a")).is_err());
 let delta=Delta{reset_required:false,next_cursor:11,permission_epoch:1,has_more:false,changes:vec![Change{cursor:11,layer_id:l,source_id:src,content_revision:"c".repeat(64),upserts:vec![],removals:vec![],changeset_id:None,coalesced_changesets:None}]};
 db.apply_delta(&c,10,&serde_json::to_vec(&delta).unwrap()).unwrap();
 assert_eq!(db.state(&c,"second").unwrap(),"conflict");
 assert!(matches!(db.replace_conflict(&c,"second",&make("replacement","c")),Err(Error::Unknown)));
 let receipt=Receipt{status:"accepted".into(),operation_id:"first".into(),source_id:src,resulting_content_revision:"c".repeat(64),event_cursor:11,changeset_id:Uuid::new_v4(),operation_count:1};
 db.receipt(&c,&receipt).unwrap();
 assert!(db.replace_conflict(&c,"second",&make("replacement","a")).is_err());
 db.replace_conflict(&c,"second",&make("replacement","c")).unwrap();
 assert_eq!(db.state(&c,"second").unwrap(),"superseded");
 assert_eq!(db.state(&c,"replacement").unwrap(),"queued");
 assert!(db.begin_send(&c,"second").is_err());
 let rows=db.outbox_status(&c,None,2).unwrap();assert_eq!(rows.len(),2);
 assert!(rows.iter().all(|r|r.as_object().unwrap().len()==3));
 db.discard(&c,"replacement").unwrap();
 assert_eq!(db.state(&c,"replacement").unwrap(),"discarded");
 assert!(db.begin_send(&c,"replacement").is_err());
 drop(db);std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn signed_read_only_refresh_preserves_cursor_floor_and_pending_intents(){
 let(s,l,src,b)=fixture();let d=temp();let p=d.join("private.db");let c=clock();
 let sign=|bytes:&[u8]|{
  let key=SigningKey::from_bytes(&[7;32]);
  let claims=Claims{version:1,scope:s.clone(),key_id:"fixture".into(),package_digest:hex_digest(bytes),permission_epoch:1,issued_ms:1000,expires_ms:60000,can_edit:false,can_create:false,can_delete:false,can_export:false};
  let payload=serde_json::to_vec(&claims).unwrap();
  Lease::verify(&payload,&key.sign(&payload).to_bytes(),&key.verifying_key(),"fixture",&s,2000,c.clone()).unwrap()
 };
 let mut db=open(&p,&s,&b);db.install_snapshot(&c,&b).unwrap();
 let op=Commit{session_id:s.session,source_id:src,base_content_revision:"a".repeat(64),base_schema_revision:Some("b".repeat(64)),operation_id:"pending".into(),allow_deletes:false,operations:vec![json!({"op_type":"update","feature_id":"feature1","properties":{"name":"pending"}})]};
 db.enqueue(&c,&op).unwrap();drop(db);
 let mut pages:Vec<Bootstrap>=serde_json::from_slice(&b).unwrap();
 pages[0].cursor=12;pages[0].content_revision="c".repeat(64);pages[0].features[0].content_revision="c".repeat(64);pages[0].features[0].properties=json!({"name":"remote"});
 let newer=serde_json::to_vec(&pages).unwrap();
 assert!(matches!(Store::open(&p,Zeroizing::new([9;32]),s.clone(),sign(&newer),&c),Err(Error::Conflict)));
 let mut db=open(&p,&s,&b);db.discard(&c,"pending").unwrap();drop(db);
 let mut db=Store::open(&p,Zeroizing::new([9;32]),s.clone(),sign(&newer),&c).unwrap();
 assert!(db.feature(&c,l,"feature1").unwrap().is_none());
 db.install_snapshot(&c,&newer).unwrap();assert_eq!(db.cursor(&c).unwrap(),12);
 assert_eq!(db.feature(&c,l,"feature1").unwrap().unwrap().properties["name"],"remote");drop(db);
 let mut stale=Store::open(&p,Zeroizing::new([9;32]),s.clone(),sign(&b),&c).unwrap();
 assert!(stale.install_snapshot(&c,&b).is_err());drop(stale);
 std::fs::remove_dir_all(d).unwrap();
}
fn hex_digest(bytes:&[u8])->String{Sha256::digest(bytes).iter().map(|b|format!("{b:02x}")).collect()}

#[test]
fn editable_signed_refresh_retains_uncertain_and_conflicting_queue(){
 let(s,l,src,b)=fixture();let d=temp();let p=d.join("private.db");let c=clock();
 let mut db=open(&p,&s,&b);db.install_snapshot(&c,&b).unwrap();
 let make=|id:&str|Commit{session_id:s.session,source_id:src,base_content_revision:"a".repeat(64),base_schema_revision:Some("b".repeat(64)),operation_id:id.into(),allow_deletes:false,operations:vec![json!({"op_type":"update","feature_id":"feature1","properties":{"name":"pending"}})]};
 db.enqueue(&c,&make("unknown")).unwrap();db.begin_send(&c,"unknown").unwrap();db.enqueue(&c,&make("queued")).unwrap();
 drop(db);
 let mut pages:Vec<Bootstrap>=serde_json::from_slice(&b).unwrap();
 pages[0].cursor=15;pages[0].content_revision="c".repeat(64);pages[0].features[0].content_revision="c".repeat(64);
 let bytes=serde_json::to_vec(&pages).unwrap();
 let mut db=open(&p,&s,&bytes);
 assert!(db.feature(&c,l,"feature1").unwrap().is_none());
 db.install_snapshot(&c,&bytes).unwrap();
 assert!(db.edit_allowed(&c).unwrap());
 assert_eq!(db.cursor(&c).unwrap(),15);
 assert_eq!(db.layer_pins(&c,l).unwrap()["content_revision"],"c".repeat(64));
 assert_eq!(db.state(&c,"unknown").unwrap(),"unknown");
 assert_eq!(db.state(&c,"queued").unwrap(),"conflict");
 assert!(db.begin_send(&c,"unknown").is_err());
 assert_eq!(db.inspect_intent(&c,"queued").unwrap()["intent"]["operations"][0]["properties"]["name"],"pending");
 drop(db);std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn workbench_checkpoint_and_queue_are_one_sqlcipher_transaction(){
 let(s,l,src,b)=fixture();let d=temp();let p=d.join("private.db");let c=clock();
 let mut db=open(&p,&s,&b);
 assert!(db.save_workbench_state(&c,0,b"not-ready",true).is_err());
 db.install_snapshot(&c,&b).unwrap();
 let raw=b"{\"form\":\"raw-incomplete-workbench-secret\",\"longitude\":\"-\"}";
 assert_eq!(db.save_workbench_state(&c,0,raw,true).unwrap(),1);
 assert!(matches!(db.save_workbench_state(&c,0,b"stale",false),Err(Error::Conflict)));
 let op=Commit{session_id:s.session,source_id:src,base_content_revision:"x".repeat(64),base_schema_revision:Some("b".repeat(64)),operation_id:"workbench-queued".into(),allow_deletes:false,operations:vec![json!({"op_type":"update","feature_id":"feature1","properties":{"name":"valid"}})]};
 assert!(db.enqueue_workbench(&c,&op,1,b"clean").is_err());
 assert!(db.outbox_status(&c,None,10).unwrap().is_empty());
 let row=db.workbench_state(&c).unwrap().unwrap();assert_eq!(row.revision,1);assert_eq!(row.body,raw);assert!(row.has_form);
 drop(db);
 let mut db=open(&p,&s,&b);
 assert_eq!(db.workbench_state(&c).unwrap().unwrap().body,raw);
 let mut op=op;op.base_content_revision="a".repeat(64);
 assert_eq!(db.enqueue_workbench(&c,&op,1,b"clean").unwrap(),2);
 assert!(db.enqueue_workbench(&c,&op,1,b"clean").is_err());
 assert_eq!(db.outbox_status(&c,None,10).unwrap().len(),1);
 let row=db.workbench_state(&c).unwrap().unwrap();assert_eq!(row.body,b"clean");assert!(!row.has_form);
 assert_eq!(db.save_workbench_state(&c,2,raw,true).unwrap(),3);
 assert!(db.enqueue_workbench(&c,&op,3,b"clean").is_err());
 assert_eq!(db.workbench_state(&c).unwrap().unwrap().body,raw);
 drop(db);
 let wrong=scope();
 assert!(Store::open(&p,Zeroizing::new([9;32]),wrong.clone(),lease(&wrong,&b),&c).is_err());
 for entry in std::fs::read_dir(&d).unwrap(){
  let file=entry.unwrap().path();
  if file.is_file(){assert!(!std::fs::read(&file).unwrap().windows(b"raw-incomplete-workbench-secret".len()).any(|w|w==b"raw-incomplete-workbench-secret"));}
 }
 let mut db=open(&p,&s,&b);
 let expired=Clock{monotonic_ms:70000,wall_ms:c.wall_ms+70000,..c.clone()};
 assert!(db.workbench_state(&expired).is_err());
 std::fs::remove_dir_all(d).unwrap_or(());
 let _=l;
}

#[test]
fn read_only_reopen_cannot_expose_or_clear_saved_edit_form(){
 let(s,_,_,b)=fixture();let d=temp();let p=d.join("private.db");let c=clock();
 let mut db=open(&p,&s,&b);db.install_snapshot(&c,&b).unwrap();
 db.save_workbench_state(&c,0,b"protected-form",true).unwrap();drop(db);
 let key=SigningKey::from_bytes(&[7;32]);let claims=Claims{version:1,scope:s.clone(),key_id:"fixture".into(),package_digest:hex_digest(&b),permission_epoch:1,issued_ms:1000,expires_ms:60000,can_edit:false,can_create:false,can_delete:false,can_export:false};
 let payload=serde_json::to_vec(&claims).unwrap();
 let read=Lease::verify(&payload,&key.sign(&payload).to_bytes(),&key.verifying_key(),"fixture",&s,2000,c.clone()).unwrap();
 assert!(matches!(Store::open(&p,Zeroizing::new([9;32]),s.clone(),read,&c),Err(Error::Conflict)));
 let mut db=open(&p,&s,&b);assert_eq!(db.workbench_state(&c).unwrap().unwrap().body,b"protected-form");
 drop(db);std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn fresh_same_human_login_archives_old_operations_without_resending_or_rebasing(){
 use ovg_managed_mobile::store::same_recovery_owner;
 let(s,l,src,b)=fixture();let d=temp();let p=d.join("recovery.db");let c=clock();
 let mut db=open(&p,&s,&b);db.install_snapshot(&c,&b).unwrap();
 let make=|scope:&Scope,id:Uuid,revision:&str|Commit{session_id:scope.session,source_id:src,base_content_revision:revision.repeat(64),base_schema_revision:Some("b".repeat(64)),operation_id:format!("desktop-{}-{id}",scope.session),allow_deletes:false,operations:vec![json!({"op_type":"update","feature_id":"feature1","properties":{"name":"recovery-protected-raw"}})]};
 let queued=make(&s,Uuid::from_u128(11),"a");let uncertain=make(&s,Uuid::from_u128(12),"a");
 db.enqueue(&c,&queued).unwrap();db.enqueue(&c,&uncertain).unwrap();db.begin_send(&c,&uncertain.operation_id).unwrap();
 let raw=b"{\"raw\":\"still typing\",\"longitude\":\"-\"}";db.save_workbench_state(&c,0,raw,true).unwrap();drop(db);
 let mut next=s.clone();next.session=Uuid::new_v4();next.device=Uuid::new_v4();
 let mut pages:Vec<Bootstrap>=serde_json::from_slice(&b).unwrap();
 pages[0].cursor=11;pages[0].content_revision="c".repeat(64);pages[0].features[0].content_revision="c".repeat(64);
 pages[0].features[0].properties=json!({"name":"fresh signed data"});
 let fresh=serde_json::to_vec(&pages).unwrap();
 let new_lease=lease(&next,&fresh);
 assert!(same_recovery_owner(&s,&next));
 for change in ["subject","organization","project","origin","issuer"]{
  let mut wrong=next.clone();
  match change{"subject"=>wrong.subject=Uuid::new_v4(),"organization"=>wrong.organization=Uuid::new_v4(),"project"=>wrong.project=Uuid::new_v4(),"origin"=>wrong.origin="https://other.invalid".into(),"issuer"=>wrong.issuer="other".into(),_=>unreachable!()}
  assert!(Store::check_recovery(&p,&[9;32],&s,&wrong,&lease(&wrong,&fresh),&c,&fresh).is_err());
 }
 let mut changed_source=pages.clone();changed_source[0].source_id=Uuid::new_v4();
 let wrong_bytes=serde_json::to_vec(&changed_source).unwrap();
 assert!(Store::check_recovery(&p,&[9;32],&s,&next,&lease(&next,&wrong_bytes),&c,&wrong_bytes).is_err());
 let mut changed_epoch=pages.clone();changed_epoch[0].permission_epoch=2;
 let wrong_bytes=serde_json::to_vec(&changed_epoch).unwrap();
 assert!(Store::check_recovery(&p,&[9;32],&s,&next,&lease(&next,&wrong_bytes),&c,&wrong_bytes).is_err());
 assert_eq!(Store::recovery_database_scope(&p,&[9;32],&next,Some(&s)).unwrap(),s);
 Store::check_recovery(&p,&[9;32],&s,&next,&new_lease,&c,&fresh).unwrap();
 assert_eq!(Store::recovery_database_scope(&p,&[9;32],&next,Some(&s)).unwrap(),s);
 Store::recover_session(&p,Zeroizing::new([9;32]),&s,&next,&new_lease,&c,&fresh).unwrap();
 assert_eq!(Store::recovery_database_scope(&p,&[9;32],&next,Some(&s)).unwrap(),next);
 assert!(Store::open(&p,Zeroizing::new([9;32]),s.clone(),lease(&s,&b),&c).is_err());
 let mut db=Store::open(&p,Zeroizing::new([9;32]),next.clone(),lease(&next,&fresh),&c).unwrap();
 assert_eq!(db.cursor(&c).unwrap(),11);
 assert_eq!(db.feature(&c,l,"feature1").unwrap().unwrap().properties["name"],"fresh signed data");
 assert_eq!(db.workbench_state(&c).unwrap().unwrap().body,raw);
 assert!(db.outbox_status(&c,None,10).unwrap().is_empty());
 assert_eq!(db.recovery_count(&c).unwrap(),2);
 let archive=db.recovery_page(&c,None,10).unwrap();
 assert_eq!(archive[0]["operation_id"],queued.operation_id);
 assert_eq!(archive[0]["state"],"queued");
 assert_eq!(archive[1]["state"],"unknown");
 assert_eq!(db.recovery_inspect(&c,&uncertain.operation_id).unwrap()["intent"],serde_json::to_value(&uncertain).unwrap());
 assert!(db.begin_send(&c,&uncertain.operation_id).is_err());
 assert!(db.discard(&c,&uncertain.operation_id).is_err());
 let current=make(&next,Uuid::from_u128(20),"c");db.enqueue(&c,&current).unwrap();
 assert!(matches!(db.begin_send(&c,&current.operation_id),Err(Error::Unknown)));
 drop(db);
 // Simulate resume after a commit completed but its native acknowledgement
 // was interrupted. The new live queue must not be archived or replaced.
 Store::recover_session(&p,Zeroizing::new([9;32]),&s,&next,&new_lease,&c,&fresh).unwrap();
 let mut db=Store::open(&p,Zeroizing::new([9;32]),next.clone(),lease(&next,&fresh),&c).unwrap();
 assert_eq!(db.outbox_status(&c,None,10).unwrap().len(),1);
 assert_eq!(db.recovery_count(&c).unwrap(),2);drop(db);
 // A later login retains every original historical namespace, without
 // resending uncertain operations or overwriting the new session.
 let mut third=next.clone();third.session=Uuid::new_v4();
 Store::recover_session(&p,Zeroizing::new([9;32]),&next,&third,&lease(&third,&fresh),&c,&fresh).unwrap();
 let mut db=Store::open(&p,Zeroizing::new([9;32]),third.clone(),lease(&third,&fresh),&c).unwrap();
 assert_eq!(db.recovery_count(&c).unwrap(),3);
 assert_eq!(db.workbench_state(&c).unwrap().unwrap().body,raw);
 assert_eq!(db.recovery_inspect(&c,&uncertain.operation_id).unwrap()["state"],"unknown");
 drop(db);
 for entry in std::fs::read_dir(&d).unwrap(){let file=entry.unwrap().path();if file.is_file(){let bytes=std::fs::read(file).unwrap();assert!(!bytes.windows(b"recovery-protected-raw".len()).any(|w|w==b"recovery-protected-raw"));}}
 std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn historical_receipt_requires_exact_operation_scope_and_releases_only_accepted_uncertainty(){
 let(s,_,src,b)=fixture();let d=temp();let p=d.join("receipt.db");let c=clock();
 let mut db=open(&p,&s,&b);db.install_snapshot(&c,&b).unwrap();
 let make=|scope:&Scope,id:Uuid|Commit{session_id:scope.session,source_id:src,base_content_revision:"a".repeat(64),base_schema_revision:Some("b".repeat(64)),operation_id:format!("desktop-{}-{id}",scope.session),allow_deletes:false,operations:vec![json!({"op_type":"update","feature_id":"feature1","properties":{"name":"old-operation"}})]};
 let first=make(&s,Uuid::from_u128(1));db.enqueue(&c,&first).unwrap();db.begin_send(&c,&first.operation_id).unwrap();drop(db);
 let mut next=s.clone();next.session=Uuid::new_v4();
 Store::recover_session(&p,Zeroizing::new([9;32]),&s,&next,&lease(&next,&b),&c,&b).unwrap();
 let mut db=Store::open(&p,Zeroizing::new([9;32]),next.clone(),lease(&next,&b),&c).unwrap();
 let pending=make(&next,Uuid::from_u128(2));db.enqueue(&c,&pending).unwrap();
 assert_eq!(db.historical_request(&c,&first.operation_id).unwrap(),serde_json::to_vec(&first).unwrap());
 assert!(matches!(db.begin_send(&c,&pending.operation_id),Err(Error::Unknown)));
 let receipt=Receipt{status:"accepted".into(),operation_id:first.operation_id.clone(),source_id:src,resulting_content_revision:"c".repeat(64),event_cursor:12,changeset_id:Uuid::new_v4(),operation_count:1};
 for invalid in ["source","count","status","id"]{
  let mut bad=receipt.clone();match invalid{"source"=>bad.source_id=Uuid::new_v4(),"count"=>bad.operation_count=2,"status"=>bad.status="not_found".into(),"id"=>bad.operation_id=pending.operation_id.clone(),_=>unreachable!()}
  assert!(db.historical_receipt(&c,&bad).is_err());
  assert_eq!(db.recovery_inspect(&c,&first.operation_id).unwrap()["state"],"unknown");
  assert!(matches!(db.begin_send(&c,&pending.operation_id),Err(Error::Unknown)));
 }
 db.historical_receipt(&c,&receipt).unwrap();db.historical_receipt(&c,&receipt).unwrap();
 let mut mismatch=receipt.clone();mismatch.changeset_id=Uuid::new_v4();assert!(db.historical_receipt(&c,&mismatch).is_err());
 assert_eq!(db.recovery_inspect(&c,&first.operation_id).unwrap()["state"],"acknowledged");
 assert_eq!(db.cursor(&c).unwrap(),10);
 assert_eq!(db.begin_send(&c,&pending.operation_id).unwrap(),serde_json::to_vec(&pending).unwrap());
 assert!(db.begin_send(&c,&first.operation_id).is_err());drop(db);
 let mut db=Store::open(&p,Zeroizing::new([9;32]),next.clone(),lease(&next,&b),&c).unwrap();
 assert_eq!(db.recovery_inspect(&c,&first.operation_id).unwrap()["intent"],serde_json::to_value(&first).unwrap());
 assert_eq!(db.recovery_inspect(&c,&first.operation_id).unwrap()["state"],"acknowledged");
 drop(db);std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn historical_replacement_requires_terminal_proof_and_preserves_original_and_link(){
 use ovg_managed_mobile::sync::HistoricalFence;
 let(s,l,src,b)=fixture();let d=temp();let p=d.join("replacement.db");let c=clock();
 let mut db=open(&p,&s,&b);db.install_snapshot(&c,&b).unwrap();
 let make=|scope:&Scope,id:Uuid,revision:&str,name:&str|Commit{session_id:scope.session,source_id:src,base_content_revision:revision.repeat(64),base_schema_revision:Some("b".repeat(64)),operation_id:format!("desktop-{}-{id}",scope.session),allow_deletes:false,operations:vec![json!({"op_type":"update","feature_id":"feature1","properties":{"name":name}})]};
 let old=make(&s,Uuid::from_u128(11),"a","original");db.enqueue(&c,&old).unwrap();db.begin_send(&c,&old.operation_id).unwrap();drop(db);
 let mut next=s.clone();next.session=Uuid::new_v4();
 let mut pages:Vec<Bootstrap>=serde_json::from_slice(&b).unwrap();
 pages[0].cursor=11;pages[0].content_revision="c".repeat(64);pages[0].features[0].content_revision="c".repeat(64);
 let fresh=serde_json::to_vec(&pages).unwrap();
 Store::recover_session(&p,Zeroizing::new([9;32]),&s,&next,&lease(&next,&fresh),&c,&fresh).unwrap();
 // can_create so the "create" op below is rejected for being the wrong operation type, not for a missing claim.
 let mut db=Store::open(&p,Zeroizing::new([9;32]),next.clone(),lease_create(&next,&fresh),&c).unwrap();
 let replacement=make(&next,Uuid::from_u128(12),"c","reviewed");
 assert!(matches!(db.replace_historical(&c,&old.operation_id,&replacement),Err(Error::Unknown)));
 let proof=HistoricalFence{status:"not_applied".into(),operation_id:old.operation_id.clone(),previous_session:s.session,source_id:src,permission_epoch:1,request_sha256:"d".repeat(64)};
 for change in ["status","session","source","epoch","digest"]{
  let mut bad=proof.clone();match change{"status"=>bad.status="missing".into(),"session"=>bad.previous_session=next.session,"source"=>bad.source_id=Uuid::new_v4(),"epoch"=>bad.permission_epoch+=1,"digest"=>bad.request_sha256="invalid".into(),_=>unreachable!()}
  assert!(db.historical_fence(&c,&bad).is_err());assert_eq!(db.recovery_inspect(&c,&old.operation_id).unwrap()["state"],"unknown");
 }
 db.historical_fence(&c,&proof).unwrap();db.historical_fence(&c,&proof).unwrap();
 assert_eq!(db.recovery_inspect(&c,&old.operation_id).unwrap()["state"],"not_applied");
 let mut stale=replacement.clone();stale.base_content_revision="a".repeat(64);assert!(db.replace_historical(&c,&old.operation_id,&stale).is_err());
 let mut wrong=replacement.clone();wrong.operations[0]["feature_id"]=json!("different");assert!(db.replace_historical(&c,&old.operation_id,&wrong).is_err());
 let mut wrong=replacement.clone();wrong.operations[0]["op_type"]=json!("create");assert!(db.replace_historical(&c,&old.operation_id,&wrong).is_err());
 assert!(db.outbox_status(&c,None,10).unwrap().is_empty());
 assert_eq!(db.recovery_inspect(&c,&old.operation_id).unwrap()["intent"],serde_json::to_value(&old).unwrap());
 db.replace_historical(&c,&old.operation_id,&replacement).unwrap();
 db.replace_historical(&c,&old.operation_id,&replacement).unwrap();
 let mut duplicate=replacement.clone();duplicate.operation_id=format!("desktop-{}-{}",next.session,Uuid::new_v4());
 assert!(db.replace_historical(&c,&old.operation_id,&duplicate).is_err());
 assert_eq!(db.outbox_status(&c,None,10).unwrap().len(),1);
 assert_eq!(db.recovery_inspect(&c,&old.operation_id).unwrap()["state"],"superseded");
 assert_eq!(db.recovery_inspect(&c,&old.operation_id).unwrap()["intent"],serde_json::to_value(&old).unwrap());
 assert_eq!(db.feature(&c,l,"feature1").unwrap().unwrap().content_revision,"c".repeat(64));
 assert_eq!(db.begin_send(&c,&replacement.operation_id).unwrap(),serde_json::to_vec(&replacement).unwrap());
 assert!(db.begin_send(&c,&old.operation_id).is_err());drop(db);
 let mut db=Store::open(&p,Zeroizing::new([9;32]),next.clone(),lease(&next,&fresh),&c).unwrap();
 assert_eq!(db.recovery_inspect(&c,&old.operation_id).unwrap()["state"],"superseded");
 assert_eq!(db.state(&c,&replacement.operation_id).unwrap(),"unknown");
 db.replace_historical(&c,&old.operation_id,&replacement).unwrap();
 assert_eq!(db.outbox_status(&c,None,10).unwrap().len(),1);
 drop(db);std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn recovery_draft_survives_same_owner_session_rollover_and_atomic_conversion(){
 use ovg_managed_mobile::sync::HistoricalFence;
 let(s,_,src,b)=fixture();let d=temp();let p=d.join("replacement-draft.db");let c=clock();
 let make=|scope:&Scope,id:Uuid,revision:&str|Commit{session_id:scope.session,source_id:src,base_content_revision:revision.repeat(64),base_schema_revision:Some("b".repeat(64)),operation_id:format!("desktop-{}-{id}",scope.session),allow_deletes:false,operations:vec![json!({"op_type":"update","feature_id":"feature1","properties":{"name":"reviewed"}})]};
 let old=make(&s,Uuid::from_u128(1),"a");let mut db=open(&p,&s,&b);db.install_snapshot(&c,&b).unwrap();db.enqueue(&c,&old).unwrap();drop(db);
 let mut next=s.clone();next.session=Uuid::new_v4();
 Store::recover_session(&p,Zeroizing::new([9;32]),&s,&next,&lease(&next,&b),&c,&b).unwrap();
 let mut db=Store::open(&p,Zeroizing::new([9;32]),next.clone(),lease(&next,&b),&c).unwrap();
 let raw=b"partial-replacement-protected-text";
 assert!(db.save_recovery_draft(&c,0,&old.operation_id,raw).is_err());
 let proof=HistoricalFence{status:"not_applied".into(),operation_id:old.operation_id.clone(),previous_session:s.session,source_id:src,permission_epoch:1,request_sha256:"d".repeat(64)};
 db.historical_fence(&c,&proof).unwrap();
 assert_eq!(db.save_recovery_draft(&c,0,&old.operation_id,raw).unwrap(),1);
 assert!(db.save_recovery_draft(&c,0,&old.operation_id,b"stale").is_err());
 assert!(db.discard_recovery_draft(&c,0).is_err());
 assert!(db.save_recovery_draft(&c,1,&old.operation_id,&vec![1;49*1024]).is_err());
 drop(db);
 let mut third=next.clone();third.session=Uuid::new_v4();third.device=Uuid::new_v4();
 Store::recover_session(&p,Zeroizing::new([9;32]),&next,&third,&lease(&third,&b),&c,&b).unwrap();
 let mut db=Store::open(&p,Zeroizing::new([9;32]),third.clone(),lease(&third,&b),&c).unwrap();
 let draft=db.recovery_draft(&c).unwrap();assert_eq!(draft.revision,1);assert_eq!(draft.draft,Some((old.operation_id.clone(),raw.to_vec())));
 let replacement=make(&third,Uuid::from_u128(2),"a");
 assert!(db.replace_historical(&c,&old.operation_id,&replacement).is_err());
 let stale=make(&third,Uuid::from_u128(2),"c");
 assert!(db.submit_recovery_draft(&c,&old.operation_id,&stale,1).is_err());
 assert!(db.outbox_status(&c,None,10).unwrap().is_empty());
 assert_eq!(db.recovery_draft(&c).unwrap().draft,Some((old.operation_id.clone(),raw.to_vec())));
 assert_eq!(db.submit_recovery_draft(&c,&old.operation_id,&replacement,1).unwrap(),2);
 assert_eq!(db.recovery_draft(&c).unwrap().revision,2);assert!(db.recovery_draft(&c).unwrap().draft.is_none());
 assert!(db.save_recovery_draft(&c,1,&old.operation_id,raw).is_err());
 assert!(db.submit_recovery_draft(&c,&old.operation_id,&replacement,1).is_err());
 assert_eq!(db.outbox_status(&c,None,10).unwrap().len(),1);
 drop(db);
 let mut db=Store::open(&p,Zeroizing::new([9;32]),third.clone(),lease(&third,&b),&c).unwrap();
 assert_eq!(db.recovery_draft(&c).unwrap().revision,2);
 assert!(db.recovery_draft(&c).unwrap().draft.is_none());
 assert_eq!(db.recovery_inspect(&c,&old.operation_id).unwrap()["state"],"superseded");
 drop(db);
 for entry in std::fs::read_dir(&d).unwrap(){let p=entry.unwrap().path();if p.is_file(){assert!(!std::fs::read(p).unwrap().windows(raw.len()).any(|v|v==raw))}}
 std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn delta_for_layers_outside_the_snapshot_is_skipped_and_only_pinned_sources_conflict(){
 let(s,l,src,b)=fixture();let d=temp();let p=d.join("multi-layer.db");let c=clock();
 let mut db=open(&p,&s,&b);db.install_snapshot(&c,&b).unwrap();
 let op=Commit{session_id:s.session,source_id:src,base_content_revision:"a".repeat(64),base_schema_revision:Some("b".repeat(64)),operation_id:"layer-a-edit".into(),allow_deletes:false,operations:vec![json!({"op_type":"update","feature_id":"feature1","properties":{"name":"local"}})]};
 db.enqueue(&c,&op).unwrap();
 let(other_layer,other_source)=(Uuid::new_v4(),Uuid::new_v4());
 let change=|cursor:i64,layer:Uuid,source:Uuid,name:&str|json!({"cursor":cursor,"layer_id":layer,"source_id":source,"content_revision":"d".repeat(64),
  "changeset_id":Uuid::new_v4(),"coalesced_changesets":1,"removals":[],
  "upserts":[{"feature_id":"feature1","geometry":null,"properties":{"name":name},"content_revision":"d".repeat(64)}]});
 let page=|next:i64,changes:Vec<serde_json::Value>|serde_json::to_vec(&json!({"reset_required":false,"next_cursor":next,"permission_epoch":1,"has_more":false,"changes":changes})).unwrap();
 // A Web edit on layer B, which this Desktop never enrolled, neither resets nor flags layer A.
 db.apply_delta(&c,10,&page(11,vec![change(11,other_layer,other_source,"web-b")])).unwrap();
 assert_eq!(db.cursor(&c).unwrap(),11);
 assert_eq!(db.state(&c,"layer-a-edit").unwrap(),"queued");
 assert_eq!(db.layer_pins(&c,l).unwrap()["content_revision"],"a".repeat(64));
 assert!(db.feature_page(&c,other_layer,None,10).is_err(),"a skipped layer is never cached");
 // Mixed page: B is skipped, A is applied, and only A's queue is flagged.
 db.apply_delta(&c,11,&page(13,vec![change(12,other_layer,other_source,"web-b2"),change(13,l,src,"web-a")])).unwrap();
 assert_eq!(db.cursor(&c).unwrap(),13);
 assert_eq!(db.feature(&c,l,"feature1").unwrap().unwrap().properties["name"],"web-a");
 assert_eq!(db.state(&c,"layer-a-edit").unwrap(),"conflict");
 // An unenrolled layer that shares A's source would leave A's queue on a stale base: that still resets.
 assert!(matches!(db.apply_delta(&c,13,&page(14,vec![change(14,other_layer,src,"shared")])),Err(Error::Reset)));
 // A skipped layer is still validated and counted against the page budget: the whole page is refused.
 let mut duplicate=change(14,other_layer,other_source,"dup");duplicate["removals"]=json!(["feature1"]);
 assert!(matches!(db.apply_delta(&c,13,&page(14,vec![duplicate])),Err(Error::Invalid)));
 let many:Vec<String>=(0..5000).map(|i|format!("f{i}")).collect();
 let mut huge=change(14,other_layer,other_source,"huge");huge["removals"]=json!(many);
 assert!(matches!(db.apply_delta(&c,13,&page(14,vec![huge])),Err(Error::Limit)));
 assert_eq!(db.cursor(&c).unwrap(),13);
 // A pinned layer reported under another source still requires a reset.
 assert!(matches!(db.apply_delta(&c,13,&page(14,vec![change(14,l,other_source,"moved")])),Err(Error::Reset)));
 drop(db);std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn own_acknowledged_changeset_carries_queued_intents_forward_but_foreign_changes_conflict(){
 let(s,l,src,b)=fixture();let c=clock();
 let make=|id:&str|Commit{session_id:s.session,source_id:src,base_content_revision:"a".repeat(64),base_schema_revision:Some("b".repeat(64)),operation_id:id.into(),allow_deletes:false,operations:vec![json!({"op_type":"update","feature_id":"feature1","properties":{"name":id}})]};
 let delta=|changeset:Uuid,coalesced:u32|serde_json::to_vec(&json!({"reset_required":false,"next_cursor":11,"permission_epoch":1,"has_more":false,"changes":[
  {"cursor":11,"layer_id":l,"source_id":src,"content_revision":"c".repeat(64),"changeset_id":changeset,"coalesced_changesets":coalesced,
   "upserts":[{"feature_id":"feature1","geometry":null,"properties":{"name":"e1"},"content_revision":"c".repeat(64)}],"removals":[]}]})).unwrap();
 // E1 and E2 are queued on layer A; E1 is sent and acknowledged as changeset X.
 let setup=|name:&str|{
  let d=temp();let mut db=open(&d.join(name),&s,&b);db.install_snapshot(&c,&b).unwrap();
  db.enqueue(&c,&make("e1")).unwrap();db.enqueue(&c,&make("e2")).unwrap();db.begin_send(&c,"e1").unwrap();
  let x=Uuid::new_v4();
  db.receipt(&c,&Receipt{status:"accepted".into(),operation_id:"e1".into(),source_id:src,resulting_content_revision:"c".repeat(64),event_cursor:11,changeset_id:x,operation_count:1}).unwrap();
  (d,db,x)
 };
 // Pulling back only E1's own changeset keeps E2 sendable, on the revision E1 produced.
 let(d,mut db,x)=setup("own.db");
 db.apply_delta(&c,10,&delta(x,1)).unwrap();
 assert_eq!(db.state(&c,"e2").unwrap(),"queued");
 let e2=db.inspect_intent(&c,"e2").unwrap();
 assert_eq!(e2["intent"]["base_content_revision"],"c".repeat(64));
 assert_eq!(e2["intent"]["operations"][0]["properties"]["name"],"e2");
 let sent:Commit=serde_json::from_slice(&db.begin_send(&c,"e2").unwrap()).unwrap();
 assert_eq!((sent.operation_id.as_str(),sent.base_content_revision),("e2","c".repeat(64)));
 drop(db);std::fs::remove_dir_all(d).unwrap();
 // Any foreign involvement keeps the conflict: a coalesced group, or a changeset we hold no receipt for.
 for(name,coalesced,ours) in [("coalesced.db",2,true),("foreign.db",1,false)]{
  let(d,mut db,x)=setup(name);
  db.apply_delta(&c,10,&delta(if ours{x}else{Uuid::new_v4()},coalesced)).unwrap();
  assert_eq!(db.state(&c,"e2").unwrap(),"conflict","{name}");
  assert_eq!(db.inspect_intent(&c,"e2").unwrap()["intent"]["base_content_revision"],"a".repeat(64),"{name}");
  drop(db);std::fs::remove_dir_all(d).unwrap();
 }
}

#[test]
fn uncertain_intent_is_resent_only_as_the_exact_same_operation(){
 let(s,l,src,b)=fixture();let d=temp();let p=d.join("resend.db");let c=clock();
 let mut db=open(&p,&s,&b);db.install_snapshot(&c,&b).unwrap();
 let op=Commit{session_id:s.session,source_id:src,base_content_revision:"a".repeat(64),base_schema_revision:Some("b".repeat(64)),operation_id:"lost-ack".into(),allow_deletes:false,operations:vec![json!({"op_type":"update","feature_id":"feature1","properties":{"name":"once"}})]};
 db.enqueue(&c,&op).unwrap();
 assert!(matches!(db.begin_resend(&c,"lost-ack"),Err(Error::Conflict)),"a queued intent was never sent");
 let first=db.begin_send(&c,"lost-ack").unwrap();
 assert!(matches!(db.begin_resend(&c,"lost-ack"),Err(Error::Conflict)),"still in flight");
 db.unknown(&c,"lost-ack").unwrap();
 // The replica may already contain the first attempt; the exact bytes still go out and the server decides.
 let delta=json!({"reset_required":false,"next_cursor":11,"permission_epoch":1,"has_more":false,"changes":[{"cursor":11,"layer_id":l,"source_id":src,"content_revision":"c".repeat(64),"upserts":[],"removals":[]}]});
 db.apply_delta(&c,10,&serde_json::to_vec(&delta).unwrap()).unwrap();
 assert_eq!(db.begin_resend(&c,"lost-ack").unwrap(),first);
 assert_eq!(db.state(&c,"lost-ack").unwrap(),"sending");
 drop(db);let mut db=open(&p,&s,&b);
 assert_eq!(db.state(&c,"lost-ack").unwrap(),"unknown");
 drop(db);
 // A fresh signed package leaves the cache waiting for its snapshot: no resend, and no state change, until installed.
 let mut pages:Vec<Bootstrap>=serde_json::from_slice(&b).unwrap();pages[0].cursor=12;
 let newer=serde_json::to_vec(&pages).unwrap();
 let mut db=open(&p,&s,&newer);
 assert!(matches!(db.begin_resend(&c,"lost-ack"),Err(Error::Reset)));
 assert_eq!(db.state(&c,"lost-ack").unwrap(),"unknown");
 db.install_snapshot(&c,&newer).unwrap();
 assert_eq!(db.begin_resend(&c,"lost-ack").unwrap(),first);
 drop(db);std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn lease_expiry_locks_the_view_but_keeps_the_queue_for_a_fresh_lease(){
 let(s,_,src,b)=fixture();let d=temp();let p=d.join("expiry.db");let c=clock();
 let mut db=open(&p,&s,&b);db.install_snapshot(&c,&b).unwrap();
 let op=Commit{session_id:s.session,source_id:src,base_content_revision:"a".repeat(64),base_schema_revision:Some("b".repeat(64)),operation_id:"before-expiry".into(),allow_deletes:false,operations:vec![json!({"op_type":"update","feature_id":"feature1","properties":{"name":"kept"}})]};
 db.enqueue(&c,&op).unwrap();
 let mut late=c.clone();late.monotonic_ms+=60000;late.wall_ms+=60000;
 assert!(matches!(db.state(&late,"before-expiry"),Err(Error::Locked)));
 assert!(db.state(&c,"before-expiry").is_err(),"an expired view stays locked");
 drop(db);
 // Re-authentication yields a fresh signed lease for the same scope: the queued intent is still there to send.
 let key=SigningKey::from_bytes(&[7;32]);
 let claims=Claims{version:1,scope:s.clone(),key_id:"fixture".into(),package_digest:hex_digest(&b),permission_epoch:1,issued_ms:70000,expires_ms:370000,can_edit:true,can_create:false,can_delete:false,can_export:false};
 let payload=serde_json::to_vec(&claims).unwrap();
 let fresh=Lease::verify(&payload,&key.sign(&payload).to_bytes(),&key.verifying_key(),"fixture",&s,70000,late.clone()).unwrap();
 let mut db=Store::open(&p,Zeroizing::new([9;32]),s.clone(),fresh,&late).unwrap();
 assert_eq!(db.state(&late,"before-expiry").unwrap(),"queued");
 assert_eq!(db.begin_send(&late,"before-expiry").unwrap(),serde_json::to_vec(&op).unwrap());
 drop(db);std::fs::remove_dir_all(d).unwrap();
}
