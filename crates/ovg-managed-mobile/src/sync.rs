//! R029 wire shapes, derived from managed.rs. Delta cursors are coalesced:
 //! never assume one change per consecutive cursor; aliases may repeat cursor.
use super::{Error,rev,feature_id};
use serde::{Deserialize,Serialize};
use serde_json::Value;
use uuid::Uuid;
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct Feature{pub feature_id:String,pub geometry:Value,pub properties:Value,pub content_revision:String}
impl Feature{
 pub fn valid(&self)->bool{feature_id(&self.feature_id)&&rev(&self.content_revision)&&self.properties.is_object()&&(self.geometry.is_object()||self.geometry.is_null())}
}
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct Bootstrap{pub layer_id:Uuid,pub source_id:Uuid,pub content_revision:String,pub schema_revision:String,pub cursor:i64,pub permission_epoch:i64,pub cacheable:bool,pub features:Vec<Feature>,pub has_more:bool,pub next_offset:Option<i64>}
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct Change{pub cursor:i64,pub layer_id:Uuid,pub source_id:Uuid,pub content_revision:String,pub upserts:Vec<Feature>,pub removals:Vec<String>,
 /// Last changeset of the server's coalesced group and the group size. Absent means "not provably ours".
 #[serde(default)] pub changeset_id:Option<Uuid>,#[serde(default)] pub coalesced_changesets:Option<u32>}
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct Delta{pub reset_required:bool,pub next_cursor:i64,pub permission_epoch:i64,pub has_more:bool,pub changes:Vec<Change>}
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct Receipt{pub status:String,pub operation_id:String,pub source_id:Uuid,pub resulting_content_revision:String,pub event_cursor:i64,pub changeset_id:Uuid,pub operation_count:u32}
/// Server-certified non-execution after retiring the old project session.
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct HistoricalFence{
 pub status:String,pub operation_id:String,pub previous_session:Uuid,pub source_id:Uuid,
 pub permission_epoch:i64,pub request_sha256:String,
}
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct Commit{pub session_id:Uuid,pub source_id:Uuid,pub base_content_revision:String,pub base_schema_revision:Option<String>,pub operation_id:String,pub allow_deletes:bool,pub operations:Vec<Value>}
impl Commit{
 pub fn validate(&self)->Result<(),Error>{
  if self.session_id.is_nil()||self.source_id.is_nil()||!rev(&self.base_content_revision)||self.base_schema_revision.as_ref().is_none_or(|s|!rev(s))||!(1..=128).contains(&self.operation_id.len())||!self.operation_id.bytes().all(|b|b.is_ascii_alphanumeric()||b"_.:-".contains(&b))||self.operation_id.starts_with("field-sync-")||self.operations.is_empty()||self.operations.len()>1000{return Err(Error::Invalid);}
  for op in &self.operations{if !op.is_object()||op.as_object().is_some_and(|m|m.keys().any(|k|!matches!(k.as_str(),"op_type"|"feature_id"|"geometry"|"properties")))||!op["feature_id"].as_str().is_some_and(feature_id)||!matches!(op["op_type"].as_str(),Some("create"|"update"|"delete"))||(op["op_type"]=="delete"&&!self.allow_deletes){return Err(Error::Invalid);}}
  Ok(())
 }
}

// A local progress snapshot is not proof of network connectivity. A receipt
// is not a delta: acknowledged edits can still be missing from the replica.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyncProgress {
    pub cursor: i64,
    pub queued: u64,
    pub uncertain: u64,
    pub conflicts: u64,
    pub awaiting_delta: u64,
    pub historical_pending: u64,
    pub draft_pending: bool,
}

impl SyncProgress {
    /// True while any local work is unresolved: an explicit Unlink must refuse. Fail-closed:
    /// every counter and the draft flag count, an acknowledged receipt is not a delta.
    pub fn unlink_blocked(&self) -> bool {
        self.queued != 0
            || self.uncertain != 0
            || self.conflicts != 0
            || self.awaiting_delta != 0
            || self.historical_pending != 0
            || self.draft_pending
    }
}

/// Internal plan only. A host must validate the operation's bound identity and
/// run its existing authority/receipt/send path before doing any network work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncWork {
    Reconcile(String),
    Send(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncPlan {
    pub progress: SyncProgress,
    pub next: Option<SyncWork>,
}
