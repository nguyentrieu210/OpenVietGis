use super::transfer_worker::WorkerError;
use crate::transfers::{
    codec::fingerprint,
    geopackage::{self, SyncReadError},
};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Deserialize)]
pub(super) struct Sync {
    expected_crs_code: i32,
    expected_geometry_family: String,
    field_types: BTreeMap<String, String>,
    server_features: Vec<ServerFeature>,
    base_content_revision: String,
    base_schema_revision: String,
    allow_deletes: bool,
}
#[derive(Deserialize)]
struct ServerFeature {
    feature_id: String,
    attributes: Value,
    geometry_geojson: Value,
}

fn coordinates(raw: &Value, depth: u8) -> Result<Value, WorkerError> {
    if depth > 4 {
        return Err(WorkerError::invalid(
            "Geometry coordinate nesting exceeds supported 2D depth.",
        ));
    }
    if let Some(list) = raw.as_array() {
        return list
            .iter()
            .map(|v| coordinates(v, depth + 1))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array);
    }
    let n = raw
        .as_f64()
        .ok_or_else(|| WorkerError::invalid("Geometry coordinates must be finite numbers."))?;
    Ok(json!(if n == 0.0 { 0.0 } else { n }))
}
fn geometry(raw: &Value) -> Result<Value, WorkerError> {
    let ty = raw["type"]
        .as_str()
        .filter(|t| matches!(*t, "Point" | "LineString" | "Polygon"))
        .ok_or_else(|| WorkerError::invalid("Unsupported geometry type for sync."))?;
    Ok(json!({"type":ty,"coordinates":coordinates(&raw["coordinates"],0)?}))
}
fn same(left: &Value, right: &Value) -> bool {
    if left.is_number() && right.is_number() {
        left.as_f64() == right.as_f64()
    } else {
        left == right
    }
}
impl Sync {
    pub(super) fn plan(mut self, path: &Path) -> Result<Value, WorkerError> {
        let mut report =
            geopackage::sync_records(path, self.expected_crs_code).map_err(|e| match e {
                SyncReadError::InvalidFormat(msg) => WorkerError::coded("INVALID_GEOPACKAGE", msg),
                SyncReadError::InvalidLayer(msg) => WorkerError::invalid(&msg),
                SyncReadError::Output(err) => err.into(),
            })?;
        if let Some(f) = report["findings"].as_array().and_then(|v| v.first()) {
            return Err(WorkerError::invalid(&format!(
                "Uploaded GeoPackage validation failed ({}): {}",
                f["code"].as_str().unwrap_or(""),
                f["message"].as_str().unwrap_or("")
            )));
        }
        if report["dimensions"] != "XY" {
            return Err(WorkerError::invalid(
                "Only 2D XY GeoPackage layers are supported for sync.",
            ));
        }
        if report["geometry_family"] != self.expected_geometry_family {
            return Err(WorkerError::invalid(&format!("Uploaded GeoPackage geometry family '{}' does not match layer geometry family '{}'.",report["geometry_family"].as_str().unwrap_or(""),self.expected_geometry_family)));
        }
        let server = BTreeMap::from_iter(
            self.server_features
                .into_iter()
                .map(|f| (f.feature_id.clone(), f)),
        );
        self.field_types
            .retain(|id, _| id != "fid" && id != "ovg_feature_id");
        let mut ids = BTreeSet::new();
        let mut ops = BTreeMap::new();
        let (mut creates, mut updates, mut unchanged, mut deletes) = (0, 0, 0, 0);
        let too_many =
            || WorkerError::invalid("Sync push exceeds maximum 1,000 changed operations");
        let Value::Array(rows) = report["features"].take() else {
            return Err(WorkerError::internal(
                "Invalid GeoPackage inspection result.",
            ));
        };
        for mut row in rows {
            let id = row["feature_id"]
                .as_str()
                .ok_or_else(|| {
                    WorkerError::invalid("Uploaded feature_id must be a non-empty string.")
                })?
                .to_owned();
            if !ids.insert(id.clone()) {
                return Err(WorkerError::invalid(&format!(
                    "Duplicate feature_id in uploaded features: {id}"
                )));
            }
            let existing = server.get(&id);
            let geom = geometry(&row["geometry"])?;
            let changed_geom = match existing {
                None => true,
                Some(f) => geom != geometry(&f.geometry_geojson)?,
            };
            let mut attrs = Map::new();
            let mut changed = Vec::new();
            for (key, kind) in &self.field_types {
                let mut val = row["attributes"]
                    .get_mut(key)
                    .map(Value::take)
                    .unwrap_or(Value::Null);
                if kind == "decimal" {
                    if let Some(n) = val
                        .as_str()
                        .and_then(|s| s.parse::<bigdecimal::BigDecimal>().ok())
                    {
                        val = Value::String(n.normalized().to_plain_string())
                    }
                }
                let old = existing.map(|f| &f.attributes[key]).unwrap_or(&Value::Null);
                if !same(old, &val) {
                    changed.push(key)
                }
                attrs.insert(key.clone(), val);
            }
            if existing.is_some() && !changed_geom && changed.is_empty() {
                unchanged += 1;
                continue;
            }
            let kind = if existing.is_some() {
                updates += 1;
                "update"
            } else {
                creates += 1;
                "create"
            };
            ops.insert(id.clone(),json!({"feature_id":id,"op_type":kind,"geometry":geom,"properties":attrs,"changed_fields":changed,"geometry_changed":changed_geom}));
            if ops.len() > 1000 {
                return Err(too_many());
            }
        }
        let mut omitted = Vec::new();
        for id in server.keys().filter(|id| !ids.contains(*id)) {
            if self.allow_deletes {
                ops.insert(id.clone(),json!({"feature_id":id,"op_type":"delete","geometry":{},"properties":{},"changed_fields":[],"geometry_changed":false}));
                deletes += 1;
                if ops.len() > 1000 {
                    return Err(too_many());
                }
            } else {
                omitted.push(id)
            }
        }
        let operations: Vec<Value> = ops.into_values().collect();
        let intent:Vec<_>=operations.iter().map(|op|json!({"feature_id":op["feature_id"],"op_type":op["op_type"],"geometry":op["geometry"],"properties":op["properties"]})).collect();
        let hash = fingerprint(
            &json!({"base_content_revision":self.base_content_revision,"base_schema_revision":self.base_schema_revision,"operations":intent}),
        );
        Ok(
            json!({"ok":true,"operations":operations,"create_count":creates,"update_count":updates,"unchanged_count":unchanged,"delete_count":deletes,"omitted_server_feature_ids":omitted,"diff_sha256":hash}),
        )
    }
}
