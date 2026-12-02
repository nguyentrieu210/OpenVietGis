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
        for path in [&result_path, &self.0.join("draft.dxf")] {
            if path.exists() {
                fs::remove_file(path).unwrap();
            }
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
fn helix_is_reported_as_loss_without_python_or_unpublished_geometry() {
    let workspace = Work::new();
    let base = drawing(&[
        entity("A1", 1.),
        "0\nHELIX\n5\nB2\n100\nAcDbEntity\n8\nHELICES\n100\nAcDbSpline\n100\nAcDbHelix\n".into(),
    ]);
    let base = String::from_utf8(base).unwrap();
    let request = json!({
        "action": "inspect_cad",
        "units": "meter",
        "crs_code": 3857,
        "curve_tolerance_m": null,
    });

    for version in ["AC1024", "AC1027", "AC1032"] {
        let source = base.replace("AC1024", version);
        let (meta, report) = workspace.run(&request, source.as_bytes(), b"unused");
        assert_eq!(meta["ok"], true, "{version}: {meta}");
        let report = report.unwrap();
        assert_eq!(report["wkts"], json!(["POINT(1.0 2.0)"]));
        assert_eq!(
            report["loss_report"]["unsupported_entities"],
            json!({"HELIX": 1})
        );
        assert_eq!(report["loss_report"]["requires_acknowledgement"], true);
        assert_eq!(report["entity_summary"]["entity_mapping"][1]["handle"], "B2");
        assert_eq!(
            report["entity_summary"]["entity_mapping"][1]["disposition"],
            "unsupported"
        );
    }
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
    let malformed = b"unqualified-format";
    let (meta, data) = w.run(&request(&a, malformed), &a, malformed);
    assert_eq!(meta["status"], 422);
    assert_eq!(meta["code"], "INVALID_DXF");
    assert!(data.is_none());

    // A structurally valid DXF with an unqualified entity still needs the format adapter.
    let unresolved = drawing(&[
        entity("A1", 1.),
        entity("B2", 4.),
        "0\nLOFTEDSURFACE\n5\nC3\n100\nAcDbEntity\n8\nANNOTATION\n100\nAcDbModelerGeometry\n"
            .into(),
    ]);
    let (meta, data) = w.run(&request(&a, &unresolved), &a, &unresolved);
    assert_eq!(meta["ok"], true);
    assert_eq!(data.unwrap(), json!({"requires_format_adapter":true}));
}

/// UNVERIFIED (not run): paper-space records are skipped like ezdxf's
/// `modelspace()`, and the mapping/feature ids count only model space.
#[test]
fn paper_space_records_never_reach_the_model_space_report() {
    let w = Work::new();
    let sheet = "0\nPOINT\n5\nC3\n330\n1B\n100\nAcDbEntity\n67\n1\n410\nLayout1\n8\nSHEET\n100\nAcDbPoint\n10\n9\n20\n9\n30\n0\n\
                 0\nVIEWPORT\n5\nC4\n330\n1B\n100\nAcDbEntity\n67\n1\n8\n0\n100\nAcDbViewport\n10\n0\n20\n0\n";
    let model = |h: &str, x: f64| {
        entity(h, x).replace(&format!("5\n{h}\n"), &format!("5\n{h}\n330\n1F\n"))
    };
    let bytes = format!(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n6\n0\nENDSEC\n\
         0\nSECTION\n2\nTABLES\n0\nBLOCK_RECORD\n5\n1F\n2\n*Model_Space\n0\nBLOCK_RECORD\n5\n1B\n2\n*Paper_Space\n0\nENDSEC\n\
         0\nSECTION\n2\nENTITIES\n{}{sheet}{}0\nENDSEC\n0\nEOF\n",
        model("A1", 1.),
        model("B2", 4.)
    )
    .into_bytes();
    let (meta, report) = w.run(
        &json!({"action":"inspect_cad","units":"meter","crs_code":3857,"curve_tolerance_m":null}),
        &bytes,
        b"unused",
    );
    assert_eq!(meta["ok"], true);
    let report = report.unwrap();
    assert_eq!(report["wkts"], json!(["POINT(1.0 2.0)", "POINT(4.0 2.0)"]));
    let rows = report["entity_summary"]["entity_mapping"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1]["feature_id"], "dxf_2");
}

