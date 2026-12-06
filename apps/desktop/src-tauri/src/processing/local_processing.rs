//! GeoPackage project processing through the shared bounded engine
//! (`ovg_mobile_engine::processing::run`). The store is the authority: inputs come
//! from `LocalStore::processing_inputs`, results publish atomically as a new layer.
use ovg_mobile_engine::processing::{self, Input, Output};
use ovg_mobile_engine::AlgorithmId;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use uuid::Uuid;
type R<T> = Result<T, &'static str>;
/// Shared engine row bound per input side (`processing::ROWS`).
pub const MAX_FEATURES: usize = 128;
const MAX_PREVIEW: usize = 2 * 1024 * 1024;
/// What `Request` can parameterize here: it carries only a buffer distance and a dissolve field.
const LOCAL: [AlgorithmId; 7] = [
    AlgorithmId::Buffer,
    AlgorithmId::Clip,
    AlgorithmId::Dissolve,
    AlgorithmId::Difference,
    AlgorithmId::Intersection,
    AlgorithmId::Union,
    AlgorithmId::SpatialJoin,
];

#[derive(Debug, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FeatureRef {
    /// `root` for the default layer, otherwise the project layer UUID.
    pub layer: String,
    pub feature: Uuid,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub operation: AlgorithmId,
    pub left: Vec<FeatureRef>,
    pub right: Vec<FeatureRef>,
    pub distance: Option<f64>,
    #[serde(default)]
    pub field: Option<String>,
    pub name: String,
}
impl Request {
    pub fn validate(&self) -> R<()> {
        let name = self.name.trim();
        if name.is_empty() || name.len() > 256 {
            return Err("INVALID_LAYER_NAME");
        }
        if self.left.is_empty() || self.left.len() > MAX_FEATURES || self.right.len() > MAX_FEATURES {
            return Err("PROCESSING_INPUT_LIMIT");
        }
        if self.left.iter().chain(&self.right).any(|r| r.layer.is_empty() || r.layer.len() > 36) {
            return Err("INVALID_LAYER");
        }
        if self.field.as_ref().is_some_and(|f| f.is_empty() || f.len() > 128 || f.chars().any(char::is_control)) {
            return Err("INVALID_FIELD");
        }
        if self.single_input() && !self.right.is_empty() {
            return Err("UNEXPECTED_OVERLAY");
        }
        Ok(())
    }
    /// Buffer and dissolve read set A only; a stray set B would reach the metric buffer in degrees.
    fn single_input(&self) -> bool {
        matches!(self.operation, AlgorithmId::Buffer | AlgorithmId::Dissolve)
    }
}

/// The shared registry, marked with what this WGS84-only store can persist.
pub fn registry() -> Value {
    Value::Array(
        ovg_mobile_engine::algorithm_registry()
            .into_iter()
            .map(|a| {
                let enabled = LOCAL.contains(&a.id);
                let model = if a.id == AlgorithmId::Buffer { "EPSG:3857 projected metres (not ground distance), at most 10 km" } else { "EPSG:4326 planar XY" };
                let mut v = json!({
                    "id": a.id, "enabled": enabled, "name": a.name,
                    "input": a.description, "required_inputs": a.required_inputs,
                    "parameters_schema": a.parameters_schema, "max_features": MAX_FEATURES,
                    "coordinate_model": model,
                });
                if a.id == AlgorithmId::Reproject {
                    v["reason"] = json!("CANONICAL_WGS84_STORAGE");
                } else if !enabled {
                    v["reason"] = json!("DESKTOP_PARAMETERS_UNSUPPORTED");
                }
                v
            })
            .collect(),
    )
}

fn engine_err(e: ovg_mobile_engine::Error) -> &'static str {
    use ovg_mobile_engine::Error::*;
    match e {
        Limit => "PROCESSING_INPUT_LIMIT",
        InvalidBatch => "INVALID_PROCESSING_INPUT",
        Cancelled => "CANCELLED",
        Spatial(s) if s == "UNSUPPORTED_LOCAL_PROCESSING_PROFILE" => "UNSUPPORTED_LOCAL_PROCESSING_PROFILE",
        Spatial(_) => "INVALID_TOPOLOGY",
        _ => "SESSION_FAILED",
    }
}
fn run(algorithm: AlgorithmId, epsg: u32, a: &[Input], b: &[Input], params: &Value, cancel: &AtomicBool) -> R<Vec<Output>> {
    processing::run(algorithm, epsg, a, b, params, || cancel.load(Ordering::Acquire), |_| {})
        .map(|r| r.rows)
        .map_err(engine_err)
}
fn as_inputs(rows: Vec<Output>) -> R<Vec<Input>> {
    rows.into_iter()
        .map(|o| Ok(Input { id: o.source_ids.into_iter().next().ok_or("INVALID_PROCESSING_RESULT")?, wkb: o.wkb, attributes: o.attributes }))
        .collect()
}

