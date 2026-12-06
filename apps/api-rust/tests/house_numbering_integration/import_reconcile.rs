//! Ports of modules/house_numbering/tests/integration/test_house_numbering_us4_us5.py
//! (`test_house_numbering_us4_import_reconcile_and_us5_offline_progress`,
//! `test_house_numbering_import_format_matrix`), split into focused tests that each build
//! their own route and six buildings (the fixture is shared, never recreated).
//! Binary fixtures (xlsx, shapefile zip, png, cp1258 csv) are generated in code, as in Python.
//! UNVERIFIED: written without execution.

use std::io::{Cursor, Write};

use http::StatusCode;
use ovg_core::timestamp::{Duration, SecondsFormat, Timestamp};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::support::{self, unique, Env, Who};

fn expect((status, body): (StatusCode, Value), want: StatusCode) -> Value {
    assert_eq!(status, want, "{body}");
    body
}

fn items(body: &Value) -> &Vec<Value> {
    body["items"].as_array().expect("items array")
}

/// Port of `_activate_and_seed`: active module, rule, route and buildings a..f.
struct Scene {
    base: String,
    route: Uuid,
    /// Buildings `a`..`f` in order.
    buildings: Vec<Uuid>,
    /// The owner's actor id (Python `world.owner_user_id`): the rule creator.
    actor: String,
}

async fn scene(env: &Env) -> Scene {
    env.activate_house_numbering().await;
    let line_source = env
        .seed_source(
            "LineString",
            "route-1",
            "LINESTRING(0 0,200 0)",
            json!({"min_x": 0, "min_y": 0, "max_x": 200, "max_y": 0, "crs_code": 3857}),
        )
        .await;
    let base = env.hn();
    let rule = expect(
        env.post(
            Who::Owner,
            &format!("{base}/rules"),
            json!({
                "version": unique("us4-us5-rule"),
                "status": "authoritative",
                "authority_ref": "SYNTHETIC-AUTHORITY",
                "left_odd": true,
                "suffix_style": "letters",
                "max_distance_m": 80,
            }),
        )
        .await,
        StatusCode::CREATED,
    );
    let route = expect(
        env.post(
            Who::Owner,
            &format!("{base}/routes"),
            json!({
                "name": unique("Tuyến kiểm thử US4-US5"),
                "route_type": "street",
                "source_id": line_source.to_string(),
                "feature_id": "route-1",
                "direction_state": "forward",
                "source_label": "synthetic integration fixture",
                "status": "confirmed",
            }),
        )
        .await,
        StatusCode::CREATED,
    );
    let route: Uuid = route["id"].as_str().unwrap().parse().unwrap();
    let mut buildings = Vec::new();
    for (index, name) in "abcdef".chars().enumerate() {
        let x = 10 + index * 20;
        let source = env
            .seed_source(
                "Point",
                &format!("house-{name}"),
                &format!("POINT({x} -5)"),
                json!({"min_x": x, "min_y": -5, "max_x": x, "max_y": -5, "crs_code": 3857}),
            )
            .await;
        let building = expect(
            env.post(
                Who::Owner,
                &format!("{base}/buildings"),
                json!({
                    "route_id": route.to_string(),
                    "source_id": source.to_string(),
                    "feature_id": format!("house-{name}"),
                    "eligibility": "eligible",
                    "parcel_ref": format!("P-{}", name.to_ascii_uppercase()),
                }),
            )
            .await,
            StatusCode::CREATED,
        );
        buildings.push(building["id"].as_str().unwrap().parse().unwrap());
    }
    Scene {
        base,
        route,
        buildings,
        actor: rule["created_by_actor_id"].as_str().unwrap().to_owned(),
    }
}

fn mapping_json() -> String {
    json!({
        "building_id": "building_id",
        "route_id": "route_id",
        "raw_number": "raw_number",
        "source_reference": "source_reference",
    })
    .to_string()
}

