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
/// SPEC 101 FR-009: Reproject streams on the host up to the v1.0 QA layer size.
pub const MAX_REPROJECT_FEATURES: usize = 200_000;
const MAX_PREVIEW: usize = 2 * 1024 * 1024;
/// Largest serialized `parameters` object (a split value is at most 4096 characters).
const MAX_PARAMETERS: usize = 20 * 1024;
/// R008 tools: parameterized by `distance` (buffer) and `field` (dissolve) only.
const LEGACY: [AlgorithmId; 7] = [
    AlgorithmId::Buffer,
    AlgorithmId::Clip,
    AlgorithmId::Dissolve,
    AlgorithmId::Difference,
    AlgorithmId::Intersection,
    AlgorithmId::Union,
    AlgorithmId::SpatialJoin,
];
/// SPEC 089/095 tools: registry `parameters`, run in the main input layer CRS (SPEC 101 FR-008).
const ANALYSIS: [AlgorithmId; 23] = [
    AlgorithmId::SymmetricDifference,
    AlgorithmId::MergeLayers,
    AlgorithmId::Centroids,
    AlgorithmId::ConvexHull,
    AlgorithmId::Simplify,
    AlgorithmId::Smooth,
    AlgorithmId::Densify,
    AlgorithmId::LineIntersections,
    AlgorithmId::CountPointsInPolygon,
    AlgorithmId::NearestNeighbour,
    AlgorithmId::PointsAlongLines,
    AlgorithmId::LocatePointsOnLines,
    AlgorithmId::Dbscan,
    AlgorithmId::Kmeans,
    AlgorithmId::Voronoi,
    AlgorithmId::Delaunay,
    AlgorithmId::DistanceMatrix,
    AlgorithmId::Hotspot,
    AlgorithmId::KdeHeatmap,
    AlgorithmId::Idw,
    AlgorithmId::Kriging,
    AlgorithmId::SplitByAttribute,
    AlgorithmId::TopologyCheck,
];
fn analysis(op: AlgorithmId) -> bool {
    ANALYSIS.contains(&op)
}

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
    /// Registry parameters of a SPEC 089/095 tool; checked by the shared registry validator.
    #[serde(default)]
    pub parameters: Map<String, Value>,
    pub name: String,
    /// Reproject only: every feature of this layer (`root` or a layer UUID) instead of set A (SPEC 101 FR-009).
    #[serde(default)]
    pub layer: Option<String>,
}
impl Request {
    pub fn validate(&self) -> R<()> {
        let name = self.name.trim();
        if name.is_empty() || name.len() > 256 {
            return Err("INVALID_LAYER_NAME");
        }
        let left_max = if self.operation == AlgorithmId::Reproject { MAX_REPROJECT_FEATURES } else { MAX_FEATURES };
        if (self.left.is_empty() && self.layer.is_none()) || self.left.len() > left_max || self.right.len() > MAX_FEATURES {
            return Err("PROCESSING_INPUT_LIMIT");
        }
        if self.layer.is_some() && (self.operation != AlgorithmId::Reproject || !self.left.is_empty()) {
            return Err("INVALID_LAYER");
        }
        if self.left.iter().chain(&self.right).map(|r| &r.layer).chain(&self.layer).any(|l| l.is_empty() || l.len() > 36) {
            return Err("INVALID_LAYER");
        }
        if self.field.as_ref().is_some_and(|f| f.is_empty() || f.len() > 128 || f.chars().any(char::is_control)) {
            return Err("INVALID_FIELD");
        }
        if self.single_input() && !self.right.is_empty() {
            return Err("UNEXPECTED_OVERLAY");
        }
        if self.operation.requires_overlay() && self.right.is_empty() {
            return Err("OVERLAY_REQUIRED");
        }
        self.parameters().map(|_| ())
    }
    /// Buffer, dissolve and the unary analysis tools read set A only; a stray set B would reach the
    /// metric buffer in degrees or be ignored silently.
    fn single_input(&self) -> bool {
        matches!(self.operation, AlgorithmId::Buffer | AlgorithmId::Dissolve | AlgorithmId::Reproject) || (analysis(self.operation) && !self.operation.requires_overlay())
    }
    /// Canonical engine parameters. Analysis tools take only `parameters`; R008 tools only `distance`/`field`.
    fn parameters(&self) -> R<Value> {
        if self.operation != AlgorithmId::Buffer && self.distance.is_some() {
            return Err("UNEXPECTED_DISTANCE");
        }
        if self.operation != AlgorithmId::Dissolve && self.field.is_some() {
            return Err("UNEXPECTED_FIELD");
        }
        if self.operation == AlgorithmId::Reproject {
            return Ok(json!({"target_srid": self.reproject_target()?}));
        }
        if !analysis(self.operation) {
            if !self.parameters.is_empty() {
                return Err("UNEXPECTED_PARAMETERS");
            }
            return match self.operation {
                op if !LEGACY.contains(&op) => Err("DESKTOP_PARAMETERS_UNSUPPORTED"),
                AlgorithmId::Buffer => {
                    let d = self.distance.filter(|d| d.is_finite() && *d > 0.).ok_or("INVALID_DISTANCE")?;
                    Ok(json!({"distance_meters": d, "quad_segs": 8}))
                }
                AlgorithmId::Dissolve => Ok(self.field.as_ref().map_or(json!({}), |f| json!({"group_by_field": f}))),
                _ => Ok(json!({})),
            };
        }
        if self.parameters.len() > 16 || serde_json::to_string(&self.parameters).map_or(true, |s| s.len() > MAX_PARAMETERS) {
            return Err("INVALID_PARAMETERS");
        }
        ovg_processing::registry::validate_algorithm_parameters(self.operation, &self.parameters).map_err(|_| "INVALID_PARAMETERS")
    }
    /// Reproject takes exactly `target_srid`, a Desktop layer storage CRS (SPEC 101 FR-001).
    pub fn reproject_target(&self) -> R<u32> {
        let code = self.parameters.get("target_srid").and_then(Value::as_u64).and_then(|c| u32::try_from(c).ok());
        code.filter(|c| self.parameters.len() == 1 && ovg_mobile_engine::crs::is_layer_crs(*c)).ok_or("INVALID_TARGET_CRS")
    }
}