fn placed_request() -> Value {
    json!({
        "action":"inspect_placed_cad","units":"meter","crs_code":3857,"curve_tolerance_m":null,
        "document_id":Uuid::from_u128(1),"version":1,
        "georef":{"crs_code":3857,"units":"meter",
            "controls":[[[0.,0.],[100.,200.]],[[10.,0.],[110.,200.]],[[0.,10.],[100.,210.]],[[10.,10.],[110.,210.]]],
            "web_controls":null,"tolerance_m":0.000001,"max_scale_deviation":0.01}
    })
}
fn draft_request(original: &[u8], summary: Value, features: Value, profile: &str) -> Value {
    json!({
        "action":"export_placed_cad","document_id":Uuid::from_u128(1),"version":1,
        "document_sha256":hex::encode(Sha256::digest(original)),
        "conversion_id":Uuid::from_u128(2),"source_id":Uuid::from_u128(3),"layer_id":Uuid::from_u128(4),
        "content_revision":"a".repeat(64),"schema_revision":"b".repeat(64),
        "layer_name":"Survey","entity_summary":summary,"features":features,"profile":profile
    })
}
fn projected(x: f64) -> Value {
    json!([
        {"feature_id":"dxf_1","geometry":{"type":"Point","coordinates":[100.+x,202.]}},
        {"feature_id":"dxf_2","geometry":{"type":"Point","coordinates":[104.,202.]}}
    ])
}
#[test]
fn placed_inspection_and_derived_export_use_native_child_with_stable_receipt() {
    let w = Work::new();
    let original = drawing(&[entity("A1", 1.), entity("B2", 4.)]);
    let req = placed_request();
    let (meta, report) = w.run(&req, &original, b"unused");
    assert_eq!(meta["ok"], true);
    let report = report.unwrap();
    assert_eq!(report["has_placement"], true);
    assert_eq!(
        report["entity_summary"]["placed_extent"],
        json!({"min_x":101.,"max_x":104.,"min_y":202.,"max_y":202.})
    );
    assert_eq!(
        report["wkts"],
        json!(["POINT(101.0 202.0)", "POINT(104.0 202.0)"])
    );
    assert_eq!(
        w.run(&req, &original, b"unused").1.unwrap()["inspection_fingerprint"],
        report["inspection_fingerprint"]
    );
    let draft = draft_request(
        &original,
        report["entity_summary"].clone(),
        projected(3.),
        "derived-local-dxf-v1",
    );
    let (_, data) = w.run(&draft, &original, b"unused");
    let data = data.unwrap();
    let payload = fs::read(w.0.join("draft.dxf")).unwrap();
    assert_eq!(
        data["payload_sha256"],
        hex::encode(Sha256::digest(&payload))
    );
    assert_eq!(
        data["preview"]["loss_report"]["native_handles_not_preserved"],
        true
    );
    assert_eq!(
        w.run(&draft, &original, b"unused").1.unwrap()["preview_fingerprint"],
        data["preview_fingerprint"]
    );
    let (_, decoded) = w.run(
        &json!({"action":"inspect_cad","units":"meter","crs_code":3857,"curve_tolerance_m":null}),
        &payload,
        b"unused",
    );
    assert_eq!(
        decoded.unwrap()["wkts"],
        json!(["POINT(3.0 2.0)", "POINT(4.0 2.0)"])
    );
    let mut bad = req.clone();
    bad["georef"]["controls"] = json!([
        [[0., 0.], [100., 200.]],
        [[1., 0.], [101., 200.]],
        [[2., 0.], [102., 200.]]
    ]);
    let (meta, _) = w.run(&bad, &original, b"unused");
    assert_eq!(meta["status"], 422);
    assert_eq!(meta["code"], "CAD_GEOREFERENCE_INVALID");
    let mut wrong = draft.clone();
    wrong["document_sha256"] = json!("0".repeat(64));
    let (meta, _) = w.run(&wrong, &original, b"unused");
    assert_eq!(meta["status"], 409);
    assert!(!w.0.join("draft.dxf").exists());
}

#[test]
fn native_draft_changes_only_coordinate_values_and_preserves_original_when_noop() {
    let w = Work::new();
    let first = entity("A1", 1.).replace("8\nSURVEY\n", "8\nSURVEY\n62\n3\n370\n25\n");
    let original = drawing(&[first, entity("B2", 4.)]);
    let (_, report) = w.run(&placed_request(), &original, b"unused");
    let summary = report.unwrap()["entity_summary"].clone();
    let draft = draft_request(
        &original,
        summary.clone(),
        projected(3.),
        "native-xy-dxf-v1",
    );
    let (_, data) = w.run(&draft, &original, b"unused");
    let data = data.unwrap();
    assert_eq!(data["preview"]["changed_handles"], json!(["A1"]));
    assert_eq!(
        data["preview"]["loss_report"]["qualified_entity_properties_preserved"],
        true
    );
    let payload = fs::read(w.0.join("draft.dxf")).unwrap();
    let expected = String::from_utf8(original.clone()).unwrap().replacen(
        "10\n1\n20\n2\n",
        "10\n3.0\n20\n2.0\n",
        1,
    );
    assert_eq!(payload, expected.as_bytes());
    assert_eq!(
        data["payload_sha256"],
        hex::encode(Sha256::digest(&payload))
    );
    let noop = draft_request(
        &original,
        summary.clone(),
        projected(1.),
        "native-xy-dxf-v1",
    );
    let (_, data) = w.run(&noop, &original, b"unused");
    assert_eq!(data.unwrap()["preview"]["changed_handles"], json!([]));
    assert_eq!(fs::read(w.0.join("draft.dxf")).unwrap(), original);
    let mut bad = draft;
    bad["features"][0]["geometry"] =
        json!({"type":"LineString","coordinates":[[101.,202.],[102.,203.]]});
    let (meta, _) = w.run(&bad, &original, b"unused");
    assert_eq!(meta["status"], 422);
    assert_eq!(meta["code"], "CAD_DELTA_UNSUPPORTED");
    assert!(!w.0.join("draft.dxf").exists());
}

