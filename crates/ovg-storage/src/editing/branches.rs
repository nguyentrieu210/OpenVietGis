//! SPEC 085 §06B data branches. A branch stages draft operations against a
//! pinned base revision of one source; it never writes authoritative data.
//! Merge submits the draft through the normal `commit_changeset` (same
//! permission, scope, revision, schema/CRS, lease, history, outbox and
//! idempotent receipt), with an operation ID derived from the branch and
//! draft revision so a retried merge replays the same receipt. A stale base
//! is the normal 409 conflict; the branch stays open and nothing is written.

use chrono::Utc;
use serde_json::{json, Value};
use sqlx::Row;
use uuid::Uuid;

use super::{db_error, CommitRequest, EditError, EditOperation, EditScope, Permission};

const MAX_OPERATIONS: usize = 2000;
const MAX_BYTES: usize = 4 * 1024 * 1024;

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

struct Branch {
    source_id: Uuid,
    base_content_revision: String,
    base_schema_revision: Option<String>,
    status: String,
    operations: Value,
    draft_revision: i32,
    created_by: Uuid,
    merged_changeset_id: Option<Uuid>,
}

impl EditScope<'_> {
    /// Branch contents may include features outside a scoped member's grants,
    /// so only the author and unrestricted editors may read or merge them.
    fn may_see(&self, created_by: Uuid) -> bool {
        created_by == self.actor_id || !self.scoped
    }

    async fn load_branch(&mut self, branch: Uuid, lock: bool) -> Result<Branch, EditError> {
        let sql = format!(
            "SELECT source_id, base_content_revision, base_schema_revision, status, operations,
                    draft_revision, created_by, merged_changeset_id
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
            merged_changeset_id: row.try_get("merged_changeset_id").map_err(db_error)?,
        };
        if !self.may_see(b.created_by) {
            return Err(not_found());
        }
        Ok(b)
    }

    /// Create a branch pinned to the source's current content/schema revision
    /// (or an explicit base the caller reviewed).
    pub async fn create_branch(
        &mut self,
        source: Uuid,
        name: &str,
        base_content_revision: Option<&str>,
    ) -> Result<Value, EditError> {
        self.authorize(Permission::Edit).await?;
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 160 || name.chars().any(char::is_control) {
            return Err(EditError::detail(422, "invalid branch name"));
        }
        let state: Option<(String, Option<String>, String)> = sqlx::query_as(
            "SELECT content_revision, schema_revision, lifecycle FROM spatial.data_sources
             WHERE organization_id=$1 AND project_id=$2 AND id=$3",
        )
        .bind(self.tx.organization_id())
        .bind(self.project_id)
        .bind(source)
        .fetch_optional(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)?;
        let (content, schema, lifecycle) =
            state.ok_or_else(|| EditError::detail(404, "data source not found"))?;
        if lifecycle != "active" {
            return Err(EditError::detail(422, "source is not editable"));
        }
        let base = base_content_revision.unwrap_or(&content);
        if base.len() != 64 || !base.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(EditError::detail(422, "invalid base revision"));
        }
        let id = Uuid::new_v4();
        let now = Utc::now();
        sqlx::query(
            "INSERT INTO editing.data_branches(organization_id, project_id, id, source_id, name,
                 base_content_revision, base_schema_revision, created_by, created_by_display,
                 created_at, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $10)",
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
        .bind(now)
        .execute(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)?;
        self.audit_project(
            "editing.branch_created",
            "data_branch",
            id,
            json!({"source_id": source, "base_content_revision": base}),
            now,
        )
        .await?;
        Ok(json!({"id": id, "source_id": source, "name": name,
                  "base_content_revision": base, "base_schema_revision": schema,
                  "status": "open", "draft_revision": 1}))
    }

    pub async fn list_branches(&mut self, source: Option<Uuid>) -> Result<Value, EditError> {
        self.authorize(Permission::Read).await?;
        let rows = sqlx::query(
            "SELECT id, source_id, name, base_content_revision, status, draft_revision,
                    jsonb_array_length(operations) AS operation_count, created_by,
                    created_by_display, created_at, updated_at, merged_changeset_id
             FROM editing.data_branches
             WHERE organization_id=$1 AND project_id=$2 AND ($3::uuid IS NULL OR source_id=$3)
               AND (created_by=$4 OR NOT $5)
             ORDER BY updated_at DESC LIMIT 200",
        )
        .bind(self.tx.organization_id())
        .bind(self.project_id)
        .bind(source)
        .bind(self.actor_id)
        .bind(self.scoped)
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
                    "created_by_display": r.try_get::<String, _>("created_by_display")?,
                    "created_at": r.try_get::<chrono::DateTime<Utc>, _>("created_at")?,
                    "updated_at": r.try_get::<chrono::DateTime<Utc>, _>("updated_at")?,
                    "merged_changeset_id": r.try_get::<Option<Uuid>, _>("merged_changeset_id")?,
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
                  "created_by": b.created_by, "merged_changeset_id": b.merged_changeset_id}))
    }

    /// Replace the draft (author only), under the reviewed draft revision.
    pub async fn save_branch(
        &mut self,
        branch: Uuid,
        expected_draft_revision: i32,
        operations: &Value,
    ) -> Result<Value, EditError> {
        self.authorize(Permission::Edit).await?;
        let b = self.load_branch(branch, true).await?;
        if b.created_by != self.actor_id {
            return Err(EditError::detail(
                403,
                "only the branch author can change its draft",
            ));
        }
        if b.status != "open" {
            return Err(EditError::detail(409, "branch is not open"));
        }
        if b.draft_revision != expected_draft_revision {
            return Err(EditError::detail(409, "branch draft changed; reload it"));
        }
        decode_operations(operations)?;
        if serde_json::to_vec(operations).map_or(true, |v| v.len() > MAX_BYTES) {
            return Err(EditError::detail(422, "branch draft exceeds 4 MiB"));
        }
        let next = b.draft_revision + 1;
        sqlx::query(
            "UPDATE editing.data_branches SET operations=$4, draft_revision=$5, updated_at=now()
             WHERE organization_id=$1 AND project_id=$2 AND id=$3",
        )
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

    pub async fn close_branch(&mut self, branch: Uuid) -> Result<(), EditError> {
        self.authorize(Permission::Edit).await?;
        let b = self.load_branch(branch, true).await?;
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
            Utc::now(),
        )
        .await
    }

    /// Merge through the normal commit. Same request and receipt on retry.
    pub async fn merge_branch(
        &mut self,
        branch: Uuid,
        expected_draft_revision: i32,
        summary: &str,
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
        let operations = decode_operations(&b.operations)?;
        if operations.is_empty() {
            return Err(EditError::detail(422, "branch has no operations"));
        }
        let request = CommitRequest {
            operation_id: format!("branch-merge-{branch}-{}", b.draft_revision),
            base_content_revision: b.base_content_revision,
            base_schema_revision: b.base_schema_revision,
            acknowledge_native_crs: None,
            summary: summary.chars().take(500).collect(),
            operations,
        };
        let changeset = self.commit_changeset(b.source_id, request).await?;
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
            json!({"changeset_id": changeset_id, "draft_revision": b.draft_revision}),
            Utc::now(),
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
}
