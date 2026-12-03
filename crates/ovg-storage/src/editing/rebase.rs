//! SPEC 085 opt-in, bounded attribute-only rebase over the existing changeset
//! journal. This module is a storage adapter, not a second write path.
//! The caller holds the source's write lock and commits through commit_inner.

use std::collections::{HashMap, HashSet};

use ovg_core::collaboration::{merge_complete_attributes, revision_chain, AttributeMergeError};
use serde_json::{json, Map, Value};
use uuid::Uuid;

use super::{
    db_error, domain::typed_attributes, CommitRequest, EditError, EditOperation, EditScope,
    FieldDef, OpType,
};

use ovg_core::collaboration::{ATTRIBUTE_REBASE_V1, FEATURE_REBASE_V1};

/// Negotiated rebase profile. The policy name is bound into the receipt digest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Policy {
    /// Attribute-only updates with complete field snapshots, merged per field.
    Attributes,
    /// Whole operations on features untouched since the base; touched
    /// features fall back to the attribute merge or conflict.
    Features,
}

impl Policy {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Attributes => ATTRIBUTE_REBASE_V1,
            Self::Features => FEATURE_REBASE_V1,
        }
    }
}
pub const MAX_OPERATIONS: usize = 32;
const MAX_HISTORY: usize = 128;
const MAX_SNAPSHOTS: usize = 256;
const MAX_ATTRIBUTE_BYTES: usize = 32768;