/// Runs one registry algorithm on canonical WGS84 inputs and returns WGS84 rows.
pub fn execute(req: &Request, left: &[Input], right: &[Input], cancel: &AtomicBool) -> R<Vec<Output>> {
    if req.operation != AlgorithmId::Buffer && req.distance.is_some() {
        return Err("UNEXPECTED_DISTANCE");
    }
    if req.operation != AlgorithmId::Dissolve && req.field.is_some() {
        return Err("UNEXPECTED_FIELD");
    }
    if req.single_input() && !right.is_empty() {
        return Err("UNEXPECTED_OVERLAY");
    }
    let params = match req.operation {
        AlgorithmId::Reproject => return Err("CANONICAL_WGS84_STORAGE"),
        op if !LOCAL.contains(&op) => return Err("DESKTOP_PARAMETERS_UNSUPPORTED"),
        AlgorithmId::Buffer => {
            let d = req.distance.filter(|d| d.is_finite() && *d > 0.).ok_or("INVALID_DISTANCE")?;
            json!({"distance_meters": d, "quad_segs": 8})
        }
        AlgorithmId::Dissolve => req.field.as_ref().map_or(json!({}), |f| json!({"group_by_field": f})),
        _ => json!({}),
    };
    if req.operation != AlgorithmId::Buffer {
        return run(req.operation, 4326, left, right, &params, cancel);
    }
    // The shared buffer is metric-only: project, buffer, then return to canonical WGS84.
    let projected = as_inputs(run(AlgorithmId::Reproject, 4326, left, &[], &json!({"target_srid": 3857}), cancel)?)?;
    let buffered = as_inputs(run(AlgorithmId::Buffer, 3857, &projected, right, &params, cancel)?)?;
    if buffered.is_empty() {
        return Ok(Vec::new());
    }
    run(AlgorithmId::Reproject, 3857, &buffered, &[], &json!({"target_srid": 4326}), cancel)
}

/// GeoPackage attribute columns are scalar: overlay outputs nest both sides.
pub fn flatten(attributes: Value) -> Value {
    let Value::Object(map) = attributes else { return json!({}) };
    let nested = map.len() == 2 && ["input", "overlay"].iter().all(|k| map.get(*k).is_some_and(|v| v.is_object() || v.is_null()));
    if !nested {
        return Value::Object(map);
    }
    let mut out = Map::new();
    for (prefix, side) in [("", &map["input"]), ("overlay_", &map["overlay"])] {
        for (k, v) in side.as_object().into_iter().flatten() {
            out.entry(format!("{prefix}{k}")).or_insert_with(|| v.clone());
        }
    }
    Value::Object(out)
}

/// Bounded GeoJSON preview of result rows; never written to the store.
pub fn preview(rows: &[Output]) -> R<Value> {
    let mut size = 0usize;
    let mut features = Vec::with_capacity(rows.len());
    for (i, row) in rows.iter().enumerate() {
        let g = ovg_spatial::parse_xy_wkb(&row.wkb, &ovg_spatial::ValidationLimits::default()).map_err(|_| "INVALID_GEOMETRY")?;
        let f = json!({"type": "Feature", "id": i, "geometry": ovg_spatial::to_geojson(&g.geometry), "properties": flatten(row.attributes.clone())});
        size += f.to_string().len();
        if size > MAX_PREVIEW {
            return Err("PROCESSING_RESULT_LIMIT");
        }
        features.push(f);
    }
    Ok(json!({"type": "FeatureCollection", "features": features}))
}

