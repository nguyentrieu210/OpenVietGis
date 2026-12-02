//! Ports of modules/house_numbering/tests/integration/test_house_numbering_runtime.py
//! (`test_house_numbering_us1_us3_real_postgis`), split into focused tests that each
//! build their own route/building world (the fixture is shared, never recreated).
//! UNVERIFIED: written without execution.

use std::io::Cursor;

use http::StatusCode;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::support::{self, unique, Env, Who};

fn expect((status, body): (StatusCode, Value), want: StatusCode) -> Value {
    assert_eq!(status, want, "{body}");
    body
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

fn items(body: &Value) -> &Vec<Value> {
    body["items"].as_array().expect("items array")
}

/// Port of the first half of the Python test: rule, route and building over two
/// synthetic reference sources (`_seed_source`).
struct World {
    base: String,
    manifest: String,
    rule: Uuid,
    route: Uuid,
    building: Uuid,
    /// The owner's actor id (Python `world.owner_user_id`), read back from the rule audit field.
    actor: String,
}

async fn setup(env: &Env) -> World {
    let manifest = env.activate_house_numbering().await;
    let line_source = env
        .seed_source(
            "LineString",
            "route-1",
            "LINESTRING(0 0,100 0)",
            json!({"min_x": 0, "min_y": 0, "max_x": 100, "max_y": 0, "crs_code": 3857}),
        )
        .await;
    let point_source = env
        .seed_source(
            "Point",
            "house-1",
            "POINT(20 -10)",
            json!({"min_x": 20, "min_y": -10, "max_x": 20, "max_y": -10, "crs_code": 3857}),
        )
        .await;
    let base = env.hn();
    let rule = expect(
        env.post(
            Who::Owner,
            &format!("{base}/rules"),
            json!({
                "version": unique("test-v1"),
                "status": "authoritative",
                "authority_ref": "TEST-ONLY-AUTHORITY",
                "left_odd": true,
                "suffix_style": "letters",
                "max_distance_m": 50,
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
                "name": unique("Tuyến thử"),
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
    let route_id: Uuid = route["id"].as_str().unwrap().parse().unwrap();
    let building = expect(
        env.post(
            Who::Owner,
            &format!("{base}/buildings"),
            json!({
                "route_id": route_id.to_string(),
                "source_id": point_source.to_string(),
                "feature_id": "house-1",
                "eligibility": "eligible",
            }),
        )
        .await,
        StatusCode::CREATED,
    );
    World {
        manifest,
        rule: rule["id"].as_str().unwrap().parse().unwrap(),
        route: route_id,
        building: building["id"].as_str().unwrap().parse().unwrap(),
        actor: rule["created_by_actor_id"].as_str().unwrap().to_owned(),
        base,
    }
}

fn inspect_body(w: &World) -> Value {
    json!({
        "x": 20, "y": -10, "crs_code": 3857,
        "route_id": w.route.to_string(),
        "rule_id": w.rule.to_string(),
        "existing_building_id": w.building.to_string(),
    })
}

/// Preview + apply the proposed number for the world's building.
async fn apply_number(env: &Env, w: &World) {
    let preview = expect(
        env.post(
            Who::Owner,
            &format!("{}/previews", w.base),
            json!({
                "building_ids": [w.building.to_string()],
                "rule_id": w.rule.to_string(),
                "operation_id": Uuid::new_v4().to_string(),
            }),
        )
        .await,
        StatusCode::CREATED,
    );
    expect(
        env.post(
            Who::Owner,
            &format!(
                "{}/previews/{}/apply",
                w.base,
                preview["id"].as_str().unwrap()
            ),
            json!({}),
        )
        .await,
        StatusCode::OK,
    );
}

async fn create_proposal(env: &Env, w: &World) -> String {
    let proposal = expect(
        env.post(
            Who::Owner,
            &format!("{}/proposals", w.base),
            json!({
                "scope_kind": "route",
                "scope_id": w.route.to_string(),
                "rule_id": w.rule.to_string(),
                "building_ids": [w.building.to_string()],
            }),
        )
        .await,
        StatusCode::CREATED,
    );
    proposal["proposal"]["id"].as_str().unwrap().to_owned()
}

async fn transition(env: &Env, w: &World, proposal: &str, revision: i64, action: &str) -> Value {
    let mut body = json!({"expected_revision": revision, "action": action});
    if action == "approve" {
        body["comment"] = json!("test approval");
    }
    expect(
        env.post(
            Who::Owner,
            &format!("{}/proposals/{proposal}/transition", w.base),
            body,
        )
        .await,
        StatusCode::OK,
    )
}

/// Apply the number, then submit and approve a proposal for it.
async fn approve(env: &Env, w: &World) -> String {
    apply_number(env, w).await;
    let proposal = create_proposal(env, w).await;
    transition(env, w, &proposal, 1, "submit").await;
    transition(env, w, &proposal, 2, "approve").await;
    proposal
}

async fn count(env: &Env, sql: &str, building: Uuid) -> i64 {
    sqlx::query_scalar(sql)
        .bind(env.org)
        .bind(env.project)
        .bind(building)
        .fetch_one(&env.admin)
        .await
        .unwrap()
}

/// Port of test_house_numbering_runtime.py::test_house_numbering_us1_us3_real_postgis
/// (registration + activation section).
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn us1_register_and_activate_official_module() {
    let env = support::fixture().await;
    let registered = expect(
        env.post(
            Who::Owner,
            &format!(
                "{}/extensions/official/house_numbering/register",
                env.org_path()
            ),
            json!({}),
        )
        .await,
        StatusCode::CREATED,
    );
    assert_eq!(registered["version"], "2.0.0");
    assert_eq!(
        registered["ui_contributions"][0]["route_suffix"],
        "/extensions/house_numbering"
    );
    // The fixture is shared: start from a known-inactive module so activation is a fresh 201.
    let _ = env
        .post(
            Who::Owner,
            &format!("{}/extensions/house_numbering/disable", env.project_path()),
            json!({}),
        )
        .await;
    let activated = expect(
        env.post(
            Who::Owner,
            &format!("{}/extensions/activations", env.project_path()),
            json!({"manifest_id": registered["id"]}),
        )
        .await,
        StatusCode::CREATED,
    );
    assert_eq!(activated["status"], "active");
}

/// Port of test_house_numbering_runtime.py::test_house_numbering_us1_us3_real_postgis
/// (inspect, preview, read-only preview, apply).
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn us1_inspect_preview_is_read_only_then_apply() {
    let env = support::fixture().await;
    let w = setup(&env).await;
    let base = &w.base;

    let inspected = expect(
        env.post(Who::Owner, &format!("{base}/inspect"), inspect_body(&w))
            .await,
        StatusCode::OK,
    );
    assert_eq!(inspected["location"]["side"], "right");
    assert_eq!(inspected["suggestion"]["number"], "2");
    assert_eq!(inspected["suggestion"]["reason"], "empty_route_side");

    let preview = expect(
        env.post(
            Who::Owner,
            &format!("{base}/previews"),
            json!({
                "building_ids": [w.building.to_string()],
                "rule_id": w.rule.to_string(),
                "operation_id": Uuid::new_v4().to_string(),
            }),
        )
        .await,
        StatusCode::CREATED,
    );
    assert_eq!(preview["candidate_changes"][0]["number"], "2");

    // Preview is read-only.
    let before = count(
        &env,
        "SELECT count(*) FROM house_numbering.address_numbers \
         WHERE organization_id=$1 AND project_id=$2 AND building_id=$3",
        w.building,
    )
    .await;
    assert_eq!(before, 0);

    let applied = expect(
        env.post(
            Who::Owner,
            &format!("{base}/previews/{}/apply", preview["id"].as_str().unwrap()),
            json!({}),
        )
        .await,
        StatusCode::OK,
    );
    assert_eq!(applied["items"][0]["number_text"], "2");
    assert_eq!(applied["items"][0]["kind"], "proposed");
}

/// Port of test_house_numbering_runtime.py::test_house_numbering_us1_us3_real_postgis
/// (proposal queue, packets, submit/approve, plates, recheck).
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn us2_proposal_queue_packets_approval_and_recheck() {
    let env = support::fixture().await;
    let w = setup(&env).await;
    let base = &w.base;
    apply_number(&env, &w).await;

    let proposal = expect(
        env.post(
            Who::Owner,
            &format!("{base}/proposals"),
            json!({
                "scope_kind": "route",
                "scope_id": w.route.to_string(),
                "rule_id": w.rule.to_string(),
                "building_ids": [w.building.to_string()],
            }),
        )
        .await,
        StatusCode::CREATED,
    );
    let proposal_id = proposal["proposal"]["id"].as_str().unwrap().to_owned();
    assert_eq!(proposal["proposal"]["status"], "draft");
    let queue = expect(
        env.get(Who::Owner, &format!("{base}/proposals?status=draft"))
            .await,
        StatusCode::OK,
    );
    assert!(items(&queue)
        .iter()
        .any(|row| row["id"] == proposal_id && row["item_count"] == 1));
    let (status, _) = env
        .get(Who::Owner, &format!("{base}/proposals?status=unknown"))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let packet = |kind: String| {
        let env = &env;
        let path = format!("{base}/proposals/{proposal_id}/packets/{kind}");
        async move { env.download(Who::Owner, &path).await }
    };
    let (status, _, bytes) = packet("decision".into()).await;
    assert!(status == StatusCode::OK && bytes.starts_with(b"%PDF"));
    let (status, _, bytes) = packet("register".into()).await;
    assert!(status == StatusCode::OK && zip::ZipArchive::new(Cursor::new(bytes)).is_ok());
    let (status, _, bytes) = packet("appendix".into()).await;
    assert!(status == StatusCode::OK && bytes.starts_with(b"%PDF"));
    // Plates need an approved proposal.
    let (status, _, _) = packet("plates".into()).await;
    assert_eq!(status, StatusCode::CONFLICT);

    let submitted = transition(&env, &w, &proposal_id, 1, "submit").await;
    assert_eq!(submitted["status"], "submitted");
    let approved = transition(&env, &w, &proposal_id, 2, "approve").await;
    assert_eq!(approved["status"], "approved");
    let approved_queue = expect(
        env.get(Who::Owner, &format!("{base}/proposals?status=approved"))
            .await,
        StatusCode::OK,
    );
    assert!(items(&approved_queue)
        .iter()
        .any(|row| row["id"] == proposal_id));
    let (status, _, bytes) = packet("plates".into()).await;
    assert!(
        status == StatusCode::OK && bytes.starts_with(b"%PDF"),
        "plates after approval: {status}"
    );
    let (status, _, _) = env
        .download(
            Who::Owner,
            &format!("{base}/proposals/{proposal_id}/packets/plates?offset=50"),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let recheck = expect(
        env.post(Who::Owner, &format!("{base}/inspect"), inspect_body(&w))
            .await,
        StatusCode::OK,
    );
    assert_eq!(recheck["suggestion"]["number"], "2");
    assert_eq!(recheck["suggestion"]["reason"], "existing_number");
}

/// Port of test_house_numbering_runtime.py::test_house_numbering_us1_us3_real_postgis
/// (US4: certificate import, safe replay, survey evidence, reconciliation).
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn us4_import_certificate_replays_safely_and_reconciles() {
    let env = support::fixture().await;
    let w = setup(&env).await;
    apply_number(&env, &w).await;
    let base = &w.base;
    let imports = format!("{base}/imports");

    let certificate_csv = format!(
        "building_id,route_id,raw_number\n{},{},2\n",
        w.building, w.route
    )
    .into_bytes();
    let mapping = json!({
        "building_id": "building_id",
        "route_id": "route_id",
        "raw_number": "raw_number",
    })
    .to_string();
    let form = |origin: &'static str| {
        [
            ("source_format", "csv"),
            ("origin", origin),
            ("mapping_json", mapping.as_str()),
            ("default_source_reference", "CERT-TEST-001"),
            ("default_confidence", "authoritative"),
        ]
    };

    let imported = expect(
        env.multipart(
            Who::Owner,
            &imports,
            &form("certificate"),
            ("certificate.csv", "text/csv", certificate_csv.as_slice()),
        )
        .await,
        StatusCode::CREATED,
    );
    assert_eq!(imported["batch"]["accepted_count"], 1);
    assert_eq!(imported["batch"]["rejected_count"], 0);
    let replayed = expect(
        env.multipart(
            Who::Owner,
            &imports,
            &form("certificate"),
            ("certificate.csv", "text/csv", certificate_csv.as_slice()),
        )
        .await,
        StatusCode::CREATED,
    );
    assert_eq!(replayed["replayed"], true);

    expect(
        env.multipart(
            Who::Owner,
            &imports,
            &form("survey"),
            ("survey.csv", "text/csv", certificate_csv.as_slice()),
        )
        .await,
        StatusCode::CREATED,
    );
    let reconciled = expect(
        env.post(
            Who::Owner,
            &format!("{base}/reconciliation/rebuild"),
            json!({"removed_building_ids": [], "estimated_building_ids": []}),
        )
        .await,
        StatusCode::OK,
    );
    // The shared project also holds other tests' cases: assert on this building's case.
    assert!(items(&reconciled).iter().any(
        |item| item["building_id"] == w.building.to_string() && item["case_class"] == "matched"
    ));
}

/// Port of test_house_numbering_runtime.py::test_house_numbering_us1_us3_real_postgis
/// (US6/US7: assignment, offline survey sync + replay, review, progress, xlsx report).
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn us6_us7_offline_survey_replay_review_and_progress() {
    let env = support::fixture().await;
    let w = setup(&env).await;
    let base = &w.base;

    expect(
        env.post(
            Who::Owner,
            &format!("{base}/assignments"),
            json!({
                "scope_kind": "route",
                "scope_id": w.route.to_string(),
                "assignee_actor_id": w.actor,
                "starts_on": "2020-01-01",
                "target_count": 1,
            }),
        )
        .await,
        StatusCode::CREATED,
    );

    let client_uuid = Uuid::new_v4().to_string();
    let operation = json!({
        "client_uuid": client_uuid,
        "building_id": w.building.to_string(),
        "x": 20, "y": -10, "crs_code": 3857,
        "condition": "house",
        "photo_artifact_ids": [],
    });
    let sync_path = format!("{base}/survey/sync");
    let synced = expect(
        env.post(Who::Owner, &sync_path, json!({"operations": [operation]}))
            .await,
        StatusCode::OK,
    );
    let survey_id = synced["applied"][0].as_str().unwrap().to_owned();
    let replay = expect(
        env.post(Who::Owner, &sync_path, json!({"operations": [operation]}))
            .await,
        StatusCode::OK,
    );
    assert_eq!(replay["replayed"], json!([survey_id]));

    let reviewed = expect(
        env.post(
            Who::Owner,
            &format!("{base}/surveys/{survey_id}/review"),
            json!({"expected_revision": 1, "decision": "accepted"}),
        )
        .await,
        StatusCode::OK,
    );
    assert_eq!(reviewed["state"], "accepted");

    // DIFF: progress is project-wide and the fixture is shared, so exact `positions == 1`,
    // `houses == 1` and `completion == 100.0` become lower bounds plus a persisted-state check.
    let progress = expect(
        env.get(Who::Owner, &format!("{base}/progress")).await,
        StatusCode::OK,
    );
    assert!(progress["positions"].as_i64().unwrap() >= 1, "{progress}");
    assert!(progress["houses"].as_i64().unwrap() >= 1, "{progress}");
    assert!(progress["completion"].is_number(), "{progress}");
    let state: String = sqlx::query_scalar(
        "SELECT state FROM house_numbering.surveys \
         WHERE organization_id=$1 AND project_id=$2 AND building_id=$3",
    )
    .bind(env.org)
    .bind(env.project)
    .bind(w.building)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert_eq!(state, "accepted");

    let (status, _, xlsx) = env
        .download(Who::Owner, &format!("{base}/progress/report.xlsx"))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(xlsx.starts_with(b"PK"));
}

/// Port of test_house_numbering_runtime.py::test_house_numbering_us1_us3_real_postgis
/// (US8/US9: official dossier from approved authoritative state, PDF download).
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn us8_us9_official_document_download() {
    let env = support::fixture().await;
    let w = setup(&env).await;
    approve(&env, &w).await;
    let base = &w.base;

    let document = expect(
        env.post(
            Who::Owner,
            &format!("{base}/documents"),
            json!({
                "building_id": w.building.to_string(),
                "doc_type": "certificate",
                "output_format": "pdf",
                "template_revision": "test-template-v1",
                "template_verified": true,
            }),
        )
        .await,
        StatusCode::CREATED,
    );
    assert_eq!(document["status"], "official");
    let id = document["id"].as_str().unwrap();
    let (status, content_type, bytes) = env
        .download(Who::Owner, &format!("{base}/documents/{id}/download"))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        content_type.starts_with("application/pdf"),
        "{content_type}"
    );
    assert!(bytes.starts_with(b"%PDF"));
}

/// Port of test_house_numbering_runtime.py::test_house_numbering_us1_us3_real_postgis
/// (US10/US11: search, protected household read, public-allowlist export).
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn us10_us11_search_private_household_and_public_export() {
    let env = support::fixture().await;
    let w = setup(&env).await;
    approve(&env, &w).await;
    let base = &w.base;

    // The shared project can hold many buildings numbered "2": widen the page so ours is returned.
    let searched = expect(
        env.get(Who::Owner, &format!("{base}/search?query=2&limit=500"))
            .await,
        StatusCode::OK,
    );
    assert!(items(&searched)
        .iter()
        .any(|item| item["building_id"] == w.building.to_string()));

    let purpose = "integration privacy verification";
    expect(
        env.post(
            Who::Owner,
            &format!("{base}/private-households"),
            json!({
                "building_id": w.building.to_string(),
                "purpose": purpose,
                "consent": true,
                "lawful_basis_ref": "TEST-CONSENT",
                "protected_data": {"owner_name": "SENSITIVE OWNER", "phone": "0900000000"},
            }),
        )
        .await,
        StatusCode::CREATED,
    );
    let private_read = expect(
        env.get(
            Who::Owner,
            &format!(
                "{base}/buildings/{}/private-households?purpose=integration%20privacy%20verification",
                w.building
            ),
        )
        .await,
        StatusCode::OK,
    );
    assert_eq!(
        private_read["items"][0]["protected_data"]["owner_name"],
        "SENSITIVE OWNER"
    );

    // Privacy audit: reads and writes of protected data are logged without the data itself.
    for action in ["private.create", "private.read"] {
        let logged: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM house_numbering.access_log \
             WHERE organization_id=$1 AND project_id=$2 AND action=$3 AND metadata->>'building_id'=$4",
        )
        .bind(env.org)
        .bind(env.project)
        .bind(action)
        .bind(w.building.to_string())
        .fetch_one(&env.admin)
        .await
        .unwrap();
        assert!(logged >= 1, "missing access_log entry for {action}");
    }
    let leaked: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM house_numbering.access_log \
         WHERE organization_id=$1 AND project_id=$2 \
           AND (metadata::text LIKE '%SENSITIVE OWNER%' OR metadata::text LIKE '%0900000000%')",
    )
    .bind(env.org)
    .bind(env.project)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert_eq!(leaked, 0);

    let exported = expect(
        env.post(
            Who::Owner,
            &format!("{base}/exports"),
            json!({
                "fields": ["building_id", "house_number", "route_name"],
                "output_format": "csv",
                "include_private": false,
            }),
        )
        .await,
        StatusCode::CREATED,
    );
    let artifact = exported["artifact_id"].as_str().unwrap();
    let (status, _, bytes) = env
        .download(Who::Owner, &format!("{base}/exports/{artifact}/download"))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(!contains(&bytes, b"SENSITIVE OWNER"));
    assert!(!contains(&bytes, b"0900000000"));
    assert!(contains(&bytes, b"house_number"));
}

/// Port of test_house_numbering_runtime.py::test_house_numbering_us1_us3_real_postgis
/// (disable hides the module routes, re-enable restores them).
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn module_disable_hides_routes_and_reenable_restores_them() {
    let env = support::fixture().await;
    let w = setup(&env).await;
    let base = &w.base;

    expect(
        env.post(
            Who::Owner,
            &format!("{}/extensions/house_numbering/disable", env.project_path()),
            json!({}),
        )
        .await,
        StatusCode::OK,
    );
    let (status, _) = env.get(Who::Owner, &format!("{base}/routes")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    expect(
        env.post(
            Who::Owner,
            &format!("{}/extensions/activations", env.project_path()),
            json!({"manifest_id": w.manifest}),
        )
        .await,
        StatusCode::CREATED,
    );
    let routes = expect(
        env.get(Who::Owner, &format!("{base}/routes")).await,
        StatusCode::OK,
    );
    assert!(items(&routes)
        .iter()
        .any(|route| route["id"] == w.route.to_string()));
}
