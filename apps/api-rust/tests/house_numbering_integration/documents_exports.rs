//! Port of modules/house_numbering/tests/integration/test_house_numbering_us6_us7.py
//! (also hosts the `seed_world` helper that `_seed_world` provides to the address-lookup test).
use crate::support::{self, unique, Env, Who};
use http::StatusCode;
use serde_json::{json, Value};
use std::collections::HashSet;
use uuid::Uuid;

#[allow(dead_code)]
/// Rows created by `seed_world`;`buildings[0..6]` are the Python buildings `a..f`.
pub(crate) struct World {
    pub route_id: String,
    pub route_name: String,
    /// Unique token embedded in the route name (matches the route in text searches).
    pub token: String,
    /// X translation (EPSG:3857 metres) applied to the whole Python fixture so coordinate
    /// searches stay deterministic in the shared fixture project.
    pub dx: i64,
    pub buildings: Vec<String>,
}

/// Port of `_seed_world` (the Python geometry is translated by `dx` along X).
pub(crate) async fn seed_world(env: &Env) -> World {
    env.activate_house_numbering().await;
    let token = unique("hn6");
    let dx = (Uuid::new_v4().as_u128() % 4000) as i64 * 1000;
    let route_source = env
        .seed_source(
            "LineString",
            "route-main",
            &format!("LINESTRING({dx} 0,{} 0)", dx + 200),
            json!({"min_x": dx, "min_y": 0, "max_x": dx + 200, "max_y": 0, "crs_code": 3857}),
        )
        .await;
    let hn = env.hn();
    let (status, rule) = env
        .post(
            Who::Owner,
            &format!("{hn}/rules"),
            json!({
                "version": unique("us6-us7-rule"),
                "status": "authoritative",
                "authority_ref": "SYNTHETIC-AUTHORITY-US6",
                "left_odd": true,
                "suffix_style": "letters",
                "max_distance_m": 100,
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{rule}");
    let rule_id: Uuid = rule["id"].as_str().unwrap().parse().unwrap();
    let route_name = format!("Tuyến kiểm thử hồ sơ {token}");
    let (status, route) = env
        .post(
            Who::Owner,
            &format!("{hn}/routes"),
            json!({
                "name": route_name,
                "route_type": "street",
                "source_id": route_source.to_string(),
                "feature_id": "route-main",
                "direction_state": "forward",
                "source_label": "synthetic integration fixture",
                "status": "confirmed",
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{route}");
    let route_id = route["id"].as_str().unwrap().to_owned();
    let mut buildings = Vec::new();
    for (index, name) in "abcdef".chars().enumerate() {
        let x = dx + 10 + index as i64 * 20;
        let feature = format!("house-{name}");
        let source = env
            .seed_source(
                "Point",
                &feature,
                &format!("POINT({x} -5)"),
                json!({"min_x": x, "min_y": -5, "max_x": x, "max_y": -5, "crs_code": 3857}),
            )
            .await;
        let (status, building) = env
            .post(
                Who::Owner,
                &format!("{hn}/buildings"),
                json!({
                    "route_id": route_id,
                    "source_id": source.to_string(),
                    "feature_id": feature,
                    "eligibility": "eligible",
                    "parcel_ref": format!("PARCEL-{}-{}", name.to_ascii_uppercase(), &token[4..12]),
                }),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{building}");
        buildings.push(building["id"].as_str().unwrap().to_owned());
    }
    let actor: Uuid =
        sqlx::query_scalar("SELECT created_by_actor_id FROM house_numbering.rules WHERE id=$1")
            .bind(rule_id)
            .fetch_one(&env.admin)
            .await
            .unwrap();
    for (index, building) in buildings.iter().enumerate() {
        sqlx::query(
            "INSERT INTO house_numbering.address_numbers (
                id,organization_id,project_id,building_id,route_id,number_text,kind,
                side,measure_m,rule_id,revision,created_by_actor_id,updated_by_actor_id,
                created_at,updated_at
             ) VALUES ($1,$2,$3,$4,$5,$6,'approved','right',$7::float8,$8,1,$9,$9,now(),now())",
        )
        .bind(Uuid::new_v4())
        .bind(env.org)
        .bind(env.project)
        .bind(building.parse::<Uuid>().unwrap())
        .bind(route_id.parse::<Uuid>().unwrap())
        .bind((100 + index * 2).to_string())
        .bind((10 + index * 20) as f64)
        .bind(rule_id)
        .bind(actor)
        .execute(&env.admin)
        .await
        .unwrap();
    }
    World {
        route_id,
        route_name,
        token,
        dx,
        buildings,
    }
}

fn enc(value: &str) -> String {
    value.replace(' ', "%20")
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

/// Count `POINT` entities of an ASCII DXF (group code 0 / value POINT line pairs).
fn dxf_point_count(bytes: &[u8]) -> usize {
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    lines
        .chunks(2)
        .filter(|pair| pair.len() == 2 && pair[0] == "0" && pair[1] == "POINT")
        .count()
}

/// Multipart text fields of the Python `dxf_import_base` / `geo_import_base` (+ optional `source_crs`).
fn import_fields<'a>(
    format: &'a str,
    origin: &'a str,
    reference: &'a str,
    mapping: &'a str,
    crs: Option<&'a str>,
) -> Vec<(&'a str, &'a str)> {
    let mut fields = vec![
        ("source_format", format),
        ("origin", origin),
        ("mapping_json", mapping),
        ("default_source_reference", reference),
        ("default_confidence", "observed"),
    ];
    if let Some(crs) = crs {
        fields.push(("source_crs", crs));
    }
    fields
}

async fn access_log_count(env: &Env) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM house_numbering.access_log WHERE organization_id=$1 AND project_id=$2")
        .bind(env.org)
        .bind(env.project)
        .fetch_one(&env.admin)
        .await
        .unwrap()
}

/// Port of test_house_numbering_us6_us7.py::test_house_numbering_us6_documents_and_us7_search_exports_privacy
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn house_numbering_us6_documents_and_us7_search_exports_privacy() {
    let env = support::fixture().await;
    let world = seed_world(&env).await;
    let hn = env.hn();
    let b = &world.buildings;
    let logs_before = access_log_count(&env).await;

    // --- US6: documents -------------------------------------------------------------
    let (status, docx) = env
        .post(
            Who::Owner,
            &format!("{hn}/documents"),
            json!({
                "building_id": b[0],
                "doc_type": "certificate",
                "output_format": "docx",
                "template_revision": "tpl-2026.1",
                "template_verified": true,
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{docx}");
    assert_eq!(docx["status"], "official");
    let docx_id = docx["id"].as_str().unwrap().to_owned();
    let (status, _, bytes) = env
        .download(Who::Owner, &format!("{hn}/documents/{docx_id}/download"))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(&bytes[..2], b"PK");
    let archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let names: HashSet<_> = archive
        .file_names()
        .collect::<Result<_, _>>()
        .expect("valid DOCX archive entry names");
    assert!(names.contains("word/document.xml"), "{names:?}");
    for map in [
        "word/media/map1.png",
        "word/media/map2.png",
        "word/media/map3.png",
    ] {
        assert!(names.contains(map), "{map} missing in {names:?}");
    }

    let (status, pdf) = env
        .post(
            Who::Owner,
            &format!("{hn}/documents"),
            json!({
                "building_id": b[1],
                "doc_type": "certificate",
                "output_format": "pdf",
                "template_revision": "tpl-2026.1",
                "template_verified": true,
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{pdf}");
    let (status, _, bytes) = env
        .download(
            Who::Owner,
            &format!("{hn}/documents/{}/download", pdf["id"].as_str().unwrap()),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(bytes.starts_with(b"%PDF"));

    let (status, reissue) = env
        .post(
            Who::Owner,
            &format!("{hn}/documents"),
            json!({
                "building_id": b[0],
                "doc_type": "certificate",
                "output_format": "pdf",
                "template_revision": "tpl-2026.2",
                "template_verified": true,
                "replaces_document_id": docx_id,
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{reissue}");
    let (status, history) = env
        .get(Who::Owner, &format!("{hn}/buildings/{}/documents", b[0]))
        .await;
    assert_eq!(status, StatusCode::OK, "{history}");
    let statuses: HashSet<&str> = history["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["status"].as_str().unwrap())
        .collect();
    assert!(
        statuses.contains("official") && statuses.contains("reissue_required"),
        "{statuses:?}"
    );

    // --- US7: search ------------------------------------------------------------------
    // limit=500 (the maximum): the fixture project is shared, other rows may also match "100".
    let (status, search) = env
        .get(Who::Owner, &format!("{hn}/search?query=100&limit=500"))
        .await;
    assert_eq!(status, StatusCode::OK, "{search}");
    assert!(search["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["building_id"] == b[0].as_str()));
    let x = world.dx + 10;
    let (status, coordinate) = env
        .get(
            Who::Owner,
            &format!("{hn}/search?x={x}&y=-5&crs_code=3857&max_distance=20"),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{coordinate}");
    assert_eq!(coordinate["items"][0]["building_id"], b[0].as_str());

    // --- US7: protected household data ----------------------------------------------------
    let (status, private) = env
        .post(
            Who::Owner,
            &format!("{hn}/private-households"),
            json!({
                "building_id": b[0],
                "purpose": "Synthetic field verification",
                "consent": true,
                "lawful_basis_ref": "SYNTH-CONSENT-01",
                "protected_data": {"name": "demo_resident", "contact": "demo_contact", "record_ref": "SYNTH-001"},
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{private}");
    let (status, private_read) = env
        .get(
            Who::Owner,
            &format!(
                "{hn}/buildings/{}/private-households?purpose={}",
                b[0],
                enc("Synthetic authorized lookup")
            ),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{private_read}");
    assert_eq!(
        private_read["items"][0]["protected_data"]["record_ref"],
        "SYNTH-001"
    );

    // --- US7: exports ---------------------------------------------------------------------
    let (status, public_export) = env
        .post(
            Who::Owner,
            &format!("{hn}/exports"),
            json!({
                "fields": ["building_id", "house_number", "route_name", "parcel_number"],
                "output_format": "csv",
                "include_private": false,
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{public_export}");
    let (status, _, bytes) = env
        .download(
            Who::Owner,
            &format!(
                "{hn}/exports/{}/download",
                public_export["artifact_id"].as_str().unwrap()
            ),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    for private_value in ["demo_resident", "demo_contact", "SYNTH-001"] {
        assert!(
            !contains(&bytes, private_value.as_bytes()),
            "public export leaked {private_value}"
        );
    }

    let (status, denied_field) = env
        .post(
            Who::Owner,
            &format!("{hn}/exports"),
            json!({"fields": ["house_number", "name"], "output_format": "csv", "include_private": false}),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{denied_field}");

    let (status, private_export) = env
        .post(
            Who::Owner,
            &format!("{hn}/exports"),
            json!({
                "fields": ["building_id", "name", "contact", "record_ref"],
                "output_format": "csv",
                "include_private": true,
                "purpose": "Synthetic authorized handover",
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{private_export}");
    let private_artifact_id = private_export["artifact_id"].as_str().unwrap().to_owned();
    let (status, _, bytes) = env
        .download(
            Who::Owner,
            &format!("{hn}/exports/{private_artifact_id}/download"),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(contains(&bytes, b"SYNTH-001"));

    let (status, dxf) = env
        .post(
            Who::Owner,
            &format!("{hn}/exports"),
            json!({"fields": ["building_id", "house_number"], "output_format": "dxf", "include_private": false}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{dxf}");
    let (status, _, dxf_bytes) = env
        .download(
            Who::Owner,
            &format!(
                "{hn}/exports/{}/download",
                dxf["artifact_id"].as_str().unwrap()
            ),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        dxf_point_count(&dxf_bytes) >= 6,
        "DXF export has fewer than 6 POINT entities"
    );

    // --- DXF round trip -----------------------------------------------------------------
    let mapping = json!({"raw_number": "raw_number"}).to_string();
    let import_path = format!("{hn}/imports");
    let upload = (
        "roundtrip-export.dxf",
        "application/dxf",
        dxf_bytes.as_slice(),
    );
    let fields = import_fields("dxf", "cad", "roundtrip-export.dxf", &mapping, None);
    let (status, body) = env
        .multipart(Who::Owner, &import_path, &fields, upload)
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let fields = import_fields(
        "dxf",
        "cad",
        "roundtrip-export.dxf",
        &mapping,
        Some("999999"),
    );
    let (status, body) = env
        .multipart(Who::Owner, &import_path, &fields, upload)
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let fields = import_fields("dxf", "cad", "roundtrip-export.dxf", &mapping, Some("3857"));
    let (status, roundtrip) = env
        .multipart(Who::Owner, &import_path, &fields, upload)
        .await;
    assert_eq!(status, StatusCode::CREATED, "{roundtrip}");
    assert!(
        roundtrip["batch"]["accepted_count"].as_i64().unwrap() >= 6,
        "{roundtrip}"
    );
    // DIFF: Python asserts rejected_count == 0 on a fresh database; the shared fixture also
    // exports other tests' buildings (possibly without numbers), so only acceptance of ours is asserted.

    // --- GeoJSON export + round trip --------------------------------------------------------
    let (status, geojson) = env
        .post(
            Who::Owner,
            &format!("{hn}/exports"),
            json!({"fields": ["building_id", "house_number"], "output_format": "geojson", "include_private": false}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{geojson}");
    let (status, _, geo_bytes) = env
        .download(
            Who::Owner,
            &format!(
                "{hn}/exports/{}/download",
                geojson["artifact_id"].as_str().unwrap()
            ),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let payload: Value = serde_json::from_slice(&geo_bytes).unwrap();
    assert_eq!(payload["type"], "FeatureCollection");
    assert!(payload["features"].as_array().unwrap().len() >= 6);

    let mapping = json!({"raw_number": "house_number"}).to_string();
    let upload = (
        "roundtrip-export.geojson",
        "application/geo+json",
        geo_bytes.as_slice(),
    );
    let fields = import_fields(
        "geojson",
        "survey",
        "roundtrip-export.geojson",
        &mapping,
        None,
    );
    let (status, body) = env
        .multipart(Who::Owner, &import_path, &fields, upload)
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let fields = import_fields(
        "geojson",
        "survey",
        "roundtrip-export.geojson",
        &mapping,
        Some("4326"),
    );
    let (status, roundtrip) = env
        .multipart(Who::Owner, &import_path, &fields, upload)
        .await;
    assert_eq!(status, StatusCode::CREATED, "{roundtrip}");
    assert!(
        roundtrip["batch"]["accepted_count"].as_i64().unwrap() >= 6,
        "{roundtrip}"
    );

    // --- project viewer: public read allowed, private surfaces denied ----------------------------
    // DIFF: Python inserts a viewer resource grant for the member; here the fixture's lower-privileged
    // `Who::Member` is expected to already be a project viewer/editor without project.manage.
    let (status, public_read) = env
        .get(Who::Member, &format!("{hn}/search?query=100"))
        .await;
    assert_eq!(status, StatusCode::OK, "{public_read}");
    let (status, body) = env
        .get(
            Who::Member,
            &format!(
                "{hn}/buildings/{}/private-households?purpose={}",
                b[0],
                enc("Synthetic denied lookup")
            ),
        )
        .await;
    assert!(
        status == StatusCode::FORBIDDEN || status == StatusCode::NOT_FOUND,
        "{status} {body}"
    );
    let (status, body) = env
        .post(
            Who::Member,
            &format!("{hn}/exports"),
            json!({
                "fields": ["building_id", "name"],
                "output_format": "csv",
                "include_private": true,
                "purpose": "Synthetic denied export",
            }),
        )
        .await;
    assert!(
        status == StatusCode::FORBIDDEN || status == StatusCode::NOT_FOUND,
        "{status} {body}"
    );
    let (status, _, leaked) = env
        .download(
            Who::Member,
            &format!("{hn}/exports/{private_artifact_id}/download"),
        )
        .await;
    assert!(
        status == StatusCode::FORBIDDEN || status == StatusCode::NOT_FOUND,
        "{status}"
    );
    assert!(!contains(&leaked, b"SYNTH-001"));

    // The private read and private export above must each leave an access-log row.
    assert!(access_log_count(&env).await >= logs_before + 2);
}
