//! Exercise the real, resource-bounded connector child with no interpreter.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf, process::Command};
use uuid::Uuid;

struct Work(PathBuf);
impl Work {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("ovg-cad-delta-test-{}", Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn run(&self, request: &Value, before: &[u8], after: &[u8]) -> (Value, Option<Value>) {
        fs::write(
            self.0.join("request.json"),
            serde_json::to_vec(request).unwrap(),
        )
        .unwrap();
        fs::write(self.0.join("upload"), before).unwrap();
        fs::write(self.0.join("candidate"), after).unwrap();
        let result_path = self.0.join("result");
        if result_path.exists() {
            fs::remove_file(&result_path).unwrap();
        }
        let out = Command::new(env!("CARGO_BIN_EXE_openvietgis-api-rust"))
            .arg("--connector-transfer")
            .arg(&self.0)
            .env("OPENVIETGIS_CAD_PYTHON", self.0.join("no-python.exe"))
            .env(
                "OPENVIETGIS_VECTOR_CODEC_PYTHON",
                self.0.join("no-python.exe"),
            )
            .output()
            .unwrap();
        assert!(out.status.success(), "{:?}", out.stderr);
        let meta: Value = serde_json::from_slice(&out.stdout).unwrap();
        let data = if meta["ok"] == true {
            Some(serde_json::from_slice(&fs::read(result_path).unwrap()).unwrap())
        } else {
            assert!(!result_path.exists());
            None
        };
        assert_eq!(fs::read(self.0.join("upload")).unwrap(), before);
        assert_eq!(fs::read(self.0.join("candidate")).unwrap(), after);
        (meta, data)
    }
}
impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn entity(handle: &str, x: f64) -> String {
    format!("0\nPOINT\n5\n{handle}\n100\nAcDbEntity\n8\nSURVEY\n100\nAcDbPoint\n10\n{x}\n20\n2\n30\n0\n")
}
fn drawing(entities: &[String]) -> Vec<u8> {
    format!("0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n6\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n{}0\nENDSEC\n0\nEOF\n",entities.concat()).into_bytes()
}
fn request(a: &[u8], b: &[u8]) -> Value {
    json!({
        "action":"preview_native_cad","document_id":Uuid::from_u128(1),"version":1,
        "original_sha":hex::encode(Sha256::digest(a)),"candidate_sha":hex::encode(Sha256::digest(b)),
        "imported_content_revision":"a".repeat(64),"current_content_revision":"a".repeat(64),
        "imported_schema_revision":"b".repeat(64),"current_schema_revision":"b".repeat(64),
        "entity_summary":{
            "placement":{"algorithm":"similarity-grid-2d-v1","units":"meter","crs_code":3857,
            "controls":[[[0.,0.],[100.,200.]],[[10.,0.],[110.,200.]],[[0.,10.],[100.,210.]]],
            "tolerance_grid_m":0.000001,"max_scale_deviation":0.01},
            "entity_mapping":[
                {"handle":"A1","feature_id":"original-a","entity":"POINT","layer":"SURVEY","family":"Point","disposition":"mapped"},
                {"handle":"B2","feature_id":"original-b","entity":"POINT","layer":"SURVEY","family":"Point","disposition":"mapped"}
            ]
        }
    })
}

#[test]
fn actual_rust_child_preserves_handle_identity_with_reordered_entities_and_no_python() {
    let w = Work::new();
    let a = drawing(&[entity("A1", 1.), entity("B2", 4.)]);
    let b = drawing(&[entity("B2", 4.), entity("A1", 3.)]);
    let req = request(&a, &b);
    let (meta, data) = w.run(&req, &a, &b);
    assert_eq!(meta["ok"], true);
    let data = data.unwrap();
    assert_eq!(data["operations"].as_array().unwrap().len(), 1);
    let op = &data["operations"][0];
    assert_eq!(op["feature_id"], "original-a");
    assert_eq!(op["op_type"], "update");
    assert!((op["geometry"]["coordinates"][0].as_f64().unwrap() - 103.).abs() < 1e-9);
    assert!((op["geometry"]["coordinates"][1].as_f64().unwrap() - 202.).abs() < 1e-9);
    let mut stale = req.clone();
    stale["current_schema_revision"] = json!("c".repeat(64));
    let (meta, _) = w.run(&stale, &a, &b);
    assert_eq!(meta["status"], 409);
    assert_eq!(meta["code"], "STALE_SOURCE_REVISION");
    let mut wrong = req.clone();
    wrong["candidate_sha"] = json!("0".repeat(64));
    let (meta, _) = w.run(&wrong, &a, &b);
    assert_eq!(meta["status"], 409);
    assert_eq!(meta["code"], "STALE_CAD_REVISION");
    let c = drawing(&[entity("A1", 3.)]);
    let (meta, _) = w.run(&request(&a, &c), &a, &c);
    assert_eq!(meta["status"], 422);
    assert_eq!(meta["code"], "CAD_DELTA_UNSUPPORTED");
    // The native reader explicitly declines unresolved format bytes.
    // It must not fabricate a successful empty edit list.
    let c = b"unqualified-format";
    let (meta, data) = w.run(&request(&a, c), &a, c);
    assert_eq!(meta["ok"], true);
    assert_eq!(data.unwrap(), json!({"requires_format_adapter":true}));
}
