//! Trusted adapters for the existing scoped GIS broker. No writes.
use ovg_core::AppError;
use ovg_storage::{
    catalog::ProjectRead,
    professional::{Selection, TopologyParams},
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;
fn bad() -> AppError {
    AppError::validation(
        "INVALID_PROFESSIONAL_PREVIEW",
        "invalid or unsupported professional preview",
    )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selected {
    layer_id: Uuid,
    content_revision: String,
    schema_revision: String,
    #[serde(default)]
    feature_ids: Vec<String>,
}
impl Selected {
    fn checked(self) -> Result<Selection, AppError> {
        if self.layer_id.is_nil()
            || !ovg_module_sdk::entitlement::valid_hash(&self.content_revision)
            || !ovg_module_sdk::entitlement::valid_hash(&self.schema_revision)
            || self.feature_ids.len() > 100
            || self.feature_ids.iter().any(|s| {
                s.is_empty()
                    || s.len() > 128
                    || !s
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            })
        {
            return Err(bad());
        }
        Ok(Selection {
            layer_id: self.layer_id,
            content_revision: self.content_revision,
            schema_revision: self.schema_revision,
            feature_ids: self.feature_ids,
        })
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Topology {
    operation: String,
    check: String,
    primary: Selected,
    #[serde(default)]
    secondary: Option<Selected>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snap {
    operation: String,
    crs: u32,
    target: [f64; 2],
    vertices: Vec<[f64; 2]>,
    segments: Vec<[[f64; 2]; 2]>,
    tolerance: f64,
}
fn snap(s: Snap) -> Result<Value, AppError> {
    let valid = |p: &[f64; 2]| p.iter().all(|v| v.is_finite() && v.abs() <= 30_000_000.);
    if s.operation != "snap"
        || s.crs == 4326
        || s.crs == 4756
        || !ovg_core::crs::is_processing_crs(s.crs)
        || !valid(&s.target)
        || s.vertices.len() > 256
        || s.segments.len() > 256
        || !s.vertices.iter().all(valid)
        || !s.segments.iter().flatten().all(valid)
        || !s.tolerance.is_finite()
        || !(0.0001..=1000.).contains(&s.tolerance)
    {
        return Err(bad());
    }
    let xy = |p: [f64; 2]| (p[0], p[1]);
    let vertices = s.vertices.into_iter().map(xy).collect::<Vec<_>>();
    let segments = s
        .segments
        .into_iter()
        .map(|p| (xy(p[0]), xy(p[1])))
        .collect::<Vec<_>>();
    Ok(
        json!({"crs":s.crs,"distance_basis":"projected_map_units","result":ovg_storage::editing::domain::snap(xy(s.target),&vertices,&segments,s.tolerance),"effect":"preview_only"}),
    )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Repair {
    operation: String,
    crs: u32,
    geometry: Value,
}
/// Polygon-only supplied geometry; reject extra dimensions/metadata instead of
/// silently dropping them. PostGIS MakeValid remains the geometry authority.
fn checked_polygon(r: &Repair) -> Result<(), AppError> {
    let g = r.geometry.as_object().ok_or_else(bad)?;
    if r.operation != "repair"
        || r.crs != 4326
        || g.len() != 2
        || g.get("type").and_then(Value::as_str) != Some("Polygon")
    {
        return Err(bad());
    }
    let rings = g
        .get("coordinates")
        .and_then(Value::as_array)
        .ok_or_else(bad)?;
    if rings.is_empty() || rings.len() > 16 {
        return Err(bad());
    }
    let mut count = 0;
    for ring in rings {
        let pts = ring.as_array().ok_or_else(bad)?;
        if pts.len() < 4 || pts.first() != pts.last() {
            return Err(bad());
        }
        for p in pts {
            count += 1;
            let xy = p.as_array().ok_or_else(bad)?;
            if count > 512
                || xy.len() != 2
                || !xy[0].as_f64().is_some_and(|x| x.abs() <= 180.)
                || !xy[1].as_f64().is_some_and(|y| y.abs() <= 85.05112878)
            {
                return Err(bad());
            }
        }
        if pts
            .windows(2)
            .any(|p| (p[0][0].as_f64().unwrap() - p[1][0].as_f64().unwrap()).abs() > 180.)
        {
            return Err(bad());
        }
    }
    Ok(())
}
async fn repair(read: &mut ProjectRead<'_>, r: Repair) -> Result<Value, AppError> {
    checked_polygon(&r)?;
    let result = ovg_storage::professional::plugin_repair_polygon(read, &r.geometry)
        .await
        .map_err(super::processing_plan::edit_error)?;
    if result["valid"] != true
        || result["empty"] != false
        || !matches!(result["type"].as_str(), Some("POLYGON" | "MULTIPOLYGON"))
    {
        return Err(bad());
    }
    Ok(
        json!({"crs":r.crs,"original":r.geometry,"result":result,"effect":"preview_only","requires_review_before_edit":true}),
    )
}
/// Separate explicit signed permission: unlike input-only previews, this reads
/// existing project features. Never widen an already-approved preview grant.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NetworkLayer {
    operation: String,
    primary: Selected,
    start: [f64; 2],
    end: [f64; 2],
    tolerance: f64,
    #[serde(default)]
    rules: ovg_spatial::professional_preview::RoutingRules,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RepairFeature {
    operation: String,
    primary: Selected,
}
pub(super) async fn repair_feature(
    read: &mut ProjectRead<'_>,
    raw: &str,
) -> Result<Value, AppError> {
    if raw.len() > 16384 || read.is_gis_scoped() || read.actor_type() != "human" {
        return Err(bad());
    }
    let req: RepairFeature = serde_json::from_str(raw).map_err(|_| bad())?;
    if req.operation != "repair_feature" {
        return Err(bad());
    }
    let result = ovg_storage::professional::plugin_repair_feature(read, &req.primary.checked()?)
        .await
        .map_err(super::processing_plan::edit_error)?;
    if serde_json::to_vec(&result).map_err(|_| bad())?.len() > 256 * 1024 {
        return Err(bad());
    }
    Ok(result)
}
pub(super) async fn network(read: &mut ProjectRead<'_>, raw: &str) -> Result<Value, AppError> {
    if raw.len() > 16384 || read.is_gis_scoped() || read.actor_type() != "human" {
        return Err(bad());
    }
    let n: NetworkLayer = serde_json::from_str(raw).map_err(|_| bad())?;
    if n.operation != "network_layer"
        || !(0.001..=1000.).contains(&n.tolerance)
        || n.start
            .iter()
            .chain(&n.end)
            .any(|v| !v.is_finite() || v.abs() > 20_037_509.)
    {
        return Err(bad());
    }
    let pinned = ovg_storage::professional::plugin_network_lines(read, &n.primary.checked()?)
        .await
        .map_err(super::processing_plan::edit_error)?;
    let route = ovg_spatial::professional_preview::network_preview_with_rules(
        &pinned["lines"],
        n.start,
        n.end,
        n.tolerance,
        &n.rules,
    )?;
    Ok(
        json!({"source_id":pinned["source_id"],"content_revision":pinned["content_revision"],"schema_revision":pinned["schema_revision"],"result":route}),
    )
}
pub(super) async fn topology(read: &mut ProjectRead<'_>, raw: &str) -> Result<Value, AppError> {
    if raw.len() > 16384 || read.is_gis_scoped() || read.actor_type() != "human" {
        return Err(bad());
    }

    let t: Topology = serde_json::from_str(raw).map_err(|_| bad())?;
    if t.operation != "topology"
        || !matches!(
            t.check.as_str(),
            "duplicate" | "invalid" | "overlap" | "dangling" | "outside" | "gap"
        )
    {
        return Err(bad());
    }
    let result = ovg_storage::professional::plugin_topology(
        read,
        TopologyParams {
            check: t.check,
            primary: t.primary.checked()?,
            secondary: t.secondary.map(Selected::checked).transpose()?,
        },
    )
    .await
    .map_err(super::processing_plan::edit_error)?;
    if serde_json::to_vec(&result).map_err(|_| bad())?.len() > 256 * 1024 {
        return Err(bad());
    }
    Ok(result)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mapping {
    source: String,
    target: String,
    kind: String,
    nullable: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Etl {
    operation: String,
    mapping: Vec<Mapping>,
    rows: Vec<serde_json::Map<String, Value>>,
}
/// Map named attributes and reuse Core's canonical attribute types. No import,
/// schedules, database rows or user-supplied expression execution.
fn etl(e: Etl) -> Result<Value, AppError> {
    use ovg_storage::editing::domain::{typed_attributes, FieldDef};
    let id = |s: &str| {
        !s.is_empty()
            && s.len() <= 64
            && s.as_bytes()[0].is_ascii_alphabetic()
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            && !matches!(s, "constructor" | "prototype")
    };
    if e.operation != "etl_map"
        || e.mapping.is_empty()
        || e.mapping.len() > 32
        || e.rows.is_empty()
        || e.rows.len() > 100
    {
        return Err(bad());
    }
    let mut targets = std::collections::BTreeSet::new();
    let mut fields = Vec::new();
    for m in &e.mapping {
        if !id(&m.source)
            || !id(&m.target)
            || !targets.insert(m.target.clone())
            || !matches!(
                m.kind.as_str(),
                "text" | "integer" | "boolean" | "decimal" | "timestamp"
            )
        {
            return Err(bad());
        }
        fields.push(FieldDef {
            field_id: m.target.clone(),
            field_type: m.kind.clone(),
            nullable: m.nullable,
            schema_revision: String::new(),
        });
    }
    let mut rows = Vec::new();
    for row in &e.rows {
        let mut mapped = serde_json::Map::new();
        for m in &e.mapping {
            mapped.insert(
                m.target.clone(),
                row.get(&m.source).cloned().unwrap_or(Value::Null),
            );
        }
        rows.push(
            typed_attributes(Some(&mapped), &fields).map_err(super::processing_plan::edit_error)?,
        );
    }
    Ok(
        json!({"schema":e.mapping.iter().map(|m|json!({"field_id":m.target,"type":m.kind,"nullable":m.nullable})).collect::<Vec<_>>(),
 "rows":rows,"row_count":rows.len(),"effect":"preview_only","scheduled_import":false}),
    )
}
pub(super) async fn preview(read: &mut ProjectRead<'_>, raw: &str) -> Result<Value, AppError> {
    if raw.len() > 16384 || read.is_gis_scoped() || read.actor_type() != "human" {
        return Err(bad());
    }
    let v: Value = serde_json::from_str(raw).map_err(|_| bad())?;
    match v["operation"].as_str() {
        Some("etl_map") => etl(serde_json::from_str(raw).map_err(|_| bad())?),
        Some("snap") => snap(serde_json::from_str(raw).map_err(|_| bad())?),
        Some("repair") => repair(read, serde_json::from_str(raw).map_err(|_| bad())?).await,
        _ => ovg_spatial::professional_preview::preview(raw),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn etl_uses_canonical_core_types_and_is_repeatable() {
        let e = json!({"operation":"etl_map","mapping":[{"source":"qty","target":"quantity","kind":"integer","nullable":false},{"source":"price","target":"cost","kind":"decimal","nullable":false}],"rows":[{"qty":3,"price":"1.250"}]});
        let result = etl(serde_json::from_value(e.clone()).unwrap()).unwrap();
        assert_eq!(
            result,
            etl(serde_json::from_value(e.clone()).unwrap()).unwrap()
        );
        assert_eq!(result["rows"][0]["quantity"], 3);
        assert_eq!(result["rows"][0]["cost"], "1.25");
        let mut invalid = e;
        invalid["rows"][0]["qty"] = json!("3");
        assert!(etl(serde_json::from_value(invalid).unwrap()).is_err());
    }
    #[test]
    fn canonical_snap_and_guard() {
        let s = json!({"operation":"snap","crs":3405,"target":[5,1],"vertices":[],"segments":[[[0,0],[10,0]]],"tolerance":2});
        assert_eq!(
            snap(serde_json::from_value(s.clone()).unwrap()).unwrap()["result"]["point"],
            json!([5., 0.])
        );
        let mut s = s;
        s["crs"] = json!(4326);
        assert!(snap(serde_json::from_value(s).unwrap()).is_err());
    }
    #[test]
    fn repair_input_preserves_bowtie_and_denies_dimensions() {
        let r = json!({"operation":"repair","crs":4326,"geometry":{"type":"Polygon","coordinates":[[[0,0],[2,2],[0,2],[2,0],[0,0]]]}});
        assert!(checked_polygon(&serde_json::from_value(r.clone()).unwrap()).is_ok());
        let mut r = r;
        r["geometry"]["coordinates"][0][1] = json!([2, 2, 9]);
        assert!(checked_polygon(&serde_json::from_value(r).unwrap()).is_err());
    }
}