fn revision_token(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(super) fn validate_request(request: &CommitRequest, policy: Policy) -> Result<(), EditError> {
    if policy == Policy::Features {
        return validate_feature_request(request);
    }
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

/// Same revision pins, bounds and identity rules; any operation type.
fn validate_feature_request(request: &CommitRequest) -> Result<(), EditError> {
    if !revision_token(&request.base_content_revision)
        || !request
            .base_schema_revision
            .as_deref()
            .is_some_and(revision_token)
        || request.acknowledge_native_crs.is_some()
        || !(1..=MAX_OPERATIONS).contains(&request.operations.len())
        || request.operations.iter().any(|op| {
            op.properties.as_ref().is_some_and(|p| {
                serde_json::to_vec(p).map_or(true, |bytes| bytes.len() > MAX_ATTRIBUTE_BYTES)
            })
        })
    {
        return Err(EditError::validation(
            "REBASE_PROFILE_UNSUPPORTED",
            "independent-features-v1 requires 1..32 operations, bounded field maps and explicit content/schema revisions",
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

fn require_complete_snapshot(
    raw: &Map<String, Value>,
    fields: &[FieldDef],
) -> Result<(), EditError> {
    if !complete(raw, fields) {
        return Err(EditError::validation(
            "REBASE_COMPLETE_SNAPSHOT_REQUIRED",
            "submit every pinned field ID; explicit null is distinct from an omitted field",
        ));
    }
    Ok(())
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
    /// Dispatch on the negotiated profile, after the source write lock.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn prepare_rebase(
        &mut self,
        policy: Policy,
        source: Uuid,
        request: &mut CommitRequest,
        current: &str,
        catalog: i64,
        schema: &str,
        fields: &[FieldDef],
    ) -> Result<(), EditError> {
        match policy {
            Policy::Attributes => {
                self.prepare_attribute_rebase(source, request, current, catalog, schema, fields)
                    .await
            }
            Policy::Features => {
                self.prepare_feature_rebase(source, request, current, catalog, schema, fields)
                    .await
            }
        }
    }

    /// Read-only proof that `request` would pass the independent-features
    /// history, schema and geometry checks against the current source (used to
    /// re-pin a branch). It writes nothing and grants no write authority: the
    /// real commit repeats every check under the source write lock.
    pub(super) async fn prove_features_rebase(
        &mut self,
        source: Uuid,
        mut request: CommitRequest,
    ) -> Result<(), EditError> {
        validate_request(&request, Policy::Features)?;
        let (crs, catalog, content, schema): (Option<i32>, i64, String, String) = sqlx::query_as(
            "SELECT stored_crs, catalog_revision, content_revision, schema_revision
             FROM spatial.data_sources
             WHERE organization_id=$1 AND project_id=$2 AND id=$3 FOR SHARE",
        )
        .bind(self.tx.organization_id())
        .bind(self.project_id)
        .bind(source)
        .fetch_optional(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)?
        .ok_or_else(|| EditError::not_found("data source not found"))?;
        if crs != Some(4326) {
            return Err(EditError::validation(
                "REBASE_PROFILE_UNSUPPORTED",
                "the feature rebase profile requires native WGS84",
            ));
        }
        let fields = self.load_fields(source).await?;
        if fields.iter().any(|f| f.schema_revision != schema) {
            return Err(EditError::conflict(
                "STALE_SCHEMA_REVISION",
                "source field schema does not match its current revision",
            ));
        }
        self.prepare_rebase(
            Policy::Features,
            source,
            &mut request,
            &content,
            catalog,
            &schema,
            &fields,
        )
        .await
    }

    /// Operations on features no intervening changeset touched are applied as
    /// submitted; the normal commit still enforces create/update/delete
    /// existence, typing, relations, leases and permissions. Touched features
    /// must be attribute-only updates with complete snapshots, merged by the
    /// attribute profile; anything else conflicts. A geometry change is only
    /// rebased when no intervening geometry change intersects it (shared
    /// boundaries/topology cannot be proven otherwise).
    async fn prepare_feature_rebase(
        &mut self,
        source: Uuid,
        request: &mut CommitRequest,
        current: &str,
        catalog: i64,
        schema: &str,
        fields: &[FieldDef],
    ) -> Result<(), EditError> {
        // The changeset writer interprets a provided field map as a replacement.
        for op in &request.operations {
            if let (OpType::Update, Some(raw)) = (op.op_type, op.properties.as_ref()) {
                require_complete_snapshot(raw, fields)?;
            }
        }
        if request.base_content_revision == current {
            return Ok(());
        }
        let chain = self
            .load_proven_journal(
                source,
                &request.base_content_revision,
                current,
                catalog,
                schema,
            )
            .await?;
        let organization = self.tx.organization_id();
        let project = self.project_id;
        let ids: Vec<String> = request
            .operations
            .iter()
            .map(|op| super::domain::validate_feature_id(&op.feature_id))
            .collect::<Result<_, _>>()?;
        let touched: HashSet<String> = sqlx::query_scalar::<_, String>(
            "SELECT DISTINCT o.feature_id FROM editing.changeset_operations o
             WHERE o.organization_id=$1 AND o.project_id=$2 AND o.changeset_id=ANY($3)
               AND o.feature_id=ANY(CAST($4 AS varchar[]))",
        )
        .bind(organization)
        .bind(project)
        .bind(&chain)
        .bind(&ids)
        .fetch_all(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)?
        .into_iter()
        .collect();
        // Proposed and current geometry of each geometry-changing operation on
        // an untouched feature, checked against intervening geometry changes.
        let mut probes: Vec<String> = Vec::new();
        let mut current_of: Vec<String> = Vec::new();
        for (op, id) in request.operations.iter().zip(&ids) {
            if touched.contains(id) {
                if op.op_type != OpType::Update || op.geometry.is_some() {
                    return Err(feature_conflict(
                        current,
                        id,
                        "the feature changed since the base; geometry or lifecycle edits need review",
                        Vec::new(),
                    ));
                }
                continue;
            }
            if let Some(geometry) = &op.geometry {
                probes
                    .push(serde_json::to_string(geometry).map_err(|_| EditError::InvalidRequest)?);
            }
            if op.op_type == OpType::Delete || op.geometry.is_some() {
                current_of.push(id.clone());
            }
        }
        if !probes.is_empty() || !current_of.is_empty() {
            let overlapping: bool = sqlx::query_scalar(
                "WITH mine AS (
                   SELECT ST_SetSRID(ST_GeomFromGeoJSON(j), 4326) AS g FROM unnest($4::text[]) j
                   UNION ALL
                   SELECT ST_SetSRID(f.geometry, 4326) FROM spatial.reference_features f
                   WHERE f.organization_id=$1 AND f.project_id=$2 AND f.source_id=$5
                     AND f.feature_id=ANY(CAST($6 AS varchar[])) AND f.geometry IS NOT NULL
                 ), theirs AS (
                   SELECT ST_GeomFromWKB(w, 4326) AS g
                   FROM editing.changeset_operations o,
                        LATERAL unnest(ARRAY[o.before_geometry_wkb, o.after_geometry_wkb]) w
                   WHERE o.organization_id=$1 AND o.project_id=$2 AND o.changeset_id=ANY($3)
                     AND o.before_geometry_wkb IS DISTINCT FROM o.after_geometry_wkb
                     AND w IS NOT NULL
                 )
                 SELECT EXISTS (SELECT 1 FROM mine m, theirs t WHERE ST_Intersects(m.g, t.g))",
            )
            .bind(organization)
            .bind(project)
            .bind(&chain)
            .bind(&probes)
            .bind(source)
            .bind(&current_of)
            .fetch_one(&mut **self.tx.tx_mut())
            .await
            .map_err(|_| EditError::validation("INVALID_GEOMETRY", "invalid rebase geometry"))?;
            if overlapping {
                return Err(EditError::conflict(
                    "REBASE_TOPOLOGY_UNPROVEN",
                    "an intervening geometry change touches this edit; review it against the current data",
                )
                .with_details(json!({
                    "current_content_revision": current,
                    "draft_preserved": true
                })));
            }
        }
        // Touched attribute-only updates: the per-field merge, in place.
        let touched_at: Vec<usize> = ids
            .iter()
            .enumerate()
            .filter(|(_, id)| touched.contains(*id))
            .map(|(i, _)| i)
            .collect();
        if touched_at.is_empty() {
            return Ok(());
        }
        for &i in &touched_at {
            let raw = request.operations[i]
                .properties
                .as_ref()
                .ok_or(EditError::InvalidRequest)?;
            typed_attributes(Some(raw), fields)?;
        }
        let mut operations = std::mem::take(&mut request.operations);
        let mut subset = Vec::with_capacity(touched_at.len());
        for &i in touched_at.iter().rev() {
            subset.push(operations.remove(i));
        }
        subset.reverse();
        let merged = self
            .merge_attribute_operations(source, &mut subset, current, fields, &chain)
            .await;
        for (&i, op) in touched_at.iter().zip(subset) {
            operations.insert(i, op);
        }
        request.operations = operations;
        merged
    }

    /// Called only after the normal source FOR UPDATE lock, replay lookup,
    /// readiness, CRS, and schema validation. Never writes directly.
    async fn prepare_attribute_rebase(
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
            require_complete_snapshot(raw, fields)?;
            // Check the client's original intent even if the source is current.
            typed_attributes(Some(raw), fields)?;
        }
        if request.base_content_revision == current {
            return Ok(());
        }
        let chain = self
            .load_proven_journal(
                source,
                &request.base_content_revision,
                current,
                catalog,
                schema,
            )
            .await?;
        self.merge_attribute_operations(source, &mut request.operations, current, fields, &chain)
            .await
    }

    async fn load_proven_journal(
        &mut self,
        source: Uuid,
        base: &str,
        current: &str,
        catalog: i64,
        schema: &str,
    ) -> Result<Vec<Uuid>, EditError> {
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
        let chain = prove_history(&history, current, base, catalog, schema)?;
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
        Ok(chain)
    }

    async fn merge_attribute_operations(
        &mut self,
        source: Uuid,
        operations: &mut [EditOperation],
        current: &str,
        fields: &[FieldDef],
        chain: &[Uuid],
    ) -> Result<(), EditError> {
        let organization = self.tx.organization_id();
        let project = self.project_id;
        let ids: Vec<String> = operations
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
        .bind(organization).bind(project).bind(source).bind(chain).bind(&ids)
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

        for (op, id) in operations.iter_mut().zip(ids) {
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
    fn feature_profile_accepts_whole_operations_with_the_same_pins() {
        let decode = |v: Value| serde_json::from_value::<CommitRequest>(v).unwrap();
        let body = json!({
            "operation_id":"test-op",
            "base_content_revision":"a".repeat(64),
            "base_schema_revision":"b".repeat(64),
            "operations":[
                {"op_type":"create","feature_id":"n1","geometry":{"type":"Point","coordinates":[105,21]},"properties":{}},
                {"op_type":"update","feature_id":"f1","geometry":{"type":"Point","coordinates":[105.1,21]}},
                {"op_type":"delete","feature_id":"f2"}
            ]
        });
        assert!(validate_request(&decode(body.clone()), Policy::Features).is_ok());
        // The attribute profile keeps rejecting geometry and lifecycle edits.
        assert!(validate_request(&decode(body.clone()), Policy::Attributes).is_err());
        let mut unpinned = body.clone();
        unpinned
            .as_object_mut()
            .unwrap()
            .remove("base_schema_revision");
        assert!(validate_request(&decode(unpinned), Policy::Features).is_err());
        let mut duplicate = body;
        let copy = duplicate["operations"][2].clone();
        duplicate["operations"].as_array_mut().unwrap().push(copy);
        assert!(validate_request(&decode(duplicate), Policy::Features).is_err());
        assert_eq!(Policy::Features.name(), "independent-features-v1");
        assert_eq!(Policy::Attributes.name(), "independent-attributes-v1");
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
        assert!(validate_request(&decode(body.clone()), Policy::Attributes).is_ok());
        for (key, value) in [
            ("op_type", json!("delete")),
            ("geometry", json!({"type":"Point","coordinates":[0,0]})),
            ("properties", json!({})),
            ("feature_id", json!("bad/id")),
        ] {
            let mut bad = body.clone();
            bad["operations"][0][key] = value;
            assert!(validate_request(&decode(bad), Policy::Attributes).is_err());
        }
        let mut missing = body.clone();
        missing
            .as_object_mut()
            .unwrap()
            .remove("base_schema_revision");
        assert!(validate_request(&decode(missing), Policy::Attributes).is_err());
        let mut duplicate = body;
        let copy = duplicate["operations"][0].clone();
        duplicate["operations"].as_array_mut().unwrap().push(copy);
        assert!(validate_request(&decode(duplicate), Policy::Attributes).is_err());
    }
}
