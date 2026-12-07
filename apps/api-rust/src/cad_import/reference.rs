//! SPEC 102 read-only CAD reference for the GIS map: the stored DXF version through the
//! native decoder, placed with the canonical `ovg_core::cad_placement` fit. Writes nothing;
//! the caller keeps ACL, scope and revision checks.
use super::{delta, placement, unsupported_dxf, CadError, Inspect};
use crate::{connectors::transfer_worker::WorkerError, transfers::codec::Geom};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

type Result<T> = std::result::Result<T, WorkerError>;

#[derive(Deserialize)]
pub(crate) struct Reference {
    document_id: Uuid,
    version: i32,
    sha256: String,
    /// Explicit controls, refitted here and never stored.
    #[serde(default)]
    georef: Option<placement::Request>,
    /// Summary of a succeeded import conversion of exactly this version (reviewed placement).
    #[serde(default)]
    entity_summary: Value,
}

impl Reference {
    pub(crate) fn run(&self, bytes: &[u8]) -> Result<Value> {
        delta::check(bytes, &self.sha256)?;
        let fitted = match &self.georef {
            Some(request) => request.fit(self.document_id, self.version)?,
            None => placement::reviewed(&self.entity_summary, self.document_id, self.version)?,
        };
        let report = match (Inspect {
            units: placement::unit(fitted.unit()),
            crs_code: 3857,
            curve_tolerance_m: None,
        })
        .inspect(bytes, true)
        {
            Ok(v) => v,
            Err(CadError::Compatibility) => return Err(unsupported_dxf()),
            Err(CadError::Validation(code, message)) => {
                return Err(WorkerError::coded(code, &message))
            }
            Err(CadError::Internal(message)) => return Err(WorkerError::internal(&message)),
        };
        let by_id: BTreeMap<&str, &Value> = report["features"]
            .as_array()
            .ok_or_else(|| delta::invalid("Missing DXF features"))?
            .iter()
            .filter_map(|f| f["feature_id"].as_str().map(|id| (id, f)))
            .collect();
        let mut features = Vec::new();
        let mut handles = BTreeSet::new();
        for row in report["entity_summary"]["entity_mapping"]
            .as_array()
            .ok_or_else(|| delta::invalid("Missing DXF mapping"))?
        {
            // Unsupported and secondary-family entities stay in the loss report, never guessed.
            if row["disposition"] != "mapped" {
                continue;
            }
            let handle = row["handle"].as_str().unwrap_or("").to_ascii_uppercase();
            if handle.is_empty()
                || handle.len() > 32
                || !handle.bytes().all(|c| c.is_ascii_hexdigit())
            {
                return Err(delta::invalid("Ambiguous or unsupported native handle"));
            }
            // handle-link needs one feature per handle, as in the native delta index.
            if !handles.insert(handle.clone()) {
                return Err(delta::invalid("Ambiguous or unsupported native handle"));
            }
            let feature = row["feature_id"]
                .as_str()
                .and_then(|id| by_id.get(id))
                .ok_or_else(|| delta::invalid("Missing DXF feature"))?;
            let shape: Geom = serde_json::from_value(feature["geometry"].clone())
                .map_err(|_| delta::invalid("Invalid DXF geometry"))?;
            let shape =
                placement::transform(shape, |p| fitted.web_point(p).map_err(placement::georef))?;
            features.push(json!({"handle":handle,"layer":row["layer"],"entity":row["entity"],"geometry":shape}));
        }
        let summary = &report["entity_summary"];
        let placement_source = if self.georef.is_some() {
            "request"
        } else {
            "reviewed_conversion"
        };
        Ok(json!({
            "ok": true,
            "crs_code": 3857,
            "sha256": report["sha256"],
            "placement": fitted.metadata(self.document_id, self.version),
            "placement_source": placement_source,
            "units": summary["units"],
            "declared_insunits": summary["declared_insunits"],
            "published_family": summary["published_family"],
            "entity_counts": summary["entity_counts"],
            "loss_report": report["loss_report"],
            "survey_grade": false,
            "features": features,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn drawing() -> Vec<u8> {
        let mut out = String::from("0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n6\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n");
        for (handle, x, y) in [("1A", 0., 0.), ("1B", 10., 0.), ("2C", 0., 10.)] {
            out.push_str(&format!("0\nPOINT\n5\n{handle}\n100\nAcDbEntity\n8\nSURVEY\n100\nAcDbPoint\n10\n{x}\n20\n{y}\n30\n0\n"));
        }
        out.push_str("0\nENDSEC\n0\nEOF\n");
        out.into_bytes()
    }
    fn controls() -> Value {
        json!([
            [[0., 0.], [11800000., 1200000.]],
            [[10., 0.], [11800010., 1200000.]],
            [[0., 10.], [11800000., 1200010.]]
        ])
    }
    fn request(bytes: &[u8], georef: bool) -> Reference {
        let doc = Uuid::from_u128(7);
        let meta = json!({"algorithm":"similarity-grid-2d-v1","units":"meter","crs_code":3857,"controls":controls(),"tolerance_grid_m":0.001,"max_scale_deviation":0.01});
        let georef = if georef {
            json!({"crs_code":3857,"units":"meter","controls":controls(),"tolerance_m":0.001,"max_scale_deviation":0.01})
        } else {
            Value::Null
        };
        serde_json::from_value(json!({
            "document_id": doc, "version": 2, "sha256": hex::encode(Sha256::digest(bytes)),
            "georef": georef,
            "entity_summary": {"placement": meta},
        }))
        .unwrap()
    }

    #[test]
    fn keeps_handles_and_places_with_the_canonical_fit() {
        let bytes = drawing();
        for georef in [false, true] {
            let out = request(&bytes, georef).run(&bytes).unwrap();
            assert_eq!(out["crs_code"], 3857);
            let features = out["features"].as_array().unwrap();
            let handles: Vec<_> = features
                .iter()
                .map(|f| f["handle"].as_str().unwrap())
                .collect();
            assert_eq!(handles, ["1A", "1B", "2C"]);
            let c = &features[1]["geometry"]["coordinates"];
            assert!((c[0].as_f64().unwrap() - 11800010.).abs() < 1e-6);
            assert!((c[1].as_f64().unwrap() - 1200000.).abs() < 1e-6);
            assert_eq!(out["placement"]["survey_grade"], false);
        }
    }

    /// Same analytic similarity as the TS contract test "placement matches the Rust reference
    /// worker" (packages/spatial-workspace/tests/spatial-reference.test.mjs).
    #[test]
    fn rotated_millimetre_drawing_matches_the_analytic_similarity() {
        let (s, t, u) = (1.0004_f64, 0.3_f64, 0.001_f64);
        let q = |x: f64, y: f64| {
            [
                11800000. + s * u * (t.cos() * x - t.sin() * y),
                1200000. + s * u * (t.sin() * x + t.cos() * y),
            ]
        };
        let controls: Vec<Value> = [(0., 0.), (10000., 0.), (0., 10000.), (10000., 10000.)]
            .iter()
            .map(|&(x, y)| json!([[x, y], q(x, y)]))
            .collect();
        let bytes = "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nPOINT\n5\n3F\n100\nAcDbEntity\n8\nSURVEY\n100\nAcDbPoint\n10\n2500\n20\n7500\n30\n0\n0\nENDSEC\n0\nEOF\n".as_bytes();
        let reference: Reference = serde_json::from_value(json!({
            "document_id": Uuid::from_u128(9), "version": 1, "sha256": hex::encode(Sha256::digest(bytes)),
            "georef": {"crs_code":3857,"units":"millimeter","controls":controls,"tolerance_m":0.001,"max_scale_deviation":0.01},
        }))
        .unwrap();
        let out = reference.run(bytes).unwrap();
        assert_eq!(out["features"][0]["handle"], "3F");
        assert_eq!(out["placement_source"], "request");
        let c = &out["features"][0]["geometry"]["coordinates"];
        let e = q(2500., 7500.);
        assert!((c[0].as_f64().unwrap() - e[0]).abs() < 1e-6);
        assert!((c[1].as_f64().unwrap() - e[1]).abs() < 1e-6);
    }

    #[test]
    fn refuses_changed_bytes_and_missing_placement() {
        let bytes = drawing();
        let mut stale = request(&bytes, false);
        stale.sha256 = "0".repeat(64);
        assert_eq!(
            stale.run(&bytes).unwrap_err().code,
            Some("STALE_CAD_REVISION")
        );
        let mut missing = request(&bytes, false);
        missing.entity_summary = json!({});
        let doubled = String::from_utf8(bytes.clone())
            .unwrap()
            .replace("\n5\n1B\n", "\n5\n1A\n");
        let doubled = doubled.into_bytes();
        // Refused either by the decoder or by the one-feature-per-handle check.
        assert!(request(&doubled, false).run(&doubled).is_err());
        assert_eq!(
            missing.run(&bytes).unwrap_err().code,
            Some("CAD_GEOREFERENCE_INVALID")
        );
    }
}
