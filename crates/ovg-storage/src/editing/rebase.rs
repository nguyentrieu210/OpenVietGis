//! SPEC 085 opt-in, bounded attribute-only rebase over the existing changeset
//! journal. This module is a storage adapter, not a second write path.
//! The caller holds the source's write lock and commits through commit_inner.

use std::collections::{HashMap, HashSet};

use ovg_core::collaboration::{merge_complete_attributes, revision_chain, AttributeMergeError};
use serde_json::{json, Map, Value};
use uuid::Uuid;

use super::{
    db_error, domain::typed_attributes, CommitRequest, EditError, EditScope, FieldDef, OpType,
};

pub(super) use ovg_core::collaboration::ATTRIBUTE_REBASE_V1 as REBASE_POLICY;
const MAX_OPERATIONS: usize = 32;
const MAX_HISTORY: usize = 128;
const MAX_SNAPSHOTS: usize = 256;
const MAX_ATTRIBUTE_BYTES: usize = 32768;

fn revision_token(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(super) fn validate_request(request: &CommitRequest) -> Result<(), EditError> {
    if !revision_token(&request.base_content_revision)
        || !request
            .base_schema_revision
            .as_deref()
            .is_some_and(revision_token)
        || request.acknowledge_native_crs.is_some()
        || !(1..=MAX_OPERATIONS).contains(&request.operations.len())
        || request.operations.iter().any(|op| {
            op.op_type != OpType::Update
                || op.geometry.is_some()
                || op.properties.as_ref().is_none_or(|p| {
                    p.is_empty()
                        || serde_json::to_vec(p)
                            .map_or(true, |bytes| bytes.len() > MAX_ATTRIBUTE_BYTES)
                })
        })
    {
        return Err(EditError::validation(
            "REBASE_PROFILE_UNSUPPORTED",
            "independent-attributes-v1 requires 1..32 attribute-only updates, complete bounded field snapshots and explicit content/schema revisions",
        ));
    }
    let mut seen = HashSet::new();
    for op in &request.operations {
        let id = super::domain::validate_feature_id(&op.feature_id)?;
        if !seen.insert(id) {
            return Err(EditError::validation(
                "DUPLICATE_FEATURE_OP",
                "duplicate feature in rebase request",
            ));
        }
    }
    Ok(())
}

fn blocked(current: &str, message: &'static str) -> EditError {
    EditError::conflict("REBASE_HISTORY_UNAVAILABLE", message).with_details(json!({
        "current_content_revision": current,
        "draft_preserved": true
    }))
}

fn feature_conflict(
    current: &str,
    feature_id: &str,
    reason: &'static str,
    fields: Vec<String>,
) -> EditError {
    EditError::conflict("FEATURE_REBASE_CONFLICT", reason).with_details(json!({
        "current_content_revision": current,
        "feature_id": feature_id,
        "fields": fields,
        "draft_preserved": true
    }))
}

fn complete(raw: &Map<String, Value>, fields: &[FieldDef]) -> bool {
    raw.len() == fields.len() && fields.iter().all(|f| raw.contains_key(&f.field_id))
}

fn canonical_snapshot(
    value: Option<&Value>,
    fields: &[FieldDef],
    current: &str,
) -> Result<Map<String, Value>, EditError> {
    let raw = value
        .and_then(Value::as_object)
        .filter(|p| complete(p, fields))
        .ok_or_else(|| blocked(current, "complete historical field snapshot unavailable"))?;
    typed_attributes(Some(raw), fields).map_err(|_| {
        blocked(
            current,
            "historical field snapshot does not match the pinned schema",
        )
    })
}

type HistoryRow = (Uuid, String, String, i64, i64, Option<String>);
type SnapshotRow = (String, String, bool, Option<Value>, Option<Value>);

fn prove_history(
    history: &[HistoryRow],
    current: &str,
    base: &str,
    catalog: i64,
    schema: &str,
) -> Result<Vec<Uuid>, EditError> {
    let links: Vec<_> = history
        .iter()
        .map(|r| (r.0, r.1.clone(), r.2.clone()))
        .collect();
    let chain = revision_chain(current, base, &links, MAX_HISTORY)
        .ok_or_else(|| blocked(current, "cannot prove a continuous bounded edit history"))?;
    let mut expected = catalog;
    for step in history.iter().take(chain.len()) {
        if step.4 != expected
            || step.3.checked_add(1) != Some(step.4)
            || step.5.as_deref() != Some(schema)
        {
            return Err(blocked(
                current,
                "catalog or schema changed outside the proven edit history",
            ));
        }
        expected = step.3;
    }
    Ok(chain)
}

impl EditScope<'_> {
    /// Called only after the normal source FOR UPDATE lock, replay lookup,
    /// readiness, CRS, and schema validation. Never writes directly.
    pub(super) async fn prepare_attribute_rebase(
        &mut self,
        source: Uuid,
        request: &mut CommitRequest,
        current: &str,
        catalog: i64,
        schema: &str,
        fields: &[FieldDef],
    ) -> Result<(), EditError> {
        for op in &request.operations {
            let raw = op.properties.as_ref().ok_or(EditError::InvalidRequest)?;
            if !complete(raw, fields) {
                return Err(EditError::validation(
                    "REBASE_COMPLETE_SNAPSHOT_REQUIRED",
                    "submit every pinned field ID; explicit null is distinct from an omitted field",
                ));
            }
            // Check the client's original intent even if the source is current.
            typed_attributes(Some(raw), fields)?;
        }
        if request.base_content_revision == current {
            return Ok(());
        }

        let organization = self.tx.organization_id();
        let project = self.project_id;
        let history: Vec<HistoryRow> = sqlx::query_as(
            "SELECT c.id, c.base_content_revision, c.resulting_content_revision,
                    c.base_catalog_revision, c.resulting_catalog_revision,
                    a.metadata->>'base_schema_revision'
             FROM editing.changesets c
             LEFT JOIN audit.audit_events a
               ON a.organization_id=c.organization_id AND a.id=c.audit_event_id
             WHERE c.organization_id=$1 AND c.project_id=$2 AND c.source_id=$3
             ORDER BY c.resulting_catalog_revision DESC LIMIT 129",
        )
        .bind(organization)
        .bind(project)
        .bind(source)
        .fetch_all(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)?;
        let chain = prove_history(
            &history,
            current,
            &request.base_content_revision,
            catalog,
            schema,
        )?;
        // An absent journal row must never masquerade as an untouched
        // feature. Check operation count and ordinal range for each step.
        let complete_journal: bool = sqlx::query_scalar(
            "SELECT NOT EXISTS (
                SELECT 1 FROM editing.changesets c
                LEFT JOIN LATERAL (
                    SELECT count(*) AS n, min(o.ordinal) AS first, max(o.ordinal) AS last
                    FROM editing.changeset_operations o
                    WHERE o.organization_id=c.organization_id AND o.project_id=c.project_id
                      AND o.changeset_id=c.id
                ) j ON true
                WHERE c.organization_id=$1 AND c.project_id=$2 AND c.source_id=$3
                  AND c.id=ANY($4)
                  AND (j.n<>c.operation_count OR j.first IS DISTINCT FROM 0
                       OR j.last IS DISTINCT FROM c.operation_count-1)
            )",
        )
        .bind(organization)
        .bind(project)
        .bind(source)
        .bind(&chain)
        .fetch_one(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)?;
        if !complete_journal {
            return Err(blocked(
                current,
                "intervening changeset journal is incomplete",
            ));
        }

        let ids: Vec<String> = request
            .operations
            .iter()
            .map(|op| super::domain::validate_feature_id(&op.feature_id))
            .collect::<Result<_, _>>()?;

        // Load only the touched features' snapshots, with a strict bound on
        // both row count and logical (uncompressed) JSON size. Geometry is
        // compared inside PostGIS and is never loaded into the merge kernel.
        let snapshots: Vec<SnapshotRow> = sqlx::query_as(
            "SELECT o.feature_id, o.op_type,
                    o.before_geometry_wkb IS NOT DISTINCT FROM o.after_geometry_wkb,
                    CASE WHEN octet_length(o.before_properties::text) <= 32768 THEN o.before_properties END,
                    CASE WHEN octet_length(o.after_properties::text) <= 32768 THEN o.after_properties END
             FROM editing.changeset_operations o
             JOIN editing.changesets c ON c.organization_id=o.organization_id
               AND c.project_id=o.project_id AND c.id=o.changeset_id
             WHERE o.organization_id=$1 AND o.project_id=$2 AND c.source_id=$3
               AND o.changeset_id=ANY($4) AND o.feature_id=ANY(CAST($5 AS varchar[]))
             ORDER BY c.resulting_catalog_revision, o.ordinal LIMIT 257",
        )
        .bind(organization).bind(project).bind(source).bind(&chain).bind(&ids)
        .fetch_all(&mut **self.tx.tx_mut()).await.map_err(db_error)?;
        if snapshots.len() > MAX_SNAPSHOTS {
            return Err(blocked(current, "too many intervening feature snapshots"));
        }
        let mut by_feature: HashMap<String, Vec<SnapshotRow>> = HashMap::new();
        for snapshot in snapshots {
            by_feature
                .entry(snapshot.0.clone())
                .or_default()
                .push(snapshot);
        }

        let current_rows: Vec<(String, Option<Value>)> = sqlx::query_as(
            "SELECT feature_id,
                    CASE WHEN octet_length(attributes::text) <= 32768 THEN attributes END
             FROM spatial.reference_features
             WHERE organization_id=$1 AND project_id=$2 AND source_id=$3
               AND feature_id=ANY(CAST($4 AS varchar[]))",
        )
        .bind(organization)
        .bind(project)
        .bind(source)
        .bind(&ids)
        .fetch_all(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)?;
        let current_rows: HashMap<_, _> = current_rows.into_iter().collect();

        for (op, id) in request.operations.iter_mut().zip(ids) {
            let row = current_rows.get(&id).ok_or_else(|| {
                feature_conflict(
                    current,
                    &id,
                    "feature is absent from the current revision",
                    Vec::new(),
                )
            })?;
            let server = canonical_snapshot(row.as_ref(), fields, current)?;
            let base = if let Some(steps) = by_feature.get(&id) {
                let mut original = None;
                let mut previous = None;
                for (_, kind, same_geometry, before, after) in steps {
                    if kind != "update" || !same_geometry {
                        return Err(feature_conflict(current, &id,
                            "intervening geometry or feature lifecycle change requires explicit review", Vec::new()));
                    }
                    let before = canonical_snapshot(before.as_ref(), fields, current)?;
                    let after = canonical_snapshot(after.as_ref(), fields, current)?;
                    if previous.as_ref().is_some_and(|p| p != &before) {
                        return Err(blocked(
                            current,
                            "feature snapshot history is not continuous",
                        ));
                    }
                    if original.is_none() {
                        original = Some(before);
                    }
                    previous = Some(after);
                }
                if previous.as_ref() != Some(&server) {
                    return Err(blocked(
                        current,
                        "current feature differs from the proven journal",
                    ));
                }
                original.ok_or_else(|| blocked(current, "missing original feature snapshot"))?
            } else {
                server.clone()
            };
            let local = typed_attributes(op.properties.as_ref(), fields)?;
            let merged =
                merge_complete_attributes(&base, &local, &server).map_err(|error| match error {
                    AttributeMergeError::IncompleteSnapshot => {
                        blocked(current, "incomplete field identity")
                    }
                    AttributeMergeError::ConflictingFields(fields) => feature_conflict(
                        current,
                        &id,
                        "the same field was changed to a different value",
                        fields,
                    ),
                })?;
            op.properties = Some(merged);
        }
        // The original request base and payload remain bound to the audit digest.
        // Only the validated effective operations are changed; commit_inner uses
        // its locked current revision as the new changeset's parent.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_must_pin_catalog_schema_and_continuity() {
        let id = Uuid::new_v4();
        let older = Uuid::new_v4();
        let rows = vec![
            (id, "r2".into(), "r3".into(), 2, 3, Some("schema".into())),
            (older, "r1".into(), "r2".into(), 1, 2, Some("schema".into())),
        ];
        assert_eq!(
            prove_history(&rows, "r3", "r1", 3, "schema").unwrap(),
            vec![id, older]
        );
        assert!(prove_history(&rows, "r3", "r0", 3, "schema").is_err());
        assert!(prove_history(&rows, "r3", "r1", 4, "schema").is_err());
        assert!(prove_history(&rows, "r3", "r1", 3, "other-schema").is_err());
        let mut missing = rows;
        missing[1].5 = None;
        assert!(prove_history(&missing, "r3", "r1", 3, "schema").is_err());
    }

    #[test]
    fn request_rejects_geometry_delete_partial_schema_and_invalid_identity() {
        let body = json!({
            "operation_id":"test-op",
            "base_content_revision":"a".repeat(64),
            "base_schema_revision":"b".repeat(64),
            "operations":[{"op_type":"update","feature_id":"f1","properties":{"value":null}}]
        });
        let decode = |v: Value| serde_json::from_value::<CommitRequest>(v).unwrap();
        assert!(validate_request(&decode(body.clone())).is_ok());
        for (key, value) in [
            ("op_type", json!("delete")),
            ("geometry", json!({"type":"Point","coordinates":[0,0]})),
            ("properties", json!({})),
            ("feature_id", json!("bad/id")),
        ] {
            let mut bad = body.clone();
            bad["operations"][0][key] = value;
            assert!(validate_request(&decode(bad)).is_err());
        }
        let mut missing = body.clone();
        missing
            .as_object_mut()
            .unwrap()
            .remove("base_schema_revision");
        assert!(validate_request(&decode(missing)).is_err());
        let mut duplicate = body;
        let copy = duplicate["operations"][0].clone();
        duplicate["operations"].as_array_mut().unwrap().push(copy);
        assert!(validate_request(&decode(duplicate)).is_err());
    }
}
