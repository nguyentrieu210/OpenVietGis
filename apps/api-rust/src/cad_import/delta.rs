//! R048 CAD -> GIS preview over the existing native DXF decoder.
//! No writes. The caller retains authoritative ACL, revision and PostGIS checks.
use super::{placement, CadError, Inspect};
use crate::{cad_dxf::Unit, connectors::transfer_worker::WorkerError, transfers::codec::Geom};
use ovg_storage::editing::domain::validate_feature_id;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

const LIMIT: usize = 25 * 1024 * 1024;
type Result<T> = std::result::Result<T, WorkerError>;

#[derive(Deserialize)]
pub(crate) struct Preview {
    document_id: Uuid,
    version: i32,
    entity_summary: Value,
    original_sha: String,
    candidate_sha: String,
    imported_content_revision: String,
    current_content_revision: String,
    imported_schema_revision: String,
    current_schema_revision: String,
}

pub(super) fn invalid(msg: &str) -> WorkerError {
    WorkerError::coded("CAD_DELTA_UNSUPPORTED", msg)
}
fn conflict(code: &'static str, msg: &str) -> WorkerError {
    let mut e = WorkerError::coded(code, msg);
    e.status = axum::http::StatusCode::CONFLICT;
    e
}
fn check(bytes: &[u8], expected: &str) -> Result<()> {
    if bytes.is_empty() || bytes.len() > LIMIT {
        return Err(invalid("Native DXF byte limit"));
    }
    if hex::encode(Sha256::digest(bytes)) != expected {
        return Err(conflict("STALE_CAD_REVISION", "CAD blob digest changed"));
    }
    Ok(())
}

pub(super) struct Entity {
    pub(super) row: Value,
    pub(super) shape: Geom,
}
pub(super) type Index = BTreeMap<String, Entity>;

/// An unresolved format has an explicit compatibility result. Validation
/// failures never trigger Python fallback.
pub(super) fn index(bytes: &[u8], unit: Unit) -> Result<Option<Index>> {
    let report = match (Inspect {
        units: unit,
        crs_code: 3857,
        curve_tolerance_m: None,
    })
    .inspect(bytes, true)
    {
        Ok(v) => v,
        Err(CadError::Compatibility) => return Ok(None),
        Err(CadError::Validation(code, message)) => return Err(WorkerError::coded(code, &message)),
        Err(CadError::Internal(message)) => return Err(WorkerError::internal(&message)),
    };
    if report["loss_report"]["requires_acknowledgement"] != false {
        return Err(invalid(
            "Native delta requires a homogeneous, exact straight XY drawing",
        ));
    }
    let features = report["features"]
        .as_array()
        .ok_or_else(|| invalid("Missing DXF features"))?;
    let by_id: BTreeMap<_, _> = features
        .iter()
        .filter_map(|f| f["feature_id"].as_str().map(|id| (id, f)))
        .collect();
    let mut out = BTreeMap::new();
    for row in report["entity_summary"]["entity_mapping"]
        .as_array()
        .ok_or_else(|| invalid("Missing DXF mapping"))?
    {
        let handle = row["handle"].as_str().unwrap_or("").to_ascii_uppercase();
        if handle.is_empty()
            || handle.len() > 32
            || !handle.bytes().all(|c| c.is_ascii_hexdigit())
            || row["disposition"] != "mapped"
            || out.contains_key(&handle)
        {
            return Err(invalid("Ambiguous or unsupported native handle"));
        }
        let feature = row["feature_id"]
            .as_str()
            .and_then(|id| by_id.get(id))
            .ok_or_else(|| invalid("Missing DXF feature"))?;
        let shape: Geom = serde_json::from_value(feature["geometry"].clone())
            .map_err(|_| invalid("Invalid DXF geometry"))?;
        out.insert(
            handle,
            Entity {
                row: row.clone(),
                shape,
            },
        );
    }
    Ok(Some(out))
}

pub(super) fn same_mapping(a: &Value, b: &Value) -> bool {
    ["entity", "layer", "family"]
        .iter()
        .all(|&key| a[key] == b[key])
}

