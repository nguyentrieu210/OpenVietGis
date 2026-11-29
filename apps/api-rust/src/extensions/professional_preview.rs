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
/// Typed new-layer review, independent of the original source geometry.
fn line_import_review(
    geo: &Value,
    length: f64,
    kind: &str,
    source: Option<&Value>,
) -> Result<Value, AppError> {
    if !length.is_finite()
        || length <= 0.
        || length > 1e12
        || !matches!(kind, "network_route" | "precision_sketch")
    {
        return Err(bad());
    }
    let features = geo["features"].as_array().ok_or_else(bad)?;
    if geo["type"] != "FeatureCollection" || features.len() != 1 {
        return Err(bad());
    }
    let geometry = features[0]["geometry"].clone();
    ovg_storage::spatial_pins::validate_ready_geojson(&geometry, Some("LineString"), 4326)
        .map_err(|_| bad())?;
    let mut props = json!({"length_map_units":format!("{length:.6}"),"result_kind":kind});
    let mut fields = json!([{"field_id":"length_map_units","type":"decimal","nullable":false},{"field_id":"result_kind","type":"text","nullable":false}]);
    if let Some(p) = source {
        for (key, value) in [
            ("source_id", p["source_id"].as_str()),
            ("source_revision", p["content_revision"].as_str()),
            ("source_schema_revision", p["schema_revision"].as_str()),
        ] {
            let v = value.ok_or_else(bad)?;
            props[key] = json!(format!("pin:{v}"));
            fields
                .as_array_mut()
                .unwrap()
                .push(json!({"field_id":key,"type":"text","nullable":false}));
        }
    }
    let mut canonical = props.clone();
    for f in fields.as_array().unwrap() {
        let key = f["field_id"].as_str().unwrap();
        let def = ovg_storage::editing::domain::FieldDef {
            field_id: key.into(),
            field_type: f["type"].as_str().unwrap().into(),
            nullable: false,
            schema_revision: String::new(),
        };
        canonical[key] = ovg_storage::editing::domain::canonical_attribute(&def, &props[key])
            .map_err(|_| bad())?;
    }
    let output = json!({"type":"FeatureCollection","features":[{"type":"Feature","id":kind,"geometry":geometry,"properties":props}]});
    crate::transfers::verify_vector_roundtrip(&output, &fields, &[canonical], "LineString")?;
    Ok(
        json!({"schema":"openvietgis.vector.import.review.v1","effect":"preview_only","schema_roundtrip_verified":true,"target_crs":4326,"geometry_family":"LineString","row_count":1,"field_schema":fields,"export_geojson":output,"result_kind":kind,"length_precision_decimals":6}),
    )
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
    let review = if route["export_geojson"].is_object() {
        line_import_review(
            &route["export_geojson"],
            route["cost_map_units"].as_f64().ok_or_else(bad)?,
            "network_route",
            Some(&pinned),
        )?
    } else {
        Value::Null
    };
    Ok(
        json!({"source_id":pinned["source_id"],"content_revision":pinned["content_revision"],"schema_revision":pinned["schema_revision"],"result":route,"import_review":review}),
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
            "duplicate"
                | "invalid"
                | "overlap"
                | "dangling"
                | "outside"
                | "gap"
                | "adjacency"
                | "connectivity"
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
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EtlPoint {
    id: String,
    point: [f64; 2],
    attributes: serde_json::Map<String, Value>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EtlTransform {
    operation: String,
    source_crs: u32,
    mapping: Vec<Mapping>,
    features: Vec<EtlPoint>,
}
/// A deterministic, input-only ETL batch. The native import codec is the
/// authority for whether the proposed schema can survive a GeoJSON roundtrip.
fn etl_transform(e: EtlTransform) -> Result<Value, AppError> {
    use ovg_spatial::{Coord2D, PortableTransformKernel, TransformBackend};
    if e.operation != "etl_transform" || e.features.is_empty() || e.features.len() > 100 {
        return Err(bad());
    }
    let mut seen = std::collections::BTreeSet::new();
    for f in &e.features {
        if f.id.is_empty()
            || f.id.len() > 64
            || !f
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            || !seen.insert(&f.id)
        {
            return Err(bad());
        }
    }
    let mapped = etl(Etl {
        operation: "etl_map".into(),
        mapping: e.mapping,
        rows: e.features.iter().map(|f| f.attributes.clone()).collect(),
    })?;
    let rows = mapped["rows"].as_array().ok_or_else(bad)?;
    let kernel = PortableTransformKernel::new();
    let features = e
        .features
        .iter()
        .zip(rows)
        .map(|(f, row)| {
            let p =
                kernel.transform_point(e.source_crs, 4326, Coord2D::new(f.point[0], f.point[1]))?;
            let g = json!({"type":"Point","coordinates":[p.x,p.y]});
            ovg_storage::spatial_pins::validate_ready_geojson(&g, Some("Point"), 4326)
                .map_err(|_| bad())?;
            let mut properties = row.clone();
            // Core infers decimal strings only when a fractional separator
            // is present. Preserve integer-valued exact decimals as "n.0".
            for field in mapped["schema"].as_array().ok_or_else(bad)? {
                if field["type"] == "decimal" {
                    let key = field["field_id"].as_str().ok_or_else(bad)?;
                    if let Some(v) = properties[key].as_str() {
                        if !v.contains('.') {
                            properties[key] = json!(format!("{v}.0"));
                        }
                    }
                }
            }
            Ok(json!({"type":"Feature","id":f.id,"geometry":g,"properties":properties}))
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    let geojson = json!({"type":"FeatureCollection","features":features});
    crate::transfers::verify_etl_roundtrip(&geojson, &mapped["schema"], rows)?;
    Ok(
        json!({"schema":"openvietgis.etl.review.v1","source_crs":e.source_crs,"target_crs":4326,
      "field_schema":mapped["schema"],"row_count":rows.len(),"export_geojson":geojson,
      "schema_roundtrip_verified":true,"effect":"preview_only","scheduled_import":false}),
    )
}
pub(super) async fn preview(read: &mut ProjectRead<'_>, raw: &str) -> Result<Value, AppError> {
    if raw.len() > 16384 || read.is_gis_scoped() || read.actor_type() != "human" {
        return Err(bad());
    }
    let v: Value = serde_json::from_str(raw).map_err(|_| bad())?;
    match v["operation"].as_str() {
        Some("etl_transform") => etl_transform(serde_json::from_str(raw).map_err(|_| bad())?),
        Some("etl_map") => etl(serde_json::from_str(raw).map_err(|_| bad())?),
        Some("snap") => snap(serde_json::from_str(raw).map_err(|_| bad())?),
        Some("repair") => repair(read, serde_json::from_str(raw).map_err(|_| bad())?).await,
        Some("precision_sketch") => {
            let mut output = ovg_spatial::professional_preview::preview(raw)?;
            if output["export_geojson"].is_object() {
                output["import_review"] = line_import_review(
                    &output["export_geojson"],
                    output["length_map_units"].as_f64().ok_or_else(bad)?,
                    "precision_sketch",
                    None,
                )?;
            }
            Ok(output)
        }
        _ => ovg_spatial::professional_preview::preview(raw),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_line_import_roundtrip_keeps_all_vertices_and_provenance() {
        let geo = json!({"type":"FeatureCollection","features":[{"type":"Feature","geometry":{"type":"LineString","coordinates":[[1,2],[1.1,2.2],[1.2,2.3]]},"properties":{}}]});
        let pin = json!({"source_id":"10000000-0000-0000-0000-000000000001","content_revision":"a".repeat(64),"schema_revision":"b".repeat(64)});
        let r = line_import_review(&geo, 12.3456789, "network_route", Some(&pin)).unwrap();
        assert_eq!(
            r["export_geojson"]["features"][0]["geometry"],
            geo["features"][0]["geometry"]
        );
        assert_eq!(
            r["export_geojson"]["features"][0]["properties"]["length_map_units"],
            "12.345679"
        );
        assert_eq!(
            r["export_geojson"]["features"][0]["properties"]["source_revision"],
            format!("pin:{}", "a".repeat(64))
        );
        assert_eq!(
            r,
            line_import_review(&geo, 12.3456789, "network_route", Some(&pin)).unwrap()
        );
        let sketch = line_import_review(&geo, 2., "precision_sketch", None).unwrap();
        assert_eq!(sketch["field_schema"].as_array().unwrap().len(), 2);
        let mut bad_geo = geo;
        bad_geo["features"][0]["geometry"]["coordinates"][1] = json!([1, 2, 3]);
        assert!(line_import_review(&bad_geo, 2., "precision_sketch", None).is_err());
    }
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
    fn etl_transform_roundtrip_preserves_types_and_rejects_inference_loss() {
        let v = json!({"operation":"etl_transform","source_crs":3857,"mapping":[
          {"source":"qty","target":"quantity","kind":"integer","nullable":false},
          {"source":"price","target":"cost","kind":"decimal","nullable":false},
          {"source":"label","target":"label","kind":"text","nullable":false}],
          "features":[{"id":"point_a","point":[111319.49079327357,0],"attributes":{"qty":3,"price":"1.250","label":"Lô A"}}]});
        let r = etl_transform(serde_json::from_value(v.clone()).unwrap()).unwrap();
        assert_eq!(
            r,
            etl_transform(serde_json::from_value(v.clone()).unwrap()).unwrap()
        );
        assert_eq!(
            r["export_geojson"]["features"][0]["properties"]["cost"],
            "1.25"
        );
        assert!(
            (r["export_geojson"]["features"][0]["geometry"]["coordinates"][0]
                .as_f64()
                .unwrap()
                - 1.)
                .abs()
                < 1e-10
        );
        let mut whole = v.clone();
        whole["features"][0]["attributes"]["price"] = json!("2");
        let whole = etl_transform(serde_json::from_value(whole).unwrap()).unwrap();
        assert_eq!(
            whole["export_geojson"]["features"][0]["properties"]["cost"],
            "2.0"
        );
        let mut wrong = v.clone();
        wrong["features"][0]["attributes"]["label"] = json!("123.5");
        assert!(etl_transform(serde_json::from_value(wrong).unwrap()).is_err());
        let mut wrong = v.clone();
        wrong["mapping"][0]["nullable"] = json!(true);
        assert!(etl_transform(serde_json::from_value(wrong).unwrap()).is_err());
        let mut wrong = v;
        let duplicate = wrong["features"][0].clone();
        wrong["features"].as_array_mut().unwrap().push(duplicate);
        assert!(etl_transform(serde_json::from_value(wrong).unwrap()).is_err());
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