pub fn mutations(rows: Vec<Output>) -> Vec<ovg_local_storage::Mutation> {
    rows.into_iter()
        .map(|row| ovg_local_storage::Mutation { operation_id: Uuid::new_v4(), feature_id: Uuid::new_v4(), expected_revision: 0, wkb: Some(row.wkb), attributes: flatten(row.attributes) })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo::Area;
    fn square(id: &str, w: f64, s: f64, size: f64, attrs: Value) -> Input {
        let xy = [w, s, w + size, s, w + size, s + size, w, s + size];
        Input { id: id.into(), wkb: ovg_mobile_engine::edit::draft("polygon", &xy).unwrap(), attributes: attrs }
    }
    fn req(operation: AlgorithmId) -> Request {
        Request { operation, left: vec![], right: vec![], distance: None, field: None, name: "result".into() }
    }
    fn area(o: &Output) -> f64 {
        ovg_spatial::parse_xy_wkb(&o.wkb, &ovg_spatial::ValidationLimits::default()).unwrap().geometry.unsigned_area()
    }
    #[test]
    fn overlay_algorithms_run_in_wgs84() {
        let c = AtomicBool::new(false);
        let a = [square("a", 106., 10., 0.02, json!({"name": "A"}))];
        let b = [square("b", 106.01, 10.01, 0.02, json!({"name": "B"}))];
        for (op, want, rows) in [(AlgorithmId::Clip, 0.0001, 1), (AlgorithmId::Intersection, 0.0001, 1), (AlgorithmId::Difference, 0.0003, 1)] {
            let out = execute(&req(op), &a, &b, &c).unwrap();
            assert_eq!(out.len(), rows, "{op:?}");
            assert!((area(&out[0]) - want).abs() < 1e-9, "{op:?}");
        }
        let union = execute(&req(AlgorithmId::Union), &a, &b, &c).unwrap();
        assert_eq!(union.len(), 3);
        assert_eq!(flatten(union[1].attributes.clone()), json!({"name": "A", "overlay_name": "B"}));
        let join = execute(&req(AlgorithmId::SpatialJoin), &a, &b, &c).unwrap();
        assert_eq!(join.len(), 1);
        let two = [square("a", 106., 10., 0.02, json!({"g": 1})), square("c", 106.01, 10.01, 0.02, json!({"g": 1}))];
        let mut dissolve = req(AlgorithmId::Dissolve);
        dissolve.field = Some("g".into());
        let out = execute(&dissolve, &two, &[], &c).unwrap();
        assert_eq!(out.len(), 1);
        assert!((area(&out[0]) - 0.0007).abs() < 1e-9);
        assert_eq!(out[0].attributes, json!({"g": 1}));
    }
    #[test]
    fn buffer_projects_and_returns_wgs84() {
        let c = AtomicBool::new(false);
        let p = Input { id: "p".into(), wkb: ovg_mobile_engine::edit::draft("point", &[106.7, 10.8]).unwrap(), attributes: json!({"k": "v"}) };
        let mut r = req(AlgorithmId::Buffer);
        r.distance = Some(100.);
        let out = execute(&r, &[p], &[], &c).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].attributes, json!({"k": "v"}));
        let g = ovg_spatial::parse_xy_wkb(&out[0].wkb, &ovg_spatial::ValidationLimits::default()).unwrap();
        let bbox = ovg_spatial::validate_geometry(&g.geometry, &ovg_spatial::ValidationLimits::default()).unwrap().bbox;
        // 100 projected metres is about 0.0009 degrees; the result must be in degrees again.
        assert!(bbox.min_x > 106.69 && bbox.max_x < 106.71 && bbox.min_y > 10.79 && bbox.max_y < 10.81);
        r.distance = None;
        assert!(execute(&r, &[], &[], &c).is_err());
    }
    #[test]
    fn rejects_unpersistable_and_mismatched_requests() {
        let c = AtomicBool::new(false);
        let a = [square("a", 106., 10., 0.02, json!({}))];
        assert_eq!(execute(&req(AlgorithmId::Reproject), &a, &[], &c).unwrap_err(), "CANONICAL_WGS84_STORAGE");
        let mut r = req(AlgorithmId::Clip);
        r.distance = Some(1.);
        assert_eq!(execute(&r, &a, &a, &c).unwrap_err(), "UNEXPECTED_DISTANCE");
        let mut overlay = req(AlgorithmId::Dissolve);
        assert_eq!(execute(&overlay, &a, &a, &c).unwrap_err(), "UNEXPECTED_OVERLAY");
        overlay.left = vec![FeatureRef { layer: "root".into(), feature: Uuid::new_v4() }];
        overlay.right = overlay.left.clone();
        assert_eq!(overlay.validate().unwrap_err(), "UNEXPECTED_OVERLAY");
        assert!(execute(&req(AlgorithmId::Clip), &a, &[], &c).is_err());
        assert_eq!(execute(&req(AlgorithmId::Kmeans), &a, &[], &c).unwrap_err(), "DESKTOP_PARAMETERS_UNSUPPORTED");
        c.store(true, Ordering::Release);
        assert_eq!(execute(&req(AlgorithmId::Dissolve), &a, &[], &c).unwrap_err(), "CANCELLED");
        let reg = registry();
        let reg = reg.as_array().unwrap();
        assert_eq!(reg.len(), ovg_mobile_engine::algorithm_registry().len());
        let enabled: Vec<_> = reg.iter().filter(|v| v["enabled"] == true).map(|v| v["id"].clone()).collect();
        assert_eq!(enabled.len(), LOCAL.len());
        assert!(LOCAL.iter().all(|a| enabled.contains(&json!(a))));
        assert!(reg.iter().all(|v| v["enabled"] == true || v["reason"].is_string()));
        assert!(reg.iter().any(|v| v["id"] == "reproject" && v["enabled"] == false && v["reason"] == "CANONICAL_WGS84_STORAGE"));
        let mut big = req(AlgorithmId::Buffer);
        big.left = vec![FeatureRef { layer: "root".into(), feature: Uuid::new_v4() }; MAX_FEATURES + 1];
        assert_eq!(big.validate().unwrap_err(), "PROCESSING_INPUT_LIMIT");
        big.left.truncate(1);
        big.name = " ".into();
        assert!(big.validate().is_err());
    }
}