pub(super) fn linked(base: &Index, mapping: &Value) -> Result<BTreeMap<String, String>> {
    let rows = mapping
        .as_array()
        .ok_or_else(|| invalid("Native delta requires complete one-to-one mapping"))?;
    if rows.len() > 10000 {
        return Err(invalid("Native delta requires complete one-to-one mapping"));
    }
    let mut links = BTreeMap::new();
    let mut ids = BTreeSet::new();
    for row in rows {
        let handle = row["handle"].as_str().unwrap_or("").to_ascii_uppercase();
        let Some(original) = base.get(&handle) else {
            return Err(invalid("Native link is missing, duplicate, or not exact"));
        };
        if links.contains_key(&handle) || row["disposition"] != "mapped" {
            return Err(invalid("Native link is missing, duplicate, or not exact"));
        }
        let raw = row["feature_id"]
            .as_str()
            .ok_or_else(|| invalid("Native link has invalid feature identity"))?;
        let fid = validate_feature_id(raw)
            .map_err(|_| invalid("Native link has invalid feature identity"))?;
        if !same_mapping(row, &original.row) {
            return Err(invalid("Native link mapping disagrees with base blob"));
        }
        ids.insert(fid.clone());
        links.insert(handle, fid);
    }
    if links.len() != base.len() || ids.len() != links.len() {
        return Err(invalid("Native delta requires complete one-to-one mapping"));
    }
    Ok(links)
}

