//! SPEC 085 §06B data branches. A branch stages draft operations against a
//! pinned base revision of one source; it never writes authoritative data.
//! Merge submits the draft through the normal `commit_changeset` (same
//! permission, scope, revision, schema/CRS, lease, history, outbox and
//! idempotent receipt), with an operation ID derived from the branch and
//! draft revision so a retried merge replays the same receipt. A stale base
//! is the normal 409 conflict; the branch stays open and nothing is written.
//!
//! Lifecycle: create, edit draft, compare, re-pin (update), request review,
//! approve/changes-requested, merge (strict or negotiated rebase profile),
//! reject, close, reopen, archive, owner transfer. Review approval is bound to
//! the draft revision and the target revision it saw and never authorises a
//! write: merge repeats every commit check. UNVERIFIED against PostgreSQL.

use ovg_core::collaboration::{ATTRIBUTE_REBASE_V1, FEATURE_REBASE_V1};
use ovg_core::Timestamp;
use serde_json::{json, Value};
use sqlx::Row;
use uuid::Uuid;

use super::{db_error, CommitRequest, EditError, EditOperation, EditScope, Permission};

const MAX_OPERATIONS: usize = 2000;
const MAX_BYTES: usize = 4 * 1024 * 1024;

/// Any draft change invalidates a review given to an earlier draft.
const RESET_REVIEW: &str = "review_status='none', reviewer_user_id=NULL, \
    reviewed_draft_revision=NULL, reviewed_content_revision=NULL, review_note='', \
    reviewed_at=NULL";

fn not_found() -> EditError {
    EditError::detail(404, "branch not found")
}

fn decode_operations(raw: &Value) -> Result<Vec<EditOperation>, EditError> {
    let ops: Vec<EditOperation> = serde_json::from_value(raw.clone())
        .map_err(|_| EditError::detail(422, "invalid branch operations"))?;
    if ops.len() > MAX_OPERATIONS {
        return Err(EditError::detail(422, "branch exceeds 2000 operations"));
    }
    Ok(ops)
}

fn clean_note(note: &str) -> Result<String, EditError> {
    let note = note.trim();
    if note.chars().count() > 500 || note.chars().any(|c| c.is_control() && c != '\n') {
        return Err(EditError::detail(422, "invalid note"));
    }
    Ok(note.to_owned())
}

struct Branch {
    source_id: Uuid,
    base_content_revision: String,
    base_schema_revision: Option<String>,
    status: String,
    operations: Value,
    draft_revision: i32,
    created_by: Uuid,
    owner_id: Uuid,
    merged_changeset_id: Option<Uuid>,
    review_required: bool,
    reviewer: Option<Uuid>,
    review_status: String,
    reviewed_draft_revision: Option<i32>,
    reviewed_content_revision: Option<String>,
    /// Source CRS recorded at creation (migration 0070).
    stored_crs: Option<i32>,
    /// Reserved (migration 0070): recorded at creation, never enforced or exposed. A project's
    /// permission epoch moves on any grant change, so rejecting merges on it would block
    /// unrelated work; merge re-checks the caller's and reviewer's live authority instead.
    #[allow(dead_code)]
    permission_epoch: Option<i64>,
}

/// The native-CRS acknowledgement a save, re-pin or merge sends to the normal commit.
/// The caller must declare the CRS its draft geometry is in: for an extended native VN-2000
/// source XY is easting/northing in metres, and only the client knows whether it authored it
/// that way, so the server never supplies the acknowledgement itself. The declaration must
/// equal BOTH the CRS the branch was created under and the source's current CRS. Fails closed
/// when those two differ or either is unknown. Other sources keep the old contract: no
/// declaration is accepted.
fn crs_acknowledgement(
    branch_crs: Option<i32>,
    source_crs: Option<i32>,
    declared: Option<i32>,
) -> Result<Option<i32>, EditError> {
    let (Some(branch), Some(source)) = (branch_crs, source_crs) else {
        return Err(crs_changed());
    };
    if branch != source {
        return Err(crs_changed());
    }
    let native = u32::try_from(branch)
        .ok()
        .is_some_and(ovg_core::crs::is_extended_native_vn2000);
    match (native, declared) {
        (true, Some(crs)) if crs == branch => Ok(Some(branch)),
        (true, _) => Err(EditError::validation(
            "NATIVE_CRS_ACK_REQUIRED",
            "declare the draft CRS (the layer's native EPSG); XY means easting/northing in metres",
        )),
        (false, None) => Ok(None),
        (false, Some(_)) => Err(EditError::validation(
            "UNSUPPORTED_CRS",
            "Native CRS acknowledgement is only for extended VN-2000 layers",
        )),
    }
}

fn crs_changed() -> EditError {
    EditError::conflict(
        "BRANCH_CRS_CHANGED",
        "the source CRS differs from the CRS the branch was created under; create a new branch",
    )
}

