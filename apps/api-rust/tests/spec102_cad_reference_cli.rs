//! SPEC 102 SC-002: the read-only CAD reference through the real, resource-bounded
//! connector child (`--connector-transfer`, action `reference_cad`), not the library call.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fs, path::PathBuf, process::Command};
use uuid::Uuid;

struct Work(PathBuf);
impl Work {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("ovg-cad-reference-test-{}", Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn run(&self, request: &Value, upload: &[u8]) -> (Value, Option<Value>) {
        let result = self.0.join("result");
        if result.exists() {
            fs::remove_file(&result).unwrap();
        }
        fs::write(
            self.0.join("request.json"),
            serde_json::to_vec(request).unwrap(),
        )
        .unwrap();
        fs::write(self.0.join("upload"), upload).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_openvietgis-api-rust"))
            .arg("--connector-transfer")
            .arg(&self.0)
            .output()
            .unwrap();
        assert!(out.status.success(), "{:?}", out.stderr);
        let meta: Value = serde_json::from_slice(&out.stdout).unwrap();
        // The source bytes are only read, and the child writes nothing but its result.
        assert_eq!(fs::read(self.0.join("upload")).unwrap(), upload);
        let names: BTreeSet<String> = fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        let data = if meta["ok"] == true {
            assert_eq!(
                names,
                BTreeSet::from(["request.json".into(), "result".into(), "upload".into()])
            );
            Some(serde_json::from_slice(&fs::read(result).unwrap()).unwrap())
        } else {
            assert_eq!(
                names,
                BTreeSet::from(["request.json".into(), "upload".into()])
            );
            None
        };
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
/// Translation (100, 200), unit scale, no rotation.
fn controls() -> Value {
    json!([
        [[0., 0.], [100., 200.]],
        [[10., 0.], [110., 200.]],
        [[0., 10.], [100., 210.]]
    ])
}
fn reviewed(bytes: &[u8]) -> Value {
    json!({
        "action": "reference_cad", "document_id": Uuid::from_u128(7), "version": 2,
        "sha256": hex::encode(Sha256::digest(bytes)),
        "entity_summary": {"placement": {"algorithm": "similarity-grid-2d-v1", "units": "meter",
            "crs_code": 3857, "controls": controls(), "tolerance_grid_m": 0.000001, "max_scale_deviation": 0.01}},
    })
}

#[test]
fn reviewed_placement_keeps_handles_and_reports_loss() {
    let w = Work::new();
    let bytes = drawing(&[
        entity("A1", 1.),
        entity("B2", 4.),
        "0\nHELIX\n5\nC3\n100\nAcDbEntity\n8\nHELICES\n100\nAcDbSpline\n100\nAcDbHelix\n".into(),
    ]);
    let (meta, data) = w.run(&reviewed(&bytes), &bytes);
    assert_eq!(meta["ok"], true, "{meta}");
    let data = data.unwrap();
    assert_eq!(data["crs_code"], 3857);
    assert_eq!(data["placement_source"], "reviewed_conversion");
    assert_eq!(data["survey_grade"], false);
    assert_eq!(
        data["loss_report"]["unsupported_entities"],
        json!({"HELIX": 1})
    );
    let features = data["features"].as_array().unwrap();
    let handles: Vec<&str> = features
        .iter()
        .map(|f| f["handle"].as_str().unwrap())
        .collect();
    assert_eq!(
        handles,
        ["A1", "B2"],
        "the unsupported HELIX is reported, never drawn"
    );
    for (f, x) in features.iter().zip([101., 104.]) {
        let c = &f["geometry"]["coordinates"];
        assert!(
            (c[0].as_f64().unwrap() - x).abs() < 1e-9
                && (c[1].as_f64().unwrap() - 202.).abs() < 1e-9,
            "{f}"
        );
    }
    let text = data.to_string();
    for leak in ["storage_key", "token", "http://", "https://"] {
        assert!(!text.contains(leak), "result must not carry {leak}");
    }
}

#[test]
fn request_controls_are_refitted_and_failures_write_nothing() {
    let w = Work::new();
    let bytes = drawing(&[entity("A1", 1.)]);
    let mut request = reviewed(&bytes);
    request["entity_summary"] = json!({});
    request["georef"] = json!({"crs_code": 3857, "units": "meter", "controls": controls(),
        "tolerance_m": 0.000001, "max_scale_deviation": 0.01});
    let (meta, data) = w.run(&request, &bytes);
    assert_eq!(meta["ok"], true, "{meta}");
    assert_eq!(data.unwrap()["placement_source"], "request");

    let mut stale = reviewed(&bytes);
    stale["sha256"] = json!("0".repeat(64));
    let (meta, _) = w.run(&stale, &bytes);
    assert_eq!(
        (meta["status"].clone(), meta["code"].clone()),
        (json!(409), json!("STALE_CAD_REVISION"))
    );

    let mut missing = reviewed(&bytes);
    missing["entity_summary"] = json!({});
    let (meta, _) = w.run(&missing, &bytes);
    assert_eq!(
        (meta["status"].clone(), meta["code"].clone()),
        (json!(422), json!("CAD_GEOREFERENCE_INVALID"))
    );
}