impl Preview {
    pub(crate) fn run(&self, original: &[u8], candidate: &[u8]) -> Result<Value> {
        check(original, &self.original_sha)?;
        check(candidate, &self.candidate_sha)?;
        if self.imported_content_revision != self.current_content_revision
            || self.imported_schema_revision != self.current_schema_revision
        {
            return Err(conflict(
                "STALE_SOURCE_REVISION",
                "GIS base diverged; review conflict",
            ));
        }
        let placement = placement::reviewed(&self.entity_summary, self.document_id, self.version)?;
        let unit = placement::unit(placement.unit());
        let Some(base) = index(original, unit)? else {
            return Ok(json!({"requires_format_adapter":true}));
        };
        let Some(next) = index(candidate, unit)? else {
            return Ok(json!({"requires_format_adapter":true}));
        };
        let links = linked(&base, &self.entity_summary["entity_mapping"])?;
        if !base.keys().eq(next.keys()) {
            return Err(invalid(
                "Create/delete/handle regeneration requires a separate impact review",
            ));
        }
        let mut ops = Vec::new();
        for (handle, old) in base {
            let new = &next[&handle];
            if !same_mapping(&old.row, &new.row) {
                return Err(invalid(
                    "Entity type or layer change requires mapping review",
                ));
            }
            if old.shape == new.shape {
                continue;
            }
            if ops.len() >= 1000 {
                return Err(invalid("Native delta exceeds 1000 updates"));
            }
            let shape = placement::transform(new.shape.clone(), |p| {
                placement.web_point(p).map_err(placement::georef)
            })?;
            ops.push(json!({"op_type":"update","feature_id":links[&handle],"geometry":shape}));
        }
        Ok(json!({"ok":true,"operations":ops}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn drawing(x: f64, handle: &str) -> Vec<u8> {
        format!("0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n6\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nPOINT\n5\n{handle}\n100\nAcDbEntity\n8\nSURVEY\n100\nAcDbPoint\n10\n{x}\n20\n2\n30\n0\n0\nENDSEC\n0\nEOF\n").into_bytes()
    }
    fn request(a: &[u8], b: &[u8]) -> Preview {
        serde_json::from_value(json!({
            "document_id":Uuid::from_u128(1),"version":1,
            "original_sha":hex::encode(Sha256::digest(a)),"candidate_sha":hex::encode(Sha256::digest(b)),
            "imported_content_revision":"a","current_content_revision":"a","imported_schema_revision":"b","current_schema_revision":"b",
            "entity_summary":{
                "placement":{"algorithm":"similarity-grid-2d-v1","units":"meter","crs_code":3857,
                "controls":[[[0.,0.],[100.,200.]],[[10.,0.],[110.,200.]],[[0.,10.],[100.,210.]]],
                "tolerance_grid_m":0.000001,"max_scale_deviation":0.01},
                "entity_mapping":[{"handle":"A1","feature_id":"dxf_1","entity":"POINT","layer":"SURVEY","family":"Point","disposition":"mapped"}]
            }
        })).unwrap()
    }
    #[test]
    fn native_preview_updates_handle_and_preserves_input() {
        let a = drawing(1., "A1");
        let b = drawing(3., "A1");
        let result = request(&a, &b).run(&a, &b).unwrap();
        assert_eq!(result["operations"].as_array().unwrap().len(), 1);
        let op = &result["operations"][0];
        assert_eq!(op["feature_id"], "dxf_1");
        assert_eq!(op["op_type"], "update");
        assert!((op["geometry"]["coordinates"][0].as_f64().unwrap() - 103.).abs() < 1e-9);
        assert!((op["geometry"]["coordinates"][1].as_f64().unwrap() - 202.).abs() < 1e-9);
        assert_eq!(
            request(&a, &a).run(&a, &a).unwrap()["operations"],
            json!([])
        );
        let c = drawing(3., "B1");
        assert_eq!(
            request(&a, &c).run(&a, &c).unwrap_err().code,
            Some("CAD_DELTA_UNSUPPORTED")
        );
    }
    /// One POINT in the `*Model_Space` definition, one in ENTITIES.
    fn model_block_drawing(first: f64) -> Vec<u8> {
        let point = |handle: &str, x: f64| {
            format!("0\nPOINT\n5\n{handle}\n330\n1F\n100\nAcDbEntity\n8\nSURVEY\n100\nAcDbPoint\n10\n{x}\n20\n2\n30\n0\n")
        };
        format!(
            "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n6\n0\nENDSEC\n\
             0\nSECTION\n2\nTABLES\n0\nBLOCK_RECORD\n5\n1F\n2\n*Model_Space\n0\nENDSEC\n\
             0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n5\n20\n2\n*Model_Space\n{}0\nENDBLK\n5\n21\n0\nENDSEC\n\
             0\nSECTION\n2\nENTITIES\n{}0\nENDSEC\n0\nEOF\n",
            point("F2", first),
            point("A1", 7.)
        )
        .into_bytes()
    }

    /// UNVERIFIED (not run). Block rows take the first Feature IDs; a native
    /// draft patches ENTITIES rows only and defers an edited block row.
    #[test]
    fn model_block_rows_keep_feature_identity_and_draft_guard() {
        let a = model_block_drawing(1.);
        let b = model_block_drawing(3.);
        let mut req = request(&a, &b);
        req.entity_summary["entity_mapping"] = json!([
            {"handle":"F2","feature_id":"dxf_1","entity":"POINT","layer":"SURVEY","family":"Point","disposition":"mapped"},
            {"handle":"A1","feature_id":"dxf_2","entity":"POINT","layer":"SURVEY","family":"Point","disposition":"mapped"}
        ]);
        let result = req.run(&a, &b).unwrap();
        assert_eq!(result["operations"].as_array().unwrap().len(), 1);
        assert_eq!(result["operations"][0]["feature_id"], "dxf_1");

        let fitted = placement::reviewed(&req.entity_summary, req.document_id, 1).unwrap();
        let draft = |first: f64, second: f64| {
            let local: Vec<_> = [("dxf_1", first), ("dxf_2", second)]
                .into_iter()
                .map(|(id, x)| json!({"feature_id":id,"geometry":{"type":"Point","coordinates":[x, 2.]}}))
                .collect();
            let projected: Vec<_> = [("dxf_1", first), ("dxf_2", second)]
                .into_iter()
                .map(|(id, x)| {
                    let p = fitted.web_point([x, 2.]).unwrap();
                    json!({"feature_id":id,"geometry":{"type":"Point","coordinates":p}})
                })
                .collect();
            super::super::native_draft::rewrite(
                &a,
                &req.entity_summary["entity_mapping"],
                &projected,
                &local,
                &fitted,
            )
            .unwrap()
        };
        assert_eq!(draft(1., 7.), Some((a.clone(), Vec::new())));
        assert_eq!(draft(1., 9.).unwrap().1, ["A1"]);
        assert!(draft(5., 7.).is_none());
    }
    #[test]
    fn stale_and_invalid_mapping_fail_closed() {
        let a = drawing(1., "A1");
        let b = drawing(3., "A1");
        let mut req = request(&a, &b);
        req.current_content_revision = "changed".into();
        assert_eq!(
            req.run(&a, &b).unwrap_err().status,
            axum::http::StatusCode::CONFLICT
        );
        let mut req = request(&a, &b);
        req.entity_summary["entity_mapping"][0]["layer"] = json!("other");
        assert_eq!(
            req.run(&a, &b).unwrap_err().code,
            Some("CAD_DELTA_UNSUPPORTED")
        );
        assert_eq!(
            request(&a, &b).run(&b, &b).unwrap_err().code,
            Some("STALE_CAD_REVISION")
        );
    }
}