/// The shared registry, marked with what the GeoPackage project store can persist: all 31 tools.
pub fn registry() -> Value {
    Value::Array(
        ovg_mobile_engine::algorithm_registry()
            .into_iter()
            .map(|a| {
                let enabled = LEGACY.contains(&a.id) || analysis(a.id) || a.id == AlgorithmId::Reproject;
                // SPEC 101 FR-008: the first input layer CRS is the run CRS; other layers are transformed into it.
                let model = match a.id {
                    AlgorithmId::Reproject => "Whole layer or selection through the shared national route (EPSG:6960 for VN-2000, about 1 m); every vertex checked against the area of use; result stored in the target CRS",
                    AlgorithmId::Buffer => "Metres, at most 10 km: projected layers in their CRS, EPSG:4326/4756 layers through EPSG:3857 (projected metres, not ground distance)",
                    id if analysis(id) => "Planar in the first input layer CRS; lengths, tolerances and distances in its units (degrees for EPSG:4326/4756, metres for projected CRSs)",
                    _ => "Planar XY in the first input layer CRS; other layers are transformed into it; result stored in that CRS",
                };
                let mut v = json!({
                    "id": a.id, "enabled": enabled, "name": a.name,
                    "input": a.description, "required_inputs": a.required_inputs,
                    "parameters_schema": a.parameters_schema,
                    "max_features": if a.id == AlgorithmId::Reproject { MAX_REPROJECT_FEATURES } else { MAX_FEATURES },
                    "coordinate_model": model,
                });
                if !enabled {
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
fn transform(wkb: &[u8], source: u32, target: u32) -> R<Vec<u8>> {
    ovg_mobile_engine::crs::transform_wkb(wkb, source, target).map_err(|e| match e {
        ovg_mobile_engine::Error::Spatial(c) if c == "TRANSFORMATION_OUT_OF_AREA" => "TRANSFORMATION_OUT_OF_AREA",
        _ => "UNSUPPORTED_CRS",
    })
}
/// Inputs of one layer moved into the run CRS on the national route, as QGIS does for overlays in another CRS.
pub fn to_crs(rows: Vec<Input>, source: u32, target: u32) -> R<Vec<Input>> {
    if source == target {
        return Ok(rows);
    }
    rows.into_iter().map(|r| Ok(Input { wkb: transform(&r.wkb, source, target)?, ..r })).collect()
}
fn geographic(epsg: u32) -> bool {
    matches!(epsg, 4326 | 4756)
}

/// Runs one registry algorithm on inputs in `epsg`, the main input layer CRS, and returns rows in it.
pub fn execute(req: &Request, left: &[Input], right: &[Input], cancel: &AtomicBool, epsg: u32) -> R<Vec<Output>> {
    let params = req.parameters()?;
    if req.operation == AlgorithmId::Reproject {
        // Streamed by `Host::reproject`, never through the 128-feature engine.
        return Err("REPROJECT_STREAMED");
    }
    if req.single_input() && !right.is_empty() {
        return Err("UNEXPECTED_OVERLAY");
    }
    if analysis(req.operation) {
        // Engine refusals here are unmet tool rules (geometry family, sample count), not only topology.
        return run(req.operation, epsg, left, right, &params, cancel).map_err(|e| if e == "INVALID_TOPOLOGY" { "PROCESSING_INPUT_REJECTED" } else { e });
    }
    if req.operation != AlgorithmId::Buffer || !geographic(epsg) {
        return run(req.operation, epsg, left, right, &params, cancel);
    }
    // Buffer distance is metres: a geographic layer buffers through EPSG:3857 and returns to its CRS.
    let projected = to_crs(left.to_vec(), epsg, 3857)?;
    run(AlgorithmId::Buffer, 3857, &projected, right, &params, cancel)?
        .into_iter()
        .map(|o| Ok(Output { wkb: transform(&o.wkb, 3857, epsg)?, ..o }))
        .collect()
}

/// Scalar attributes of one result row. Analysis tools follow the Web output schema
/// (`ovg-storage::processing_jobs`): lineage ids, tool fields, then `input_`/`overlay_` source
/// fields; Desktop keeps the source key after the prefix because project layers have no field index.
pub fn attributes(op: AlgorithmId, row: &Output) -> Value {
    if !analysis(op) || op.keeps_source() {
        return flatten(row.attributes.clone());
    }
    // `processing_inputs` ids are `<stable id>@<revision>`; lineage carries the plain id, as on Web.
    let plain = |ids: &[String]| ids.first().map(|id| id.split_once('@').map_or(id.as_str(), |(id, _)| id).to_owned());
    let mut out = Map::new();
    out.insert("source_feature_id".into(), json!(plain(&row.source_ids)));
    if op.requires_overlay() && op != AlgorithmId::CountPointsInPolygon {
        out.insert("overlay_feature_id".into(), json!(plain(&row.overlay_ids)));
    }
    let Value::Object(map) = &row.attributes else { return Value::Object(out) };
    for (k, v) in map {
        match (k.as_str(), v) {
            ("input" | "overlay", Value::Object(side)) => {
                if k == "overlay" || op.publishes_input_fields() {
                    for (field, value) in side {
                        out.entry(format!("{k}_{field}")).or_insert_with(|| value.clone());
                    }
                }
            }
            ("input" | "overlay", Value::Null) => {}
            _ => {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    Value::Object(out)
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

/// Bounded GeoJSON (WGS 84) preview of result rows in `epsg`; never written to the store.
pub fn preview(op: AlgorithmId, epsg: u32, rows: &[Output]) -> R<Value> {
    let mut size = 0usize;
    let mut features = Vec::with_capacity(rows.len());
    for (i, row) in rows.iter().enumerate() {
        let wkb = if epsg == 4326 { row.wkb.clone() } else { transform(&row.wkb, epsg, 4326)? };
        let g = ovg_spatial::parse_xy_wkb(&wkb, &ovg_spatial::ValidationLimits::default()).map_err(|_| "INVALID_GEOMETRY")?;
        let f = json!({"type": "Feature", "id": i, "geometry": ovg_spatial::to_geojson(&g.geometry), "properties": attributes(op, row)});
        size += f.to_string().len();
        if size > MAX_PREVIEW {
            return Err("PROCESSING_RESULT_LIMIT");
        }
        features.push(f);
    }
    Ok(json!({"type": "FeatureCollection", "features": features}))
}

pub fn mutations(op: AlgorithmId, rows: Vec<Output>) -> Vec<ovg_local_storage::Mutation> {
    rows.into_iter()
        .map(|row| ovg_local_storage::Mutation { operation_id: Uuid::new_v4(), feature_id: Uuid::new_v4(), expected_revision: 0, attributes: attributes(op, &row), wkb: Some(row.wkb) })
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
        Request { operation, left: vec![], right: vec![], distance: None, field: None, parameters: Map::new(), name: "result".into(), layer: None }
    }
    fn with(operation: AlgorithmId, parameters: Value) -> Request {
        Request { parameters: parameters.as_object().unwrap().clone(), ..req(operation) }
    }
    fn shape(kind: &str, id: &str, xy: &[f64], attrs: Value) -> Input {
        Input { id: id.into(), wkb: ovg_mobile_engine::edit::draft(kind, xy).unwrap(), attributes: attrs }
    }
    /// Eight non-collinear points about 0.004 degrees apart, with a numeric `v` and a text `k`.
    fn points() -> Vec<Input> {
        (0..8)
            .map(|i| {
                let (x, y) = (106. + f64::from(i) * 0.004, 10. + f64::from(i % 3) * 0.004 + f64::from(i) * 0.0003);
                shape("point", &format!("p{i}"), &[x, y], json!({"v": f64::from(i) * 1.5 + f64::from(i % 2) * 3., "k": if i % 2 == 0 { "x" } else { "y" }}))
            })
            .collect()
    }
    fn lines() -> Vec<Input> {
        vec![shape("line", "l1", &[106., 10., 106.01, 10.006, 106.03, 10.002], json!({"road": "A"}))]
    }
    fn cross() -> Vec<Input> {
        vec![shape("line", "l2", &[106.005, 9.995, 106.006, 10.02], json!({"road": "B"}))]
    }
    /// GeoPackage columns hold scalars only.
    fn scalar(v: &Value) -> bool {
        v.as_object().is_some_and(|m| m.values().all(|x| !x.is_object() && !x.is_array()))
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
            let out = execute(&req(op), &a, &b, &c, 4326).unwrap();
            assert_eq!(out.len(), rows, "{op:?}");
            assert!((area(&out[0]) - want).abs() < 1e-9, "{op:?}");
        }
        let union = execute(&req(AlgorithmId::Union), &a, &b, &c, 4326).unwrap();
        assert_eq!(union.len(), 3);
        assert_eq!(flatten(union[1].attributes.clone()), json!({"name": "A", "overlay_name": "B"}));
        let join = execute(&req(AlgorithmId::SpatialJoin), &a, &b, &c, 4326).unwrap();
        assert_eq!(join.len(), 1);
        let two = [square("a", 106., 10., 0.02, json!({"g": 1})), square("c", 106.01, 10.01, 0.02, json!({"g": 1}))];
        let mut dissolve = req(AlgorithmId::Dissolve);
        dissolve.field = Some("g".into());
        let out = execute(&dissolve, &two, &[], &c, 4326).unwrap();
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
        let out = execute(&r, &[p], &[], &c, 4326).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].attributes, json!({"k": "v"}));
        let g = ovg_spatial::parse_xy_wkb(&out[0].wkb, &ovg_spatial::ValidationLimits::default()).unwrap();
        let bbox = ovg_spatial::validate_geometry(&g.geometry, &ovg_spatial::ValidationLimits::default()).unwrap().bbox;
        // 100 projected metres is about 0.0009 degrees; the result must be in degrees again.
        assert!(bbox.min_x > 106.69 && bbox.max_x < 106.71 && bbox.min_y > 10.79 && bbox.max_y < 10.81);
        r.distance = None;
        assert!(execute(&r, &[], &[], &c, 4326).is_err());
    }
    #[test]
    fn rejects_unpersistable_and_mismatched_requests() {
        let c = AtomicBool::new(false);
        let a = [square("a", 106., 10., 0.02, json!({}))];
        assert_eq!(execute(&req(AlgorithmId::Reproject), &a, &[], &c, 4326).unwrap_err(), "INVALID_TARGET_CRS");
        assert_eq!(execute(&with(AlgorithmId::Reproject, json!({"target_srid": 5897})), &a, &[], &c, 4326).unwrap_err(), "REPROJECT_STREAMED");
        for bad in [json!({"target_srid": 2154}), json!({"target_srid": 5897, "x": 1}), json!({"target_srid": "5897"})] {
            assert_eq!(with(AlgorithmId::Reproject, bad).reproject_target().unwrap_err(), "INVALID_TARGET_CRS");
        }
        assert_eq!(with(AlgorithmId::Reproject, json!({"target_srid": 32648})).reproject_target(), Ok(32648));
        let mut whole = with(AlgorithmId::Reproject, json!({"target_srid": 5897}));
        whole.layer = Some("root".into());
        assert!(whole.validate().is_ok());
        whole.left = vec![FeatureRef { layer: "root".into(), feature: Uuid::new_v4() }];
        assert_eq!(whole.validate().unwrap_err(), "INVALID_LAYER");
        let mut stray = req(AlgorithmId::Buffer);
        stray.layer = Some("root".into());
        assert_eq!(stray.validate().unwrap_err(), "INVALID_LAYER");
        let mut r = req(AlgorithmId::Clip);
        r.distance = Some(1.);
        assert_eq!(execute(&r, &a, &a, &c, 4326).unwrap_err(), "UNEXPECTED_DISTANCE");
        let mut overlay = req(AlgorithmId::Dissolve);
        assert_eq!(execute(&overlay, &a, &a, &c, 4326).unwrap_err(), "UNEXPECTED_OVERLAY");
        overlay.left = vec![FeatureRef { layer: "root".into(), feature: Uuid::new_v4() }];
        overlay.right = overlay.left.clone();
        assert_eq!(overlay.validate().unwrap_err(), "UNEXPECTED_OVERLAY");
        assert!(execute(&req(AlgorithmId::Clip), &a, &[], &c, 4326).is_err());
        // K-means needs Point input: the shared engine family rule refuses polygons.
        assert_eq!(execute(&req(AlgorithmId::Kmeans), &a, &[], &c, 4326).unwrap_err(), "UNSUPPORTED_LOCAL_PROCESSING_PROFILE");
        assert_eq!(execute(&with(AlgorithmId::Clip, json!({"x": 1})), &a, &a, &c, 4326).unwrap_err(), "UNEXPECTED_PARAMETERS");
        c.store(true, Ordering::Release);
        assert_eq!(execute(&req(AlgorithmId::Dissolve), &a, &[], &c, 4326).unwrap_err(), "CANCELLED");
        assert_eq!(execute(&req(AlgorithmId::Centroids), &a, &[], &c, 4326).unwrap_err(), "CANCELLED");
        let reg = registry();
        let reg = reg.as_array().unwrap();
        assert_eq!(reg.len(), ovg_mobile_engine::algorithm_registry().len());
        let enabled: Vec<_> = reg.iter().filter(|v| v["enabled"] == true).map(|v| v["id"].clone()).collect();
        // SC-001: all 31 tools, Reproject included.
        assert_eq!((enabled.len(), reg.len()), (31, 31));
        assert!(LEGACY.iter().chain(&ANALYSIS).chain(&[AlgorithmId::Reproject]).all(|a| enabled.contains(&json!(a))));
        assert!(reg.iter().all(|v| v["reason"].is_null()));
        let simplify = reg.iter().find(|v| v["id"] == "simplify").unwrap();
        assert!(simplify["coordinate_model"].as_str().unwrap().contains("degrees for EPSG:4326/4756, metres for projected CRSs"));
        assert!(simplify["parameters_schema"]["tolerance"].is_object());
        let mut big = req(AlgorithmId::Buffer);
        big.left = vec![FeatureRef { layer: "root".into(), feature: Uuid::new_v4() }; MAX_FEATURES + 1];
        assert_eq!(big.validate().unwrap_err(), "PROCESSING_INPUT_LIMIT");
        let mut many = with(AlgorithmId::Reproject, json!({"target_srid": 5897}));
        many.left = big.left.clone();
        assert!(many.validate().is_ok());
        many.left = vec![big.left[0].clone(); MAX_REPROJECT_FEATURES + 1];
        assert_eq!(many.validate().unwrap_err(), "PROCESSING_INPUT_LIMIT");
        big.left.truncate(1);
        big.name = " ".into();
        assert!(big.validate().is_err());
    }
    #[test]
    fn all_analysis_tools_run_in_wgs84_with_scalar_output() {
        let c = AtomicBool::new(false);
        let (p, l, x) = (points(), lines(), cross());
        let a = [square("a", 106., 10., 0.02, json!({"name": "A"}))];
        let b = [square("b", 106.01, 10.01, 0.02, json!({"name": "B"}))];
        let overlapping = [a[0].clone(), square("c", 106.01, 10.01, 0.02, json!({"name": "C"}))];
        use AlgorithmId as A;
        let cases: [(A, &[Input], &[Input], Value); 23] = [
            (A::SymmetricDifference, &a, &b, json!({})),
            (A::MergeLayers, &a, &b, json!({})),
            (A::Centroids, &a, &[], json!({})),
            (A::ConvexHull, &l, &[], json!({})),
            (A::Simplify, &a, &[], json!({"tolerance": 0.0001})),
            (A::Smooth, &a, &[], json!({"iterations": 2})),
            (A::Densify, &l, &[], json!({"max_segment_length": 0.005})),
            (A::LineIntersections, &l, &x, json!({})),
            (A::CountPointsInPolygon, &a, &p, json!({})),
            (A::NearestNeighbour, &p, &a, json!({})),
            (A::PointsAlongLines, &l, &[], json!({"distance": 0.005})),
            (A::LocatePointsOnLines, &p, &l, json!({})),
            (A::Dbscan, &p, &[], json!({"eps": 0.006, "min_points": 2})),
            (A::Kmeans, &p, &[], json!({"clusters": 2})),
            (A::Voronoi, &p, &[], json!({"buffer_percent": 10})),
            (A::Delaunay, &p, &[], json!({})),
            (A::DistanceMatrix, &p, &p[..3], json!({"max_targets": 2})),
            (A::Hotspot, &p, &[], json!({"field": "v", "weights": "k_nearest", "neighbours": 3})),
            (A::KdeHeatmap, &p, &[], json!({"radius": 0.01, "cell_size": 0.005})),
            (A::Idw, &p, &[], json!({"field": "v", "cell_size": 0.005})),
            (A::Kriging, &p, &[], json!({"field": "v", "cell_size": 0.005})),
            (A::SplitByAttribute, &p, &[], json!({"field": "k", "value": "x"})),
            (A::TopologyCheck, &overlapping, &[], json!({})),
        ];
        assert!(ANALYSIS.iter().all(|op| cases.iter().any(|case| case.0 == *op)));
        for (op, left, right, params) in cases {
            let out = execute(&with(op, params), left, right, &c, 4326).unwrap_or_else(|e| panic!("{op:?}: {e}"));
            assert!(!out.is_empty(), "{op:?}");
            for row in &out {
                let g = ovg_spatial::parse_xy_wkb(&row.wkb, &ovg_spatial::ValidationLimits::default()).unwrap();
                let bbox = ovg_spatial::validate_geometry(&g.geometry, &ovg_spatial::ValidationLimits::default()).unwrap().bbox;
                // Results stay in canonical WGS84 degrees, around the fixtures.
                assert!(bbox.min_x > 105.9 && bbox.max_x < 106.1 && bbox.min_y > 9.9 && bbox.max_y < 10.1, "{op:?}");
                assert!(scalar(&attributes(op, row)), "{op:?}: {}", attributes(op, row));
            }
            assert_eq!(preview(op, 4326, &out).unwrap()["features"].as_array().unwrap().len(), out.len());
            let n = out.len();
            assert_eq!(mutations(op, out).len(), n);
        }
    }
    #[test]
    fn analysis_output_follows_web_schema_and_rejects_bad_parameters() {
        let c = AtomicBool::new(false);
        let p = points();
        let a = [square("a", 106., 10., 0.018, json!({"name": "A"}))];
        let count = execute(&req(AlgorithmId::CountPointsInPolygon), &a, &p, &c, 4326).unwrap();
        assert_eq!(attributes(AlgorithmId::CountPointsInPolygon, &count[0]), json!({"source_feature_id": "a", "point_count": 5, "input_name": "A"}));
        let near = execute(&req(AlgorithmId::NearestNeighbour), &p[..1], &a, &c, 4326).unwrap();
        let near = attributes(AlgorithmId::NearestNeighbour, &near[0]);
        assert_eq!((near["source_feature_id"].clone(), near["overlay_feature_id"].clone(), near["overlay_name"].clone()), (json!("p0"), json!("a"), json!("A")));
        assert_eq!((near["input_v"].clone(), near["input_k"].clone(), near["distance"].clone()), (json!(0.0), json!("x"), json!(0.0)));
        // Grid cells aggregate several points: no single source feature and no input fields.
        let kde = execute(&with(AlgorithmId::KdeHeatmap, json!({"radius": 0.01, "cell_size": 0.005})), &p, &[], &c, 4326).unwrap();
        let cell = attributes(AlgorithmId::KdeHeatmap, &kde[0]);
        assert!(cell["source_feature_id"].is_null() && cell["density"].as_f64().unwrap() > 0. && !cell.as_object().unwrap().keys().any(|k| k.starts_with("input_")));
        // Unary shape tools keep the source attributes unchanged.
        let centroid = execute(&req(AlgorithmId::Centroids), &a, &[], &c, 4326).unwrap();
        assert_eq!(attributes(AlgorithmId::Centroids, &centroid[0]), json!({"name": "A"}));
        for bad in [json!({}), json!({"tolerance": "0.1"}), json!({"tolerance": 0}), json!({"tolerance": 0.1, "extra": 1})] {
            assert_eq!(execute(&with(AlgorithmId::Simplify, bad), &a, &[], &c, 4326).unwrap_err(), "INVALID_PARAMETERS");
        }
        assert_eq!(execute(&with(AlgorithmId::SplitByAttribute, json!({"field": "k", "value": "x".repeat(MAX_PARAMETERS)})), &p, &[], &c, 4326).unwrap_err(), "INVALID_PARAMETERS");
        let mut d = req(AlgorithmId::Centroids);
        d.distance = Some(1.);
        assert_eq!(execute(&d, &a, &[], &c, 4326).unwrap_err(), "UNEXPECTED_DISTANCE");
        assert_eq!(execute(&req(AlgorithmId::Centroids), &a, &a, &c, 4326).unwrap_err(), "UNEXPECTED_OVERLAY");
        // Mixed families on one side are refused, never silently filtered.
        let mixed = [a[0].clone(), p[0].clone()];
        assert_eq!(execute(&req(AlgorithmId::Centroids), &mixed, &[], &c, 4326).unwrap_err(), "UNSUPPORTED_LOCAL_PROCESSING_PROFILE");
        let refs = vec![FeatureRef { layer: "root".into(), feature: Uuid::new_v4() }];
        let mut needs_b = req(AlgorithmId::DistanceMatrix);
        needs_b.left = refs.clone();
        assert_eq!(needs_b.validate().unwrap_err(), "OVERLAY_REQUIRED");
        let mut unary = req(AlgorithmId::Dbscan);
        (unary.left, unary.right) = (refs.clone(), refs);
        assert_eq!(unary.validate().unwrap_err(), "UNEXPECTED_OVERLAY");
    }
}
