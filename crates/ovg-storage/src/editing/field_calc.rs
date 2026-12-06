//! SPEC 092 FR-012: server-side field calculation with the shared expression engine,
//! including the PostGIS geometry variables ($area, $length, ...). Up to 20 000 features are
//! written as ordinary changesets of at most `COMMIT_MAX_OPERATIONS` updates, all inside the
//! caller's transaction, so data rules, leases, history and audit apply exactly as for any
//! other edit and a failure leaves nothing behind.

use std::collections::{BTreeMap, BTreeSet};

use ovg_core::expr;
use ovg_core::Timestamp;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use uuid::Uuid;

use super::domain::{py_eq, validate_operation_id, EditError, EditOperation, OpType};
use super::rules::{evaluation_attributes, metrics_of, stored, GEOGRAPHY_SQL, METRICS_SQL};
use super::COMMIT_MAX_OPERATIONS;
use super::{db_error, get, gis_denied, CommitRequest, EditScope, Permission};

/// Most features one field calculation may read and change.
pub const FIELD_CALC_MAX_FEATURES: usize = 20_000;
/// Preview rows and evaluation errors returned.
const LISTED: usize = 50;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldCalculation {
    /// Operation ID of the first changeset; later ones append `.1`, `.2`, ...
    pub operation_id: String,
    pub base_content_revision: String,
    pub base_schema_revision: String,
    pub field: String,
    pub expression: String,
    /// Features to calculate; absent means every feature of the source.
    #[serde(default)]
    pub feature_ids: Option<Vec<String>>,
    #[serde(default)]
    pub acknowledge_native_crs: Option<i32>,
    /// Evaluate and preview only; nothing is written.
    #[serde(default)]
    pub dry_run: bool,
}

/// (feature_id, old value, new value, full attributes after the change)
type Change = (String, Value, Value, Map<String, Value>);