fn zip_of(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in entries {
        zip.start_file(*name, options).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// Port of `_minimal_xlsx`: one sheet of inline strings.
fn minimal_xlsx(rows: &[Vec<String>]) -> Vec<u8> {
    let inline_cell = |reference: String, value: &str| {
        let escaped = value
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        format!(r#"<c r="{reference}" t="inlineStr"><is><t>{escaped}</t></is></c>"#)
    };
    let mut sheet_rows = String::new();
    for (row_index, values) in rows.iter().enumerate() {
        let row_number = row_index + 1;
        let cells: String = values
            .iter()
            .enumerate()
            .map(|(col, value)| {
                let column = (b'A' + col as u8) as char;
                inline_cell(format!("{column}{row_number}"), value)
            })
            .collect();
        sheet_rows.push_str(&format!(r#"<row r="{row_number}">{cells}</row>"#));
    }
    let sheet = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{sheet_rows}</sheetData></worksheet>"#
    );
    let part = |text: &str| text.as_bytes().to_vec();
    zip_of(&[
        (
            "[Content_Types].xml",
            part(concat!(
                r#"<?xml version="1.0" encoding="UTF-8"?>"#,
                r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
                r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
                r#"<Default Extension="xml" ContentType="application/xml"/>"#,
                r#"<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>"#,
                r#"<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#,
                "</Types>"
            )),
        ),
        (
            "_rels/.rels",
            part(concat!(
                r#"<?xml version="1.0" encoding="UTF-8"?>"#,
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
                r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>"#,
                "</Relationships>"
            )),
        ),
        (
            "xl/workbook.xml",
            part(concat!(
                r#"<?xml version="1.0" encoding="UTF-8"?>"#,
                r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" "#,
                r#"xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">"#,
                r#"<sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>"#
            )),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            part(concat!(
                r#"<?xml version="1.0" encoding="UTF-8"?>"#,
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
                r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>"#,
                "</Relationships>"
            )),
        ),
        ("xl/worksheets/sheet1.xml", sheet.into_bytes()),
    ])
}

/// Port of `_point_shapefile_zip`: one POINT(10 -5) with a 64-char `RAW_NUM` field.
fn point_shapefile_zip(raw_number: &str) -> Vec<u8> {
    let header = |shape_words: u32| {
        let mut out = Vec::new();
        out.extend(9994u32.to_be_bytes());
        out.extend([0u8; 20]);
        out.extend(shape_words.to_be_bytes());
        out.extend(1000u32.to_le_bytes());
        out.extend(1u32.to_le_bytes()); // POINT
        for value in [10.0f64, -5.0, 10.0, -5.0, 0.0, 0.0, 0.0, 0.0] {
            out.extend(value.to_le_bytes());
        }
        out
    };
    let mut shp = header(64); // 128 bytes
    shp.extend(1u32.to_be_bytes()); // record number
    shp.extend(10u32.to_be_bytes()); // content length in words
    shp.extend(1u32.to_le_bytes());
    shp.extend(10.0f64.to_le_bytes());
    shp.extend((-5.0f64).to_le_bytes());
    let mut shx = header(54); // 108 bytes
    shx.extend(50u32.to_be_bytes()); // record offset in words
    shx.extend(10u32.to_be_bytes());
    let mut dbf = vec![0x03, 26, 12, 2];
    dbf.extend(1u32.to_le_bytes()); // records
    dbf.extend(65u16.to_le_bytes()); // header length
    dbf.extend(65u16.to_le_bytes()); // record length (deleted flag + 64)
    dbf.extend([0u8; 20]);
    let mut name = b"RAW_NUM".to_vec();
    name.resize(11, 0);
    dbf.extend(name);
    dbf.push(b'C');
    dbf.extend([0u8; 4]);
    dbf.push(64);
    dbf.push(0);
    dbf.extend([0u8; 14]);
    dbf.push(0x0D);
    dbf.push(b' ');
    let mut value = raw_number.as_bytes().to_vec();
    value.resize(64, b' ');
    dbf.extend(value);
    dbf.push(0x1A);
    zip_of(&[
        ("evidence.shp", shp),
        ("evidence.shx", shx),
        ("evidence.dbf", dbf),
    ])
}

/// Uncompressed 16x16 white RGB PNG (Python used `PIL.Image.new("RGB", (16, 16), "white")`).
fn white_png() -> Vec<u8> {
    fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = (data.len() as u32).to_be_bytes().to_vec();
        out.extend(kind);
        out.extend(data);
        let mut crc_input = kind.to_vec();
        crc_input.extend(data);
        out.extend(crc32fast::hash(&crc_input).to_be_bytes());
        out
    }
    let mut ihdr = Vec::new();
    ihdr.extend(16u32.to_be_bytes());
    ihdr.extend(16u32.to_be_bytes());
    ihdr.extend([8, 2, 0, 0, 0]);
    let mut raw = Vec::new();
    for _ in 0..16 {
        raw.push(0);
        raw.extend([0xFFu8; 16 * 3]);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for byte in &raw {
        a = (a + u32::from(*byte)) % 65521;
        b = (b + a) % 65521;
    }
    let mut zlib = vec![0x78, 0x01, 0x01];
    zlib.extend((raw.len() as u16).to_le_bytes());
    zlib.extend((!(raw.len() as u16)).to_le_bytes());
    zlib.extend(&raw);
    zlib.extend(((b << 16) | a).to_be_bytes());
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend(chunk(b"IHDR", &ihdr));
    png.extend(chunk(b"IDAT", &zlib));
    png.extend(chunk(b"IEND", &[]));
    png
}

/// Windows-1258 for the characters this test needs (`Đ` is 0xD0).
fn cp1258(text: &str) -> Vec<u8> {
    text.chars()
        .map(|c| match c {
            'Đ' => 0xD0,
            c if c.is_ascii() => c as u8,
            other => panic!("unsupported cp1258 char {other}"),
        })
        .collect()
}

/// Port of `_post_csv_import`; `rows` are `(building_id, raw_number, source_reference)`.
async fn post_csv_import(
    env: &Env,
    scene: &Scene,
    origin: &str,
    rows: &[(Option<Uuid>, &str, &str)],
    filename: &str,
) -> (Value, String) {
    let mapping = mapping_json();
    let mut text = String::from("building_id,route_id,raw_number,source_reference\n");
    let lines: Vec<String> = rows
        .iter()
        .map(|(building, raw, reference)| {
            let building = building.map(|id| id.to_string()).unwrap_or_default();
            format!("{building},{},{raw},{reference}", scene.route)
        })
        .collect();
    text.push_str(&lines.join("\n"));
    text.push('\n');
    let body = expect(
        env.multipart(
            Who::Owner,
            &format!("{}/imports", scene.base),
            &[
                ("source_format", "csv"),
                ("origin", origin),
                ("mapping_json", mapping.as_str()),
                ("default_source_reference", filename),
                ("default_confidence", "observed"),
            ],
            (filename, "text/csv", text.as_bytes()),
        )
        .await,
        StatusCode::CREATED,
    );
    (body, text)
}

async fn evidence_count(env: &Env, sql: &str, bind: Uuid, raw: &str) -> i64 {
    sqlx::query_scalar(sql)
        .bind(env.org)
        .bind(env.project)
        .bind(bind)
        .bind(raw)
        .fetch_one(&env.admin)
        .await
        .unwrap()
}

/// Port of test_house_numbering_us4_us5.py::test_house_numbering_us4_import_reconcile_and_us5_offline_progress
/// (US4: certificate/cad/survey CSV imports, replay, reconciliation classes, batch count).
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn us4_csv_imports_replay_and_reconciliation_classes() {
    let env = support::fixture().await;
    let s = scene(&env).await;
    let b = &s.buildings;

    let cert_rows = [
        (Some(b[0]), "100", "cert-A"),
        (Some(b[1]), "102", "cert-B"),
        (Some(b[3]), "106", "cert-D"),
        (Some(b[4]), "108", "cert-E"),
        (Some(b[5]), "110", "cert-F"),
        (None, "999", "cert-unmatched"),
    ];
    let (cert, original_text) =
        post_csv_import(&env, &s, "certificate", &cert_rows, "certificate.csv").await;
    assert_eq!(cert["batch"]["read_count"], 6);
    assert_eq!(cert["batch"]["accepted_count"], 6);
    assert_eq!(cert["batch"]["rejected_count"], 0);
    assert_eq!(cert["replayed"], false);

    let mapping = mapping_json();
    let replay = expect(
        env.multipart(
            Who::Owner,
            &format!("{}/imports", s.base),
            &[
                ("source_format", "csv"),
                ("origin", "certificate"),
                ("mapping_json", mapping.as_str()),
                ("default_source_reference", "certificate.csv"),
                ("default_confidence", "observed"),
            ],
            ("certificate.csv", "text/csv", original_text.as_bytes()),
        )
        .await,
        StatusCode::CREATED,
    );
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["batch"]["id"], cert["batch"]["id"]);

    let (cad, _) = post_csv_import(
        &env,
        &s,
        "cad",
        &[
            (Some(b[0]), "100", "cad-A"),
            (Some(b[1]), "104", "cad-B"),
            (Some(b[3]), "106", "cad-D"),
            (Some(b[4]), "108", "cad-E"),
            (Some(b[5]), "110", "cad-F"),
        ],
        "cad.csv",
    )
    .await;
    let (survey, _) = post_csv_import(
        &env,
        &s,
        "survey",
        &[
            (Some(b[0]), "100", "survey-A"),
            (Some(b[1]), "102", "survey-B"),
            (Some(b[2]), "200", "survey-C"),
            (Some(b[3]), "106", "survey-D"),
            (Some(b[5]), "112", "survey-F"),
        ],
        "survey.csv",
    )
    .await;

    let rebuilt = expect(
        env.post(
            Who::Owner,
            &format!("{}/reconciliation/rebuild", s.base),
            json!({
                "removed_building_ids": [b[3].to_string()],
                "estimated_building_ids": [b[2].to_string()],
            }),
        )
        .await,
        StatusCode::OK,
    );
    // The shared project also holds other tests' cases: assert this scene's own cases.
    let case_of = |building: Uuid| {
        items(&rebuilt)
            .iter()
            .find(|item| item["building_id"] == building.to_string())
            .unwrap_or_else(|| panic!("no case for building {building}"))
    };
    assert_eq!(case_of(b[0])["case_class"], "matched");
    assert_eq!(case_of(b[1])["case_class"], "cad_certificate_mismatch");
    assert_eq!(case_of(b[2])["case_class"], "new_building");
    assert_eq!(case_of(b[2])["estimated"], true);
    assert_eq!(case_of(b[3])["case_class"], "no_longer_exists");
    assert_eq!(case_of(b[4])["case_class"], "not_surveyed");
    assert_eq!(case_of(b[5])["case_class"], "number_mismatch");
    let unmatched: Uuid = sqlx::query_scalar(
        "SELECT id FROM house_numbering.evidence WHERE organization_id=$1 AND project_id=$2 \
         AND route_id=$3 AND building_id IS NULL AND origin='certificate'",
    )
    .bind(env.org)
    .bind(env.project)
    .bind(s.route)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert!(items(&rebuilt).iter().any(|item| {
        item["building_id"].is_null()
            && item["case_class"] == "certificate_unmatched"
            && item["evidence_ids"]
                .as_array()
                .is_some_and(|ids| ids.iter().any(|id| *id == unmatched.to_string()))
    }));

    // Python: exactly 3 import batches (the replay created none). The fixture is shared, so
    // check this scene's three batches and that the replayed fingerprint has exactly one.
    let ids: Vec<Uuid> = [&cert, &cad, &survey]
        .iter()
        .map(|body| body["batch"]["id"].as_str().unwrap().parse().unwrap())
        .collect();
    let batches: i64 = sqlx::query_scalar(
        "SELECT count(DISTINCT id) FROM house_numbering.import_batches \
         WHERE organization_id=$1 AND project_id=$2 AND id = ANY($3)",
    )
    .bind(env.org)
    .bind(env.project)
    .bind(&ids)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert_eq!(batches, 3);
    let same_fingerprint: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM house_numbering.import_batches \
         WHERE organization_id=$1 AND project_id=$2 AND source_fingerprint = \
           (SELECT source_fingerprint FROM house_numbering.import_batches WHERE id=$3)",
    )
    .bind(env.org)
    .bind(env.project)
    .bind(ids[0])
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert_eq!(same_fingerprint, 1);
}

/// Port of test_house_numbering_us4_us5.py::test_house_numbering_us4_import_reconcile_and_us5_offline_progress
/// (US5: photo upload, assignment, offline sync + replay, review, payload conflict, progress, report).
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn us5_offline_survey_sync_review_conflict_and_progress() {
    let env = support::fixture().await;
    let s = scene(&env).await;
    let b = &s.buildings;
    let base = &s.base;

    let photo = expect(
        env.multipart(
            Who::Owner,
            &format!("{base}/survey/photos"),
            &[],
            ("field.png", "image/png", white_png().as_slice()),
        )
        .await,
        StatusCode::CREATED,
    );
    let photo_id = photo["id"].as_str().unwrap().to_owned();

    let actor = s.actor.clone();
    // Python used fixed Nov-Dec 2026 dates; keep the window around today so the target counts.
    let now = Timestamp::now();
    let day = |offset| {
        (now + Duration::days(offset)).to_rfc3339_opts(SecondsFormat::Secs, true)[..10].to_owned()
    };
    expect(
        env.post(
            Who::Owner,
            &format!("{base}/assignments"),
            json!({
                "scope_kind": "route",
                "scope_id": s.route.to_string(),
                "assignee_actor_id": actor,
                "starts_on": day(-30),
                "ends_on": day(60),
                "target_count": 2,
            }),
        )
        .await,
        StatusCode::CREATED,
    );

    let client_a = Uuid::new_v4().to_string();
    let client_b = Uuid::new_v4().to_string();
    let operations = vec![
        json!({
            "client_uuid": client_a,
            "building_id": b[0].to_string(),
            "x": 10, "y": -5, "crs_code": 3857,
            "photo_artifact_ids": [photo_id],
            "condition": "house",
        }),
        json!({
            "client_uuid": client_b,
            "building_id": b[1].to_string(),
            "x": 30, "y": -5, "crs_code": 3857,
            "photo_artifact_ids": [],
            "condition": "vacant",
        }),
    ];
    let sync_path = format!("{base}/survey/sync");
    let synced = expect(
        env.post(Who::Owner, &sync_path, json!({"operations": operations}))
            .await,
        StatusCode::OK,
    );
    assert_eq!(synced["applied"].as_array().unwrap().len(), 2);
    assert_eq!(synced["conflicts"], json!([]));
    let replayed = expect(
        env.post(Who::Owner, &sync_path, json!({"operations": operations}))
            .await,
        StatusCode::OK,
    );
    assert_eq!(replayed["replayed"].as_array().unwrap().len(), 2);

    let pending = expect(
        env.get(Who::Owner, &format!("{base}/surveys?state=submitted"))
            .await,
        StatusCode::OK,
    );
    for client_uuid in [&client_a, &client_b] {
        let item = items(&pending)
            .iter()
            .find(|item| item["client_uuid"] == *client_uuid)
            .expect("submitted survey");
        expect(
            env.post(
                Who::Owner,
                &format!("{base}/surveys/{}/review", item["id"].as_str().unwrap()),
                json!({"expected_revision": item["revision"], "decision": "accepted"}),
            )
            .await,
            StatusCode::OK,
        );
    }

    let mut changed = operations[0].clone();
    changed["condition"] = json!("vacant");
    let conflict = expect(
        env.post(Who::Owner, &sync_path, json!({"operations": [changed]}))
            .await,
        StatusCode::OK,
    );
    assert_eq!(
        conflict["conflicts"][0]["code"],
        "CLIENT_UUID_PAYLOAD_CONFLICT"
    );

    // DIFF: progress is project-wide and the fixture is shared, so exact `positions == 2` and
    // `completion == 100.0` become lower bounds plus a persisted-state check.
    let progress = expect(
        env.get(Who::Owner, &format!("{base}/progress")).await,
        StatusCode::OK,
    );
    assert!(progress["positions"].as_i64().unwrap() >= 2, "{progress}");
    assert!(progress["houses"].as_i64().unwrap() >= 1, "{progress}");
    assert!(progress["vacant"].as_i64().unwrap() >= 1, "{progress}");
    assert!(progress["completion"].is_number(), "{progress}");
    let uuids: Vec<Uuid> = [&client_a, &client_b]
        .iter()
        .map(|id| id.parse().unwrap())
        .collect();
    let accepted: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM house_numbering.surveys WHERE organization_id=$1 AND project_id=$2 \
         AND client_uuid = ANY($3) AND state='accepted'",
    )
    .bind(env.org)
    .bind(env.project)
    .bind(&uuids)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert_eq!(accepted, 2);

    let (status, _, report) = env
        .download(Who::Owner, &format!("{base}/progress/report.xlsx"))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(&report[..2], b"PK");
    let archive = zip::ZipArchive::new(Cursor::new(report)).expect("xlsx is a zip");
    let names: Vec<_> = archive
        .file_names()
        .collect::<Result<_, _>>()
        .expect("valid XLSX archive entry names");
    assert!(
        names.iter().any(|name| name == "xl/workbook.xml"),
        "{names:?}"
    );
    assert!(
        names.iter().any(|name| name == "xl/worksheets/sheet1.xml"),
        "{names:?}"
    );
}

/// Port of test_house_numbering_us4_us5.py::test_house_numbering_import_format_matrix
/// (windows-1258 CSV with a mapped `Đ12` number).
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn import_matrix_cp1258_csv() {
    let env = support::fixture().await;
    let s = scene(&env).await;
    let text = format!(
        "building_id,route_id,raw_number,source_reference\n{},{},Đ12,CP1258-SRC\n",
        s.buildings[0], s.route
    );
    let mapping = mapping_json();
    let imported = expect(
        env.multipart(
            Who::Owner,
            &format!("{}/imports", s.base),
            &[
                ("source_format", "csv"),
                ("origin", "legacy"),
                ("mapping_json", mapping.as_str()),
                ("default_source_reference", "cp1258.csv"),
                ("default_confidence", "observed"),
            ],
            ("cp1258.csv", "text/csv", cp1258(&text).as_slice()),
        )
        .await,
        StatusCode::CREATED,
    );
    assert_eq!(imported["batch"]["accepted_count"], 1);
    assert_eq!(imported["batch"]["mapping"]["encoding"], "cp1258");
    let stored = evidence_count(
        &env,
        "SELECT count(*) FROM house_numbering.evidence WHERE organization_id=$1 AND project_id=$2 \
         AND building_id=$3 AND raw_number=$4 AND source_reference='CP1258-SRC' AND origin='legacy'",
        s.buildings[0],
        "Đ12",
    )
    .await;
    assert_eq!(stored, 1);
}

/// Port of test_house_numbering_us4_us5.py::test_house_numbering_import_format_matrix
/// (minimal inline-string XLSX).
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn import_matrix_xlsx() {
    let env = support::fixture().await;
    let s = scene(&env).await;
    let xlsx_data = minimal_xlsx(&[
        ["building_id", "route_id", "raw_number", "source_reference"]
            .map(String::from)
            .to_vec(),
        vec![
            s.buildings[1].to_string(),
            s.route.to_string(),
            "XLSX-14".to_owned(),
            "XLSX-SRC".to_owned(),
        ],
    ]);
    let mapping = mapping_json();
    let xlsx = expect(
        env.multipart(
            Who::Owner,
            &format!("{}/imports", s.base),
            &[
                ("source_format", "xlsx"),
                ("origin", "certificate"),
                ("mapping_json", mapping.as_str()),
                ("default_source_reference", "evidence.xlsx"),
                ("default_confidence", "authoritative"),
            ],
            (
                "evidence.xlsx",
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                xlsx_data.as_slice(),
            ),
        )
        .await,
        StatusCode::CREATED,
    );
    assert_eq!(xlsx["batch"]["accepted_count"], 1);
    assert_eq!(xlsx["batch"]["rejected_count"], 0);
    let stored = evidence_count(
        &env,
        "SELECT count(*) FROM house_numbering.evidence WHERE organization_id=$1 AND project_id=$2 \
         AND building_id=$3 AND raw_number=$4 AND source_reference='XLSX-SRC' AND origin='certificate'",
        s.buildings[1],
        "XLSX-14",
    )
    .await;
    assert_eq!(stored, 1);
}

/// Port of test_house_numbering_us4_us5.py::test_house_numbering_import_format_matrix
/// (shapefile zip needs an explicit source CRS, then imports one point row).
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn import_matrix_shapefile_zip_requires_crs() {
    let env = support::fixture().await;
    let s = scene(&env).await;
    // DIFF: Python used the literal "SHP-16"; the import fingerprint is unique per project, so a
    // per-run suffix keeps the test repeatable against a reused fixture.
    let raw_number = format!("SHP-16-{}", Uuid::new_v4().simple());
    let shp_data = point_shapefile_zip(&raw_number);
    let mapping = json!({"raw_number": "RAW_NUM"}).to_string();
    let imports = format!("{}/imports", s.base);
    let base_fields = [
        ("source_format", "shapefile_zip"),
        ("origin", "cad"),
        ("mapping_json", mapping.as_str()),
        ("default_source_reference", "evidence.zip"),
        ("default_confidence", "observed"),
    ];

    let (status, body) = env
        .multipart(
            Who::Owner,
            &imports,
            &base_fields,
            ("evidence.zip", "application/zip", shp_data.as_slice()),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");

    let mut with_crs = base_fields.to_vec();
    with_crs.push(("source_crs", "3857"));
    let shp = expect(
        env.multipart(
            Who::Owner,
            &imports,
            &with_crs,
            ("evidence.zip", "application/zip", shp_data.as_slice()),
        )
        .await,
        StatusCode::CREATED,
    );
    assert_eq!(shp["batch"]["accepted_count"], 1);
    assert_eq!(shp["batch"]["source_crs"], 3857);
    let stored: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM house_numbering.evidence WHERE organization_id=$1 AND project_id=$2 \
         AND raw_number=$3 AND source_reference='evidence.zip' AND origin='cad'",
    )
    .bind(env.org)
    .bind(env.project)
    .bind(&raw_number)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert_eq!(stored, 1);
}