#[test]
fn native_polyline_vertex_count_change_rewrites_only_the_vertex_block() {
    let w = Work::new();
    let polygon = "0\nLWPOLYLINE\n5\nA1\n100\nAcDbEntity\n8\nSURVEY\n100\nAcDbPolyline\n90\n3\n70\n1\n10\n0\n20\n0\n10\n10\n20\n0\n10\n10\n20\n10\n";
    let original = drawing(&[polygon.into()]);
    let (_, report) = w.run(&placed_request(), &original, b"unused");
    let summary = report.unwrap()["entity_summary"].clone();
    let features = json!([{"feature_id":"dxf_1","geometry":{"type":"Polygon","coordinates":[[[100.,200.],[110.,200.],[110.,210.],[100.,210.],[100.,200.]]]}}]);
    let draft = draft_request(&original, summary, features.clone(), "native-xy-dxf-v1");
    let (meta, data) = w.run(&draft, &original, b"unused");
    assert_eq!(meta["ok"], true);
    assert_eq!(data.unwrap()["preview"]["changed_handles"], json!(["A1"]));
    // Triangle -> square: new count and vertex block (closure flag kept, no
    // repeated vertex), every other byte unchanged.
    let expected = String::from_utf8(original.clone()).unwrap().replacen(
        "90\n3\n70\n1\n10\n0\n20\n0\n10\n10\n20\n0\n10\n10\n20\n10\n",
        "90\n4\n70\n1\n10\n0.0\n20\n0.0\n10\n10.0\n20\n0.0\n10\n10.0\n20\n10.0\n10\n0.0\n20\n10.0\n",
        1,
    );
    assert_eq!(
        String::from_utf8(fs::read(w.0.join("draft.dxf")).unwrap()).unwrap(),
        expected
    );
    // Per-vertex identifiers would be dropped by the reference: still deferred.
    let tagged = drawing(&[polygon.replace("10\n10\n20\n10\n", "10\n10\n20\n10\n91\n7\n")]);
    let (_, report) = w.run(&placed_request(), &tagged, b"unused");
    let summary = report.unwrap()["entity_summary"].clone();
    let draft = draft_request(&tagged, summary, features, "native-xy-dxf-v1");
    let (_, data) = w.run(&draft, &tagged, b"unused");
    assert_eq!(data.unwrap(), json!({"requires_format_adapter":true}));
    assert!(!w.0.join("draft.dxf").exists());
}

#[test]
fn arbitrary_rotation_reproduces_the_reference_receipt_natively() {
    let w = Work::new();
    let original = drawing(&[entity("A1", 1.), entity("B2", 4.)]);
    let mut req = placed_request();
    let angle = 23.7f64.to_radians();
    let (sin, cos) = angle.sin_cos();
    let controls: Vec<_> = [[0., 0.], [10., 0.], [0., 10.], [10., 10.]]
        .into_iter()
        .map(|[x, y]| [[x, y], [100. + cos * x - sin * y, 200. + sin * x + cos * y]])
        .collect();
    req["georef"]["controls"] = json!(controls);
    let (meta, report) = w.run(&req, &original, b"unused");
    assert_eq!(meta["ok"], true);
    let report = report.unwrap();
    // Computed by the unmodified Python reference driver (CPython 3.13) on
    // these exact request bytes; the kernel reproduces its sum()/hypot().
    assert_eq!(
        report["inspection_fingerprint"],
        "9de93b23da746a4840a4b29bb0636cc520a369431421e9cfffed7de17eb54f53"
    );
    assert_eq!(
        report["entity_summary"]["placement"]["scale"],
        json!(1.0000000000000004)
    );
    for profile in ["derived-local-dxf-v1", "native-xy-dxf-v1"] {
        let req = draft_request(
            &original,
            report["entity_summary"].clone(),
            projected(3.),
            profile,
        );
        let (meta, data) = w.run(&req, &original, b"unused");
        assert_eq!(meta["ok"], true, "{profile}");
        let data = data.unwrap();
        let payload = fs::read(w.0.join("draft.dxf")).unwrap();
        assert_eq!(
            data["payload_sha256"],
            hex::encode(Sha256::digest(&payload))
        );
    }
}