impl EditScope<'_> {
    pub async fn calculate_field(
        &mut self,
        source_id: Uuid,
        request: FieldCalculation,
    ) -> Result<Value, EditError> {
        self.authorize(Permission::Edit).await?;
        if self.scoped {
            // Scoped accounts edit through per-feature changesets, where every feature is
            // checked against their GIS rules.
            return Err(gis_denied());
        }
        let op_id = validate_operation_id(&request.operation_id)?;
        if op_id.len() > 120 {
            return Err(EditError::validation(
                "INVALID_OPERATION_ID",
                "operation_id of a field calculation must be at most 120 characters",
            ));
        }
        let fields = self.load_fields(source_id).await?;
        let target = fields
            .iter()
            .position(|f| f.field_id == request.field)
            .ok_or_else(|| {
                EditError::validation(
                    "FIELD_NOT_FOUND",
                    format!("trường '{}' không có trong schema hiện tại", request.field),
                )
            })?;
        // The commit would overwrite every calculated value with the rule's, so the preview and
        // count would not be what is stored.
        let rules = self.source_rules(source_id, &fields).await?;
        if let Some(rule) = rules.as_ref().and_then(|r| r.calculated_by(&request.field)) {
            return Err(EditError::validation(
                "FIELD_CALCULATED_BY_RULE",
                format!(
                    "trường '{}' do quy tắc tính toán '{rule}' tự tính mỗi khi lưu; sửa hoặc bỏ quy tắc đó thay vì tính trường",
                    request.field
                ),
            ));
        }
        let names: Vec<String> = fields.iter().map(|f| f.field_id.clone()).collect();
        let ast = expr::parse(&request.expression, Some(&names))
            .map_err(|e| EditError::validation("INVALID_EXPRESSION", e.0))?;
        let wanted: Option<BTreeSet<&str>> = request
            .feature_ids
            .as_ref()
            .map(|ids| ids.iter().map(String::as_str).collect());
        if wanted
            .as_ref()
            .is_some_and(|w| w.is_empty() || w.len() > FIELD_CALC_MAX_FEATURES)
        {
            return Err(EditError::validation(
                "FIELD_CALCULATION_TOO_LARGE",
                format!("chọn 1–{FIELD_CALC_MAX_FEATURES} đối tượng"),
            ));
        }
        let ids: Option<Vec<String>> = wanted
            .as_ref()
            .map(|w| w.iter().map(|id| (*id).to_owned()).collect());
        let geometry = ast.uses_geometry();
        let sql = format!(
            "SELECT f.feature_id, f.attributes{} FROM spatial.reference_features f {}
             WHERE f.organization_id=$1 AND f.project_id=$2 AND f.source_id=$3
               AND ($4::text[] IS NULL OR f.feature_id = ANY($4))
             ORDER BY f.feature_id LIMIT $5",
            if geometry {
                format!(", {}", METRICS_SQL.replace("{g}", "f.geometry"))
            } else {
                String::new()
            },
            if geometry {
                GEOGRAPHY_SQL.replace("{g}", "f.geometry")
            } else {
                String::new()
            },
        );
        let rows = sqlx::query(&sql)
            .bind(self.organization_id())
            .bind(self.project_id())
            .bind(source_id)
            .bind(&ids)
            .bind(FIELD_CALC_MAX_FEATURES as i64 + 1)
            .fetch_all(&mut **self.tx_mut())
            .await
            .map_err(db_error)?;
        if rows.len() > FIELD_CALC_MAX_FEATURES {
            return Err(EditError::validation(
                "FIELD_CALCULATION_TOO_LARGE",
                format!(
                    "lớp có hơn {FIELD_CALC_MAX_FEATURES} đối tượng; chọn hoặc lọc bớt rồi tính"
                ),
            ));
        }
        if wanted.as_ref().is_some_and(|w| w.len() != rows.len()) {
            return Err(EditError::not_found("feature not found"));
        }
        let now = expr::now_rfc3339(Timestamp::now().into());
        let no_metrics = BTreeMap::new();
        let (mut changes, mut errors, mut failed): (Vec<Change>, Vec<Value>, usize) =
            (Vec::new(), Vec::new(), 0);
        for row in &rows {
            let feature_id: String = get(row, "feature_id")?;
            let Value::Object(attrs) = get::<Value>(row, "attributes")? else {
                return Err(EditError::Internal(
                    "feature attributes are not an object".into(),
                ));
            };
            let metrics = if geometry {
                Some(metrics_of(row)?)
            } else {
                None
            };
            let values = evaluation_attributes(&attrs, &fields);
            let context = expr::Context {
                attrs: &values,
                geometry: Some(metrics.as_ref().unwrap_or(&no_metrics)),
                now: Some(&now),
            };
            match expr::evaluate(&ast, &context)
                .map_err(|e| e.0)
                .and_then(|v| stored(v, &fields[target]))
            {
                Ok(value) => {
                    let old = attrs.get(&request.field).cloned().unwrap_or(Value::Null);
                    if !py_eq(&old, &value) {
                        let mut after = attrs.clone();
                        after.insert(request.field.clone(), value.clone());
                        changes.push((feature_id, old, value, after));
                    }
                }
                Err(message) => {
                    failed += 1;
                    if errors.len() < LISTED {
                        errors.push(json!({"feature_id": feature_id, "message": message}));
                    }
                }
            }
        }
        let preview: Vec<Value> = changes
            .iter()
            .take(LISTED)
            .map(|(id, old, new, _)| json!({"feature_id": id, "old": old, "new": new}))
            .collect();
        let summary = json!({
            "source_id": source_id, "field": request.field, "scanned": rows.len(),
            "changed": changes.len(), "failed": failed, "errors": errors, "preview": preview,
        });
        if request.dry_run {
            return Ok(summary);
        }
        if failed > 0 {
            return Err(EditError::validation(
                "FIELD_CALCULATION_FAILED",
                format!("{failed} đối tượng không tính được; chưa ghi thay đổi nào"),
            )
            .with_details(json!({"errors": errors, "draft_preserved": true})));
        }
        let total = changes.len().div_ceil(COMMIT_MAX_OPERATIONS);
        let label: String = request.expression.chars().take(200).collect();
        let mut base = request.base_content_revision;
        let mut changesets = Vec::with_capacity(total);
        for (index, chunk) in changes.chunks(COMMIT_MAX_OPERATIONS).enumerate() {
            let operations = chunk
                .iter()
                .map(|(feature_id, _, _, after)| EditOperation {
                    op_type: OpType::Update,
                    feature_id: feature_id.clone(),
                    geometry: None,
                    properties: Some(after.clone()),
                    expected_feature_revision: None,
                })
                .collect();
            let commit = CommitRequest {
                operation_id: if index == 0 {
                    op_id.clone()
                } else {
                    format!("{op_id}.{index}")
                },
                base_content_revision: base.clone(),
                base_schema_revision: Some(request.base_schema_revision.clone()),
                acknowledge_native_crs: request.acknowledge_native_crs,
                lease_token: None,
                summary: format!(
                    "Tính trường {} = {label} ({}/{total})",
                    request.field,
                    index + 1
                ),
                operations,
            };
            let receipt = self
                .commit_inner(source_id, commit, None, false, None)
                .await?;
            base = receipt["resulting_content_revision"]
                .as_str()
                .ok_or_else(|| EditError::Internal("receipt without content revision".into()))?
                .to_owned();
            changesets.push(receipt["id"].clone());
        }
        let mut result = summary;
        result["changesets"] = json!(changesets);
        result["content_revision"] = json!(base);
        Ok(result)
    }
}