/// Who may merge and whether the recorded approval still covers this draft.
/// Pure so the policy is testable without a database; the reviewer's live
/// authority and the target revision are checked by the caller.
fn review_gate(b: &Branch, actor: Uuid, manager: bool) -> Result<(), EditError> {
    if !b.review_required {
        return Ok(());
    }
    if b.owner_id != actor && b.reviewer != Some(actor) && !manager {
        return Err(EditError::forbidden(
            "BRANCH_MERGE_FORBIDDEN",
            "only the branch owner, its reviewer or a project manager may merge a reviewed branch",
        ));
    }
    if b.review_status != "approved" || b.reviewed_draft_revision != Some(b.draft_revision) {
        return Err(EditError::conflict(
            "BRANCH_REVIEW_REQUIRED",
            "this branch needs an approval of the current draft before it can merge",
        ));
    }
    Ok(())
}

impl EditScope<'_> {
    /// Branch contents may include features outside a scoped member's grants,
    /// so only the owner/author and unrestricted editors may read or merge them.
    fn may_see(&self, b: &Branch) -> bool {
        b.created_by == self.actor_id || b.owner_id == self.actor_id || !self.scoped
    }

    async fn load_branch(&mut self, branch: Uuid, lock: bool) -> Result<Branch, EditError> {
        let sql = format!(
            "SELECT source_id, base_content_revision, base_schema_revision, status, operations,
                    draft_revision, created_by, owner_id, merged_changeset_id, review_required,
                    reviewer_user_id, review_status, reviewed_draft_revision,
                    reviewed_content_revision, stored_crs, permission_epoch
             FROM editing.data_branches
             WHERE organization_id=$1 AND project_id=$2 AND id=$3{}",
            if lock { " FOR UPDATE" } else { "" }
        );
        let row = sqlx::query(&sql)
            .bind(self.tx.organization_id())
            .bind(self.project_id)
            .bind(branch)
            .fetch_optional(&mut **self.tx.tx_mut())
            .await
            .map_err(db_error)?
            .ok_or_else(not_found)?;
        let b = Branch {
            source_id: row.try_get("source_id").map_err(db_error)?,
            base_content_revision: row.try_get("base_content_revision").map_err(db_error)?,
            base_schema_revision: row.try_get("base_schema_revision").map_err(db_error)?,
            status: row.try_get("status").map_err(db_error)?,
            operations: row.try_get("operations").map_err(db_error)?,
            draft_revision: row.try_get("draft_revision").map_err(db_error)?,
            created_by: row.try_get("created_by").map_err(db_error)?,
            owner_id: row.try_get("owner_id").map_err(db_error)?,
            merged_changeset_id: row.try_get("merged_changeset_id").map_err(db_error)?,
            review_required: row.try_get("review_required").map_err(db_error)?,
            reviewer: row.try_get("reviewer_user_id").map_err(db_error)?,
            review_status: row.try_get("review_status").map_err(db_error)?,
            reviewed_draft_revision: row.try_get("reviewed_draft_revision").map_err(db_error)?,
            reviewed_content_revision: row
                .try_get("reviewed_content_revision")
                .map_err(db_error)?,
            stored_crs: row.try_get("stored_crs").map_err(db_error)?,
            permission_epoch: row.try_get("permission_epoch").map_err(db_error)?,
        };
        if !self.may_see(&b) {
            return Err(not_found());
        }
        Ok(b)
    }

    /// Current (content revision, schema revision, lifecycle) of a source.
    async fn branch_source(
        &mut self,
        source: Uuid,
    ) -> Result<(String, Option<String>, String), EditError> {
        sqlx::query_as(
            "SELECT content_revision, schema_revision, lifecycle FROM spatial.data_sources
             WHERE organization_id=$1 AND project_id=$2 AND id=$3",
        )
        .bind(self.tx.organization_id())
        .bind(self.project_id)
        .bind(source)
        .fetch_optional(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)?
        .ok_or_else(|| EditError::detail(404, "data source not found"))
    }

    /// Current stored CRS of a source (None while it is not ready).
    async fn source_crs(&mut self, source: Uuid) -> Result<Option<i32>, EditError> {
        sqlx::query_scalar(
            "SELECT stored_crs FROM spatial.data_sources
             WHERE organization_id=$1 AND project_id=$2 AND id=$3",
        )
        .bind(self.tx.organization_id())
        .bind(self.project_id)
        .bind(source)
        .fetch_optional(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)?
        .ok_or_else(|| EditError::detail(404, "data source not found"))
    }

    fn require_owner(&self, b: &Branch) -> Result<(), EditError> {
        if b.owner_id != self.actor_id {
            return Err(EditError::detail(
                403,
                "only the branch owner can change its draft",
            ));
        }
        Ok(())
    }

    /// Owner, or a current project manager (authority is independent of edit).
    async fn require_owner_or_manager(&mut self, b: &Branch) -> Result<(), EditError> {
        if b.owner_id == self.actor_id || self.granted(Permission::Manage).await? {
            return Ok(());
        }
        Err(EditError::detail(
            403,
            "only the branch owner or a project manager can do this",
        ))
    }

    /// Create a branch pinned to the source's current content/schema revision
    /// (or an explicit base the caller reviewed).
    pub async fn create_branch(
        &mut self,
        source: Uuid,
        name: &str,
        base_content_revision: Option<&str>,
        require_review: bool,
    ) -> Result<Value, EditError> {
        self.authorize(Permission::Edit).await?;
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 160 || name.chars().any(char::is_control) {
            return Err(EditError::detail(422, "invalid branch name"));
        }
        let (content, schema, lifecycle) = self.branch_source(source).await?;
        if lifecycle != "active" {
            return Err(EditError::detail(422, "source is not editable"));
        }
        let crs = self
            .source_crs(source)
            .await?
            .ok_or_else(|| EditError::detail(422, "source has no stored CRS yet"))?;
        let (_, epoch, _) = self.event_counter().await?;
        let base = base_content_revision.unwrap_or(&content);
        if base.len() != 64 || !base.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(EditError::detail(422, "invalid base revision"));
        }
        let id = Uuid::new_v4();
        let now = Timestamp::now();
        sqlx::query(
            "INSERT INTO editing.data_branches(organization_id, project_id, id, source_id, name,
                 base_content_revision, base_schema_revision, created_by, owner_id,
                 created_by_display, review_required, stored_crs, permission_epoch,
                 created_at, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $8, $9, $10, $11, $12, $13, $13)",
        )
        .bind(self.tx.organization_id())
        .bind(self.project_id)
        .bind(id)
        .bind(source)
        .bind(name)
        .bind(base)
        .bind(&schema)
        .bind(self.actor_id)
        .bind(self.display_name.chars().take(200).collect::<String>())
        .bind(require_review)
        .bind(crs)
        .bind(epoch)
        .bind(now)
        .execute(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)?;
        self.audit_project(
            "editing.branch_created",
            "data_branch",
            id,
            json!({"source_id": source, "base_content_revision": base,
                   "review_required": require_review, "stored_crs": crs,
                   "permission_epoch": epoch}),
            now,
        )
        .await?;
        Ok(json!({"id": id, "source_id": source, "name": name,
                  "base_content_revision": base, "base_schema_revision": schema,
                  "status": "open", "draft_revision": 1,
                  "review_required": require_review, "stored_crs": crs}))
    }

    pub async fn list_branches(
        &mut self,
        source: Option<Uuid>,
        include_archived: bool,
    ) -> Result<Value, EditError> {
        self.authorize(Permission::Read).await?;
        let rows = sqlx::query(
            "SELECT id, source_id, name, base_content_revision, status, draft_revision,
                    jsonb_array_length(operations) AS operation_count, created_by, owner_id,
                    created_by_display, created_at, updated_at, merged_changeset_id,
                    review_required, review_status, reviewer_user_id, archived_at
             FROM editing.data_branches
             WHERE organization_id=$1 AND project_id=$2 AND ($3::uuid IS NULL OR source_id=$3)
               AND ((created_by=$4 OR owner_id=$4) OR NOT $5)
               AND ($6 OR archived_at IS NULL)
             ORDER BY updated_at DESC LIMIT 200",
        )
        .bind(self.tx.organization_id())
        .bind(self.project_id)
        .bind(source)
        .bind(self.actor_id)
        .bind(self.scoped)
        .bind(include_archived)
        .fetch_all(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)?;
        let items = rows
            .iter()
            .map(|r| {
                Ok::<_, sqlx::Error>(json!({
                    "id": r.try_get::<Uuid, _>("id")?,
                    "source_id": r.try_get::<Uuid, _>("source_id")?,
                    "name": r.try_get::<String, _>("name")?,
                    "base_content_revision": r.try_get::<String, _>("base_content_revision")?,
                    "status": r.try_get::<String, _>("status")?,
                    "draft_revision": r.try_get::<i32, _>("draft_revision")?,
                    "operation_count": r.try_get::<i32, _>("operation_count")?,
                    "created_by": r.try_get::<Uuid, _>("created_by")?,
                    "owner_id": r.try_get::<Uuid, _>("owner_id")?,
                    "created_by_display": r.try_get::<String, _>("created_by_display")?,
                    "created_at": r.try_get::<Timestamp, _>("created_at")?,
                    "updated_at": r.try_get::<Timestamp, _>("updated_at")?,
                    "merged_changeset_id": r.try_get::<Option<Uuid>, _>("merged_changeset_id")?,
                    "review_required": r.try_get::<bool, _>("review_required")?,
                    "review_status": r.try_get::<String, _>("review_status")?,
                    "reviewer_user_id": r.try_get::<Option<Uuid>, _>("reviewer_user_id")?,
                    "archived_at": r.try_get::<Option<Timestamp>, _>("archived_at")?,
                }))
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_error)?;
        Ok(json!({"items": items}))
    }

    pub async fn get_branch(&mut self, branch: Uuid) -> Result<Value, EditError> {
        self.authorize(Permission::Read).await?;
        let b = self.load_branch(branch, false).await?;
        Ok(json!({"id": branch, "source_id": b.source_id,
                  "base_content_revision": b.base_content_revision,
                  "base_schema_revision": b.base_schema_revision, "status": b.status,
                  "draft_revision": b.draft_revision, "operations": b.operations,
                  "created_by": b.created_by, "owner_id": b.owner_id,
                  "merged_changeset_id": b.merged_changeset_id,
                  "review_required": b.review_required, "review_status": b.review_status,
                  "reviewer_user_id": b.reviewer,
                  "reviewed_draft_revision": b.reviewed_draft_revision,
                  "reviewed_content_revision": b.reviewed_content_revision,
                  "stored_crs": b.stored_crs}))
    }

    /// Replace the draft (owner only), under the reviewed draft revision.
    /// The draft changes, so any review of the previous draft is cleared.
    pub async fn save_branch(
        &mut self,
        branch: Uuid,
        expected_draft_revision: i32,
        operations: &Value,
        acknowledge_native_crs: Option<i32>,
    ) -> Result<Value, EditError> {
        self.authorize(Permission::Edit).await?;
        let b = self.load_branch(branch, true).await?;
        self.require_owner(&b)?;
        if b.status != "open" {
            return Err(EditError::detail(409, "branch is not open"));
        }
        if b.draft_revision != expected_draft_revision {
            return Err(EditError::detail(409, "branch draft changed; reload it"));
        }
        let source_crs = self.source_crs(b.source_id).await?;
        crs_acknowledgement(b.stored_crs, source_crs, acknowledge_native_crs)?;
        decode_operations(operations)?;
        if serde_json::to_vec(operations).map_or(true, |v| v.len() > MAX_BYTES) {
            return Err(EditError::detail(422, "branch draft exceeds 4 MiB"));
        }
        let next = b.draft_revision + 1;
        sqlx::query(&format!(
            "UPDATE editing.data_branches SET operations=$4, draft_revision=$5, {RESET_REVIEW},
                 updated_at=now()
             WHERE organization_id=$1 AND project_id=$2 AND id=$3"
        ))
        .bind(self.tx.organization_id())
        .bind(self.project_id)
        .bind(branch)
        .bind(operations)
        .bind(next)
        .execute(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)?;
        Ok(json!({"id": branch, "draft_revision": next}))
    }

    /// Compare the branch with the current source: reuses the canonical
    /// conflict report (intervening edits on the same features, history
    /// continuity). A report grants nothing; merge re-checks atomically.
    pub async fn compare_branch(&mut self, branch: Uuid) -> Result<Value, EditError> {
        self.authorize(Permission::Read).await?;
        let b = self.load_branch(branch, false).await?;
        let ops = b.operations.as_array().cloned().unwrap_or_default();
        if ops.is_empty() {
            return Ok(json!({"id": branch, "operations": 0}));
        }
        let report = self
            .conflict_rebase(b.source_id, &b.base_content_revision, &ops)
            .await?;
        Ok(json!({"id": branch, "operations": ops.len(), "report": report}))
    }

    /// Re-pin the draft onto the current source revision. Only when no
    /// intervening changeset touched a draft feature, the schema is unchanged
    /// and the independent-features history/geometry proof passes; otherwise
    /// a 409 keeps the branch (and its draft) exactly as it was. The caller
    /// names the target revision it reviewed, so a source that moved since the
    /// compare is refused. Merge repeats every commit check.
    pub async fn update_branch_base(
        &mut self,
        branch: Uuid,
        expected_draft_revision: i32,
        expected_current_content_revision: &str,
        acknowledge_native_crs: Option<i32>,
    ) -> Result<Value, EditError> {
        self.authorize(Permission::Edit).await?;
        let b = self.load_branch(branch, true).await?;
        self.require_owner(&b)?;
        if b.status != "open" {
            return Err(EditError::detail(409, "branch is not open"));
        }
        if b.draft_revision != expected_draft_revision {
            return Err(EditError::detail(409, "branch draft changed; reload it"));
        }
        let (content, schema, lifecycle) = self.branch_source(b.source_id).await?;
        if lifecycle != "active" {
            return Err(EditError::detail(422, "source is not editable"));
        }
        if content != expected_current_content_revision {
            return Err(EditError::conflict(
                "BRANCH_TARGET_ADVANCED",
                "the source changed since it was compared; compare again",
            )
            .with_details(json!({"current_content_revision": content})));
        }
        if b.base_content_revision == content {
            return Ok(json!({"id": branch, "draft_revision": b.draft_revision,
                             "base_content_revision": content, "changed": false}));
        }
        if b.base_schema_revision != schema {
            return Err(EditError::conflict(
                "BRANCH_SCHEMA_CHANGED",
                "the source schema changed since the branch base; review field identities",
            )
            .with_details(json!({"current_content_revision": content,
                                 "draft_preserved": true})));
        }
        let ops = b.operations.as_array().cloned().unwrap_or_default();
        if ops.is_empty() {
            return Err(EditError::detail(422, "branch has no operations"));
        }
        let source_crs = self.source_crs(b.source_id).await?;
        let acknowledge = crs_acknowledgement(b.stored_crs, source_crs, acknowledge_native_crs)?;
        let report = self
            .conflict_rebase(b.source_id, &b.base_content_revision, &ops)
            .await?;
        if report["has_conflicts"].as_bool() != Some(false) {
            return Err(EditError::conflict(
                "BRANCH_REBASE_CONFLICT",
                "the branch conflicts with intervening changes; resolve them in the draft",
            )
            .with_details(json!({"current_content_revision": content,
                                     "conflicts": report["conflicts"],
                                     "draft_preserved": true})));
        }
        // Geometry/topology and constraint proof of the unchanged draft.
        self.prove_features_rebase(
            b.source_id,
            CommitRequest {
                operation_id: format!("branch-repin-{branch}"),
                base_content_revision: b.base_content_revision.clone(),
                base_schema_revision: schema.clone(),
                acknowledge_native_crs: acknowledge,
                lease_token: None,
                summary: String::new(),
                operations: decode_operations(&b.operations)?,
            },
        )
        .await?;
        let next = b.draft_revision + 1;
        sqlx::query(&format!(
            "UPDATE editing.data_branches SET base_content_revision=$4, base_schema_revision=$5,
                 rebased_from_content_revision=$6, draft_revision=$7, {RESET_REVIEW},
                 updated_at=now()
             WHERE organization_id=$1 AND project_id=$2 AND id=$3"
        ))
        .bind(self.tx.organization_id())
        .bind(self.project_id)
        .bind(branch)
        .bind(&content)
        .bind(&schema)
        .bind(&b.base_content_revision)
        .bind(next)
        .execute(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)?;
        self.audit_project(
            "editing.branch_rebased",
            "data_branch",
            branch,
            json!({"from_content_revision": b.base_content_revision,
                   "to_content_revision": content, "draft_revision": next}),
            Timestamp::now(),
        )
        .await?;
        Ok(json!({"id": branch, "draft_revision": next,
                  "base_content_revision": content, "changed": true}))
    }

    /// Ask a current unrestricted editor, other than the owner/author, to
    /// review exactly this draft. Review becomes mandatory for the branch.
    pub async fn request_branch_review(
        &mut self,
        branch: Uuid,
        expected_draft_revision: i32,
        reviewer: Uuid,
    ) -> Result<Value, EditError> {
        self.authorize(Permission::Edit).await?;
        let b = self.load_branch(branch, true).await?;
        self.require_owner(&b)?;
        if b.status != "open" {
            return Err(EditError::detail(409, "branch is not open"));
        }
        if b.draft_revision != expected_draft_revision {
            return Err(EditError::detail(409, "branch draft changed; reload it"));
        }
        if b.operations.as_array().is_none_or(Vec::is_empty) {
            return Err(EditError::detail(422, "branch has no operations"));
        }
        if reviewer == b.owner_id || reviewer == b.created_by {
            return Err(EditError::validation(
                "INVALID_REVIEWER",
                "the reviewer must be independent of the branch author",
            ));
        }
        if !self.eligible().await?.iter().any(|(id, _)| *id == reviewer) {
            return Err(EditError::validation(
                "INVALID_REVIEWER",
                "reviewer must have current unrestricted project edit eligibility",
            ));
        }
        sqlx::query(
            "UPDATE editing.data_branches SET review_required=true, review_status='pending',
                 reviewer_user_id=$4, reviewed_draft_revision=$5, reviewed_content_revision=NULL,
                 review_note='', reviewed_at=NULL, updated_at=now()
             WHERE organization_id=$1 AND project_id=$2 AND id=$3",
        )
        .bind(self.tx.organization_id())
        .bind(self.project_id)
        .bind(branch)
        .bind(reviewer)
        .bind(expected_draft_revision)
        .execute(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)?;
        self.audit_project(
            "editing.branch_review_requested",
            "data_branch",
            branch,
            json!({"reviewer_user_id": reviewer, "draft_revision": expected_draft_revision}),
            Timestamp::now(),
        )
        .await?;
        Ok(
            json!({"id": branch, "review_status": "pending", "reviewer_user_id": reviewer,
                  "draft_revision": expected_draft_revision}),
        )
    }

    /// The assigned reviewer decides on the exact draft; an approval records
    /// the target revision it was given against.
    pub async fn decide_branch_review(
        &mut self,
        branch: Uuid,
        decision: &str,
        note: &str,
    ) -> Result<Value, EditError> {
        self.authorize(Permission::Edit).await?;
        if !matches!(decision, "approved" | "changes_requested") {
            return Err(EditError::validation(
                "VALIDATION_ERROR",
                "decision must be 'approved' or 'changes_requested'",
            ));
        }
        let note = clean_note(note)?;
        if self.credential_id.is_some() {
            return Err(EditError::forbidden(
                "FORBIDDEN",
                "only the assigned current reviewer may decide",
            ));
        }
        let b = self.load_branch(branch, true).await?;
        if b.reviewer != Some(self.actor_id)
            || b.owner_id == self.actor_id
            || b.created_by == self.actor_id
        {
            return Err(EditError::forbidden(
                "FORBIDDEN",
                "only the assigned current reviewer may decide",
            ));
        }
        if b.status != "open" || b.review_status != "pending" {
            return Err(EditError::conflict(
                "REVIEW_ALREADY_DECIDED",
                "no pending review on an open branch",
            ));
        }
        let actor = self.actor_id;
        if !self.eligible().await?.iter().any(|(id, _)| *id == actor) {
            return Err(EditError::forbidden(
                "FORBIDDEN",
                "reviewer lost unrestricted project edit eligibility",
            ));
        }
        if b.reviewed_draft_revision != Some(b.draft_revision) {
            return Err(EditError::conflict(
                "BRANCH_REVIEW_STALE",
                "the draft changed after the review was requested",
            ));
        }
        let (content, _, _) = self.branch_source(b.source_id).await?;
        sqlx::query(
            "UPDATE editing.data_branches SET review_status=$4, reviewed_content_revision=$5,
                 review_note=$6, reviewed_at=now(), updated_at=now()
             WHERE organization_id=$1 AND project_id=$2 AND id=$3",
        )
        .bind(self.tx.organization_id())
        .bind(self.project_id)
        .bind(branch)
        .bind(decision)
        .bind(&content)
        .bind(&note)
        .execute(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)?;
        self.audit_project(
            "editing.branch_review_decided",
            "data_branch",
            branch,
            json!({"decision": decision, "draft_revision": b.draft_revision,
                   "reviewed_content_revision": content}),
            Timestamp::now(),
        )
        .await?;
        Ok(json!({"id": branch, "review_status": decision,
                  "reviewed_content_revision": content}))
    }

    /// Terminal rejection by the assigned reviewer or a project manager.
    pub async fn reject_branch(&mut self, branch: Uuid, note: &str) -> Result<(), EditError> {
        self.authorize(Permission::Edit).await?;
        let note = clean_note(note)?;
        let b = self.load_branch(branch, true).await?;
        if b.status != "open" {
            return Err(EditError::detail(409, "branch is not open"));
        }
        let assigned = b.reviewer == Some(self.actor_id)
            && b.review_status == "pending"
            && self.credential_id.is_none();
        if !assigned && !self.granted(Permission::Manage).await? {
            return Err(EditError::detail(
                403,
                "only the assigned reviewer or a project manager can reject",
            ));
        }
        sqlx::query(
            "UPDATE editing.data_branches SET status='rejected', rejected_at=now(),
                 review_note=$4, updated_at=now()
             WHERE organization_id=$1 AND project_id=$2 AND id=$3",
        )
        .bind(self.tx.organization_id())
        .bind(self.project_id)
        .bind(branch)
        .bind(&note)
        .execute(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)?;
        self.audit_project(
            "editing.branch_rejected",
            "data_branch",
            branch,
            json!({"draft_revision": b.draft_revision}),
            Timestamp::now(),
        )
        .await
    }

    pub async fn close_branch(&mut self, branch: Uuid) -> Result<(), EditError> {
        self.authorize(Permission::Edit).await?;
        let b = self.load_branch(branch, true).await?;
        self.require_owner_or_manager(&b).await?;
        if b.status != "open" {
            return Err(EditError::detail(409, "branch is not open"));
        }
        sqlx::query(
            "UPDATE editing.data_branches SET status='closed', closed_at=now(), updated_at=now()
             WHERE organization_id=$1 AND project_id=$2 AND id=$3",
        )
        .bind(self.tx.organization_id())
        .bind(self.project_id)
        .bind(branch)
        .execute(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)?;
        self.audit_project(
            "editing.branch_closed",
            "data_branch",
            branch,
            json!({"draft_revision": b.draft_revision}),
            Timestamp::now(),
        )
        .await
    }

    /// Reopen a closed or rejected branch. The draft revision advances and the
    /// review is cleared; the base is re-checked when the branch next merges.
    pub async fn reopen_branch(&mut self, branch: Uuid) -> Result<Value, EditError> {
        self.authorize(Permission::Edit).await?;
        let b = self.load_branch(branch, true).await?;
        self.require_owner_or_manager(&b).await?;
        if !matches!(b.status.as_str(), "closed" | "rejected") {
            return Err(EditError::detail(
                409,
                "only a closed or rejected branch reopens",
            ));
        }
        let (_, _, lifecycle) = self.branch_source(b.source_id).await?;
        if lifecycle != "active" {
            return Err(EditError::detail(422, "source is not editable"));
        }
        let next = b.draft_revision + 1;
        sqlx::query(&format!(
            "UPDATE editing.data_branches SET status='open', closed_at=NULL, rejected_at=NULL,
                 archived_at=NULL, draft_revision=$4, {RESET_REVIEW}, updated_at=now()
             WHERE organization_id=$1 AND project_id=$2 AND id=$3"
        ))
        .bind(self.tx.organization_id())
        .bind(self.project_id)
        .bind(branch)
        .bind(next)
        .execute(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)?;
        self.audit_project(
            "editing.branch_reopened",
            "data_branch",
            branch,
            json!({"from_status": b.status, "draft_revision": next}),
            Timestamp::now(),
        )
        .await?;
        Ok(json!({"id": branch, "status": "open", "draft_revision": next}))
    }

    /// Hide a finished branch from the default list. Nothing is deleted:
    /// history, receipt link and audit are retained.
    pub async fn archive_branch(&mut self, branch: Uuid) -> Result<(), EditError> {
        self.authorize(Permission::Edit).await?;
        let b = self.load_branch(branch, true).await?;
        self.require_owner_or_manager(&b).await?;
        if b.status == "open" {
            return Err(EditError::detail(
                409,
                "close or merge the branch before archiving",
            ));
        }
        sqlx::query(
            "UPDATE editing.data_branches SET archived_at=COALESCE(archived_at, now()),
                 updated_at=now()
             WHERE organization_id=$1 AND project_id=$2 AND id=$3",
        )
        .bind(self.tx.organization_id())
        .bind(self.project_id)
        .bind(branch)
        .execute(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)?;
        self.audit_project(
            "editing.branch_archived",
            "data_branch",
            branch,
            json!({"status": b.status}),
            Timestamp::now(),
        )
        .await
    }

    /// Hand an open branch to another unrestricted editor (project manager
    /// only). Ownership never widens access: the new owner is checked, the
    /// review is cleared and the change is audited.
    pub async fn transfer_branch(
        &mut self,
        branch: Uuid,
        new_owner: Uuid,
    ) -> Result<Value, EditError> {
        self.authorize(Permission::Edit).await?;
        if !self.granted(Permission::Manage).await? {
            return Err(EditError::detail(
                403,
                "only a project manager can transfer a branch",
            ));
        }
        let b = self.load_branch(branch, true).await?;
        if b.status != "open" {
            return Err(EditError::detail(409, "branch is not open"));
        }
        if !self
            .eligible()
            .await?
            .iter()
            .any(|(id, _)| *id == new_owner)
        {
            return Err(EditError::validation(
                "INVALID_OWNER",
                "the new owner must have current unrestricted project edit eligibility",
            ));
        }
        sqlx::query(&format!(
            "UPDATE editing.data_branches SET owner_id=$4, {RESET_REVIEW}, updated_at=now()
             WHERE organization_id=$1 AND project_id=$2 AND id=$3"
        ))
        .bind(self.tx.organization_id())
        .bind(self.project_id)
        .bind(branch)
        .bind(new_owner)
        .execute(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)?;
        self.audit_project(
            "editing.branch_transferred",
            "data_branch",
            branch,
            json!({"from_owner": b.owner_id, "to_owner": new_owner}),
            Timestamp::now(),
        )
        .await?;
        Ok(json!({"id": branch, "owner_id": new_owner}))
    }

    /// Merge through the normal commit. Same request and receipt on retry.
    /// `rebase` names a negotiated profile (candidate builds only); a reviewed
    /// branch rebases only while the target is still the revision the
    /// reviewer approved, so approval never covers unseen content.
    pub async fn merge_branch(
        &mut self,
        branch: Uuid,
        expected_draft_revision: i32,
        summary: &str,
        rebase: Option<&str>,
        acknowledge_native_crs: Option<i32>,
    ) -> Result<Value, EditError> {
        self.authorize(Permission::Edit).await?;
        let b = self.load_branch(branch, true).await?;
        if b.draft_revision != expected_draft_revision {
            return Err(EditError::detail(
                409,
                "branch draft changed; review it again",
            ));
        }
        if b.status == "merged" {
            // Lost acknowledgement: report the committed receipt, never re-run.
            return Ok(json!({"id": branch, "status": "merged",
                             "changeset_id": b.merged_changeset_id}));
        }
        if b.status != "open" {
            return Err(EditError::detail(409, "branch is not open"));
        }
        if rebase.is_some_and(|p| p != ATTRIBUTE_REBASE_V1 && p != FEATURE_REBASE_V1) {
            return Err(EditError::InvalidRequest);
        }
        let operations = decode_operations(&b.operations)?;
        if operations.is_empty() {
            return Err(EditError::detail(422, "branch has no operations"));
        }
        if b.review_required {
            let manager = b.owner_id != self.actor_id
                && b.reviewer != Some(self.actor_id)
                && self.granted(Permission::Manage).await?;
            review_gate(&b, self.actor_id, manager)?;
            let reviewer = b.reviewer.ok_or_else(|| {
                EditError::Internal("approved branch without reviewer".to_owned())
            })?;
            // The approver must still hold the authority they exercised.
            if !self.eligible().await?.iter().any(|(id, _)| *id == reviewer) {
                return Err(EditError::conflict(
                    "BRANCH_REVIEW_AUTHORITY_CHANGED",
                    "the reviewer no longer has review authority; request a new review",
                ));
            }
            if rebase.is_some() {
                let (content, _, _) = self.branch_source(b.source_id).await?;
                if b.reviewed_content_revision.as_deref() != Some(content.as_str()) {
                    return Err(EditError::conflict(
                        "BRANCH_REVIEW_STALE",
                        "the source changed after approval; request a new review",
                    )
                    .with_details(json!({"current_content_revision": content})));
                }
            }
        }
        // Fail closed on a CRS change or a missing/wrong CRS declaration before anything is
        // submitted (the rebase profiles still refuse the acknowledgement: WGS84 only).
        let source_crs = self.source_crs(b.source_id).await?;
        let acknowledge = crs_acknowledgement(b.stored_crs, source_crs, acknowledge_native_crs)?;
        let request = CommitRequest {
            operation_id: format!("branch-merge-{branch}-{}", b.draft_revision),
            base_content_revision: b.base_content_revision,
            base_schema_revision: b.base_schema_revision,
            acknowledge_native_crs: acknowledge,
            lease_token: None,
            summary: summary.chars().take(500).collect(),
            operations,
        };
        let changeset = match rebase {
            Some(ATTRIBUTE_REBASE_V1) => {
                self.commit_changeset_rebase_attributes_v1(b.source_id, request)
                    .await?
            }
            Some(_) => {
                self.commit_changeset_rebase_features_v1(b.source_id, request)
                    .await?
            }
            None => self.commit_changeset(b.source_id, request).await?,
        };
        let changeset_id = changeset
            .get("id")
            .and_then(Value::as_str)
            .and_then(|v| Uuid::parse_str(v).ok())
            .ok_or_else(|| EditError::Internal("merge receipt without changeset id".into()))?;
        sqlx::query(
            "UPDATE editing.data_branches SET status='merged', merged_changeset_id=$4,
                 merged_by=$5, merged_at=now(), updated_at=now()
             WHERE organization_id=$1 AND project_id=$2 AND id=$3",
        )
        .bind(self.tx.organization_id())
        .bind(self.project_id)
        .bind(branch)
        .bind(changeset_id)
        .bind(self.actor_id)
        .execute(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)?;
        self.audit_project(
            "editing.branch_merged",
            "data_branch",
            branch,
            json!({"changeset_id": changeset_id, "draft_revision": b.draft_revision,
                   "rebase_policy": rebase, "reviewer_user_id": b.reviewer}),
            Timestamp::now(),
        )
        .await?;
        Ok(
            json!({"id": branch, "status": "merged", "changeset_id": changeset_id,
                  "changeset": changeset}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn branch() -> Branch {
        Branch {
            source_id: Uuid::nil(),
            base_content_revision: "a".repeat(64),
            base_schema_revision: Some("b".repeat(64)),
            status: "open".to_owned(),
            operations: json!([]),
            draft_revision: 3,
            created_by: Uuid::from_u128(1),
            owner_id: Uuid::from_u128(1),
            merged_changeset_id: None,
            review_required: true,
            reviewer: Some(Uuid::from_u128(2)),
            review_status: "approved".to_owned(),
            reviewed_draft_revision: Some(3),
            reviewed_content_revision: Some("a".repeat(64)),
            stored_crs: Some(4326),
            permission_epoch: Some(1),
        }
    }

    #[test]
    fn branch_crs_must_match_the_source_and_native_crs_is_declared_by_the_client() {
        let code = |r: Result<Option<i32>, EditError>| match r {
            Err(EditError::Platform { code, .. }) => code,
            other => panic!("expected a coded error, got {other:?}"),
        };
        // WGS84 (any non-extended CRS): same CRS and no declaration keeps today's behaviour.
        assert_eq!(
            crs_acknowledgement(Some(4326), Some(4326), None).unwrap(),
            None
        );
        assert_eq!(
            code(crs_acknowledgement(Some(4326), Some(4326), Some(4326))),
            "UNSUPPORTED_CRS"
        );
        // A changed or unknown CRS on either side fails closed, whatever was declared.
        for (branch, source) in [
            (Some(4326), Some(3857)),
            (None, Some(4326)),
            (Some(4326), None),
            (None, None),
        ] {
            for declared in [None, branch, source] {
                assert_eq!(
                    code(crs_acknowledgement(branch, source, declared)),
                    "BRANCH_CRS_CHANGED"
                );
            }
        }
        // Extended native VN-2000: only the client's matching declaration is accepted, so a
        // WGS84 lon/lat draft (declared 4326, or nothing) is never committed as easting/northing.
        assert_eq!(
            crs_acknowledgement(Some(9210), Some(9210), Some(9210)).unwrap(),
            Some(9210)
        );
        for declared in [None, Some(4326), Some(9211)] {
            assert_eq!(
                code(crs_acknowledgement(Some(9210), Some(9210), declared)),
                "NATIVE_CRS_ACK_REQUIRED"
            );
        }
        // The branch and the source disagreeing is reported as a changed CRS first.
        assert_eq!(
            code(crs_acknowledgement(Some(9210), Some(9211), Some(9210))),
            "BRANCH_CRS_CHANGED"
        );
    }

    #[test]
    fn draft_operations_use_the_commit_operation_contract() {
        let ok = json!([{"op_type":"update","feature_id":"f1","properties":{"a":1}}]);
        assert_eq!(decode_operations(&ok).unwrap().len(), 1);
        for bad in [
            json!({"op_type":"update"}),
            json!([{"op_type":"rename","feature_id":"f1"}]),
            json!([{"feature_id":"f1"}]),
        ] {
            assert!(decode_operations(&bad).is_err(), "{bad}");
        }
        let many = Value::Array(vec![json!({"op_type":"delete","feature_id":"f"}); 2001]);
        assert!(decode_operations(&many).is_err());
    }

    #[test]
    fn reviewed_branch_merges_only_with_a_current_approval() {
        let (owner, reviewer, stranger) =
            (Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(9));
        let b = branch();
        assert!(review_gate(&b, owner, false).is_ok());
        assert!(review_gate(&b, reviewer, false).is_ok());
        assert!(review_gate(&b, stranger, true).is_ok());
        assert!(review_gate(&b, stranger, false).is_err());

        let mut edited = branch();
        edited.draft_revision = 4; // draft saved after the approval
        assert!(review_gate(&edited, owner, false).is_err());
        let mut pending = branch();
        pending.review_status = "pending".to_owned();
        assert!(review_gate(&pending, owner, false).is_err());
        let mut changes = branch();
        changes.review_status = "changes_requested".to_owned();
        assert!(review_gate(&changes, owner, false).is_err());

        let mut open_policy = branch();
        open_policy.review_required = false;
        open_policy.review_status = "none".to_owned();
        assert!(review_gate(&open_policy, stranger, false).is_ok());
    }

    #[test]
    fn notes_are_bounded_text() {
        assert_eq!(clean_note("  ok  ").unwrap(), "ok");
        assert!(clean_note(&"x".repeat(501)).is_err());
        assert!(clean_note("bad\u{7}").is_err());
    }
}
