//! Ports of `modules/house_numbering/tests/integration/test_survey_signoff.py`.
//! UNVERIFIED: written without execution. The survey source is created per run through the
//! Core manual-layer API, so sign-offs and locks are scoped to this test's own source.

use std::collections::HashMap;

use http::StatusCode;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::support::{self, Env, Who};

const FIELDS: [&str; 5] = ["ap", "ten_duong", "trang_thai", "xu_ly", "so_nha"];

fn point(ap: &str, road: &str, state: &str, handling: &str, number: &str) -> Value {
    json!({"ap": ap, "ten_duong": road, "trang_thai": state, "xu_ly": handling, "so_nha": number})
}

/// The Python `commit` / `update` / `create` closures over one manual survey layer.
struct Survey<'a> {
    env: &'a Env,
    root: String,
    layer_id: String,
    source_id: String,
    points: HashMap<String, Value>,
}

impl Survey<'_> {
    async fn commit(&self, ops: Value) -> (StatusCode, Value) {
        let (_, layer) = self
            .env
            .get(
                Who::Owner,
                &format!("{}/layers/{}", self.root, self.layer_id),
            )
            .await;
        let source = &layer["source"];
        self.env
            .post(
                Who::Owner,
                &format!("{}/sources/{}/changesets", self.root, self.source_id),
                json!({
                    "operation_id": Uuid::new_v4().to_string(),
                    "base_content_revision": source["content_revision"],
                    "base_schema_revision": source["schema_revision"],
                    "summary": "spec 051 test",
                    "operations": ops,
                }),
            )
            .await
    }

    async fn update(&mut self, fid: &str, patch: Value) -> (StatusCode, Value) {
        let mut merged = self.points[fid].clone();
        for (key, value) in patch.as_object().expect("patch object") {
            merged[key] = value.clone();
        }
        let response = self
            .commit(json!([{"op_type": "update", "feature_id": fid, "properties": merged}]))
            .await;
        if response.0 == StatusCode::CREATED {
            self.points.insert(fid.to_owned(), merged);
        }
        response
    }

    async fn create(&self, fid: &str, attrs: Value) -> (StatusCode, Value) {
        self.commit(json!([{
            "op_type": "create", "feature_id": fid,
            "geometry": {"type": "Point", "coordinates": [106.61, 10.71]}, "properties": attrs,
        }]))
        .await
    }
}

/// Port of test_survey_signoff.py::test_signoff_requires_full_reconciliation_and_locks_points
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn signoff_requires_full_reconciliation_and_locks_points() {
    let env = support::fixture().await;
    let manifest_id = env.activate_house_numbering().await;
    let (root, module) = (env.project_path(), env.hn());
    let activations = format!("{root}/extensions/activations");
    // Re-activating is idempotent and returns the activation row the Python test deactivates.
    let (status, activated) = env
        .post(
            Who::Owner,
            &activations,
            json!({"manifest_id": manifest_id}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{activated}");
    let activation_id = activated["id"].as_str().unwrap().to_owned();

    let fields: Vec<Value> = FIELDS
        .iter()
        .map(|f| json!({"field_id": f, "name": f, "type": "text", "nullable": true}))
        .collect();
    let (status, layer) = env
        .post(
            Who::Owner,
            &format!("{root}/layers/manual"),
            json!({
                "operation_id": Uuid::new_v4().to_string(),
                "name": format!("Khảo sát số nhà kiểm thử {}", &support::unique("s")[2..10]),
                "geometry_family": "Point",
                "fields": fields,
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{layer}");
    let source_id = layer["source_id"].as_str().unwrap().to_owned();
    let mut survey = Survey {
        env: &env,
        root: root.clone(),
        layer_id: layer["layer_id"].as_str().unwrap().to_owned(),
        source_id: source_id.clone(),
        points: HashMap::new(),
    };
    let seed_points = [
        (
            "a1",
            point("Ấp 1", "Đường A", "thieu_so", "chua_xu_ly", "10"),
        ),
        // Stray spaces and an empty xu_ly: grouped and counted like the UI does (trimmed, pending).
        ("a2", point("Ấp 1 ", "Đường A", "sai_so", "", "12")),
        ("a3", point("Ấp 1", "Đường A", "khop", "chua_xu_ly", "14")),
        ("b1", point("Ấp 1", "Đường B", "sai_so", "chua_xu_ly", "3")),
        (
            "c1",
            point("Ấp 2", "Đường C", "thieu_so", "chua_xu_ly", "5"),
        ),
    ];
    let ops: Vec<Value> = seed_points
        .iter()
        .enumerate()
        .map(|(i, (fid, props))| {
            let lon = 106.6 + (i as f64) * 0.001;
            json!({
                "op_type": "create", "feature_id": fid,
                "geometry": {"type": "Point", "coordinates": [lon, 10.7]},
                "properties": props,
            })
        })
        .collect();
    let (status, seeded) = survey.commit(Value::Array(ops)).await;
    assert_eq!(status, StatusCode::CREATED, "{seeded}");
    survey.points = seed_points
        .iter()
        .map(|(f, p)| ((*f).to_owned(), p.clone()))
        .collect();

    let signoffs = format!("{module}/survey-signoffs");
    let road_a = json!({"source_ids": [source_id], "ap": "Ấp 1", "ten_duong": "Đường A"});

    let (status, early) = env.post(Who::Owner, &signoffs, road_a.clone()).await;
    assert!(
        status == StatusCode::CONFLICT && early["code"] == "SURVEY_SCOPE_INCOMPLETE",
        "{early}"
    );
    assert_eq!(early["details"], json!({"pending": 2, "total": 3}));
    let mut blank = road_a.clone();
    blank["ten_duong"] = json!("   ");
    let (status, blank) = env.post(Who::Owner, &signoffs, blank).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{blank}");

    assert_eq!(
        survey.update("a1", json!({"xu_ly": "giu"})).await.0,
        StatusCode::CREATED
    );
    assert_eq!(
        survey.update("a2", json!({"xu_ly": "bo"})).await.0,
        StatusCode::CREATED
    );
    let (status, signed) = env.post(Who::Owner, &signoffs, road_a.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{signed}");
    let [signoff] = items(&signed).as_slice() else {
        panic!("expected exactly one sign-off: {signed}");
    };
    assert_eq!(signoff["point_count"], 3);
    let (status, again) = env.post(Who::Owner, &signoffs, road_a.clone()).await;
    assert!(
        status == StatusCode::CONFLICT && again["code"] == "SURVEY_SCOPE_SIGNED",
        "{again}"
    );
    let (status, hamlet) = env
        .post(
            Who::Owner,
            &signoffs,
            json!({"source_ids": [source_id], "ap": "Ấp 1"}),
        )
        .await;
    assert!(
        status == StatusCode::CONFLICT && hamlet["details"]["pending"] == 1,
        "{hamlet}"
    );

    let (status, locked) = survey.update("a3", json!({"so_nha": "14A"})).await;
    assert_eq!(status, StatusCode::CONFLICT, "{locked}");
    assert!(
        locked["code"] == "DATA_LOCKED" && locked["message"].as_str().unwrap().contains("Đường A"),
        "{locked}"
    );
    // Matched although stored as "Ấp 1 ".
    assert_eq!(
        survey.update("a2", json!({"so_nha": "12B"})).await.0,
        StatusCode::CONFLICT
    );
    let delete = survey
        .commit(json!([{"op_type": "delete", "feature_id": "a1"}]))
        .await;
    assert_eq!(delete.0, StatusCode::CONFLICT);
    // Nothing can be moved or created into the signed road either.
    assert_eq!(
        survey
            .update("c1", json!({"ap": "Ấp 1", "ten_duong": "Đường A"}))
            .await
            .0,
        StatusCode::CONFLICT
    );
    let new_point = point("Ấp 1", "Đường A", "thieu_so", "chua_xu_ly", "16");
    assert_eq!(survey.create("a4", new_point).await.0, StatusCode::CONFLICT);
    // Editing outside the signed road still works although Core bumps every row's revision.
    let outside = survey
        .update("b1", json!({"xu_ly": "da_sua", "so_nha": "5"}))
        .await;
    assert_eq!(outside.0, StatusCode::CREATED);
    assert_eq!(
        survey.update("c1", json!({"xu_ly": "bo"})).await.0,
        StatusCode::CREATED
    );
    // Adding a field rewrites attributes with a new null key; existing values are unchanged, so it passes.
    let changed = sqlx::query(
        "UPDATE spatial.reference_features SET attributes=attributes||jsonb_build_object('ghi_chu',NULL) WHERE source_id=$1",
    )
    .bind(source_id.parse::<Uuid>().unwrap())
    .execute(&env.admin)
    .await
    .unwrap()
    .rows_affected();
    assert_eq!(changed, 5);

    let by_source = format!("{signoffs}?source_id={source_id}");
    let (status, listed) = env.get(Who::Owner, &by_source).await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    let roads: Vec<&Value> = items(&listed).iter().map(|s| &s["ten_duong"]).collect();
    assert_eq!(roads, [&json!("Đường A")]);

    let revoke = format!("{signoffs}/{}/revoke", signoff["id"].as_str().unwrap());
    let (status, short) = env
        .post(Who::Owner, &revoke, json!({"reason": " x "}))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{short}");
    let (status, revoked) = env
        .post(Who::Owner, &revoke, json!({"reason": "Sửa lại số 14"}))
        .await;
    assert!(
        status == StatusCode::OK && !revoked["revoked_at"].is_null(),
        "{revoked}"
    );
    let relaxed = survey
        .update("a3", json!({"so_nha": "14A", "xu_ly": "da_sua"}))
        .await;
    assert_eq!(relaxed.0, StatusCode::CREATED, "{}", relaxed.1);
    let (_, empty) = env.get(Who::Owner, &by_source).await;
    assert!(items(&empty).is_empty(), "{empty}");

    let (status, whole) = env
        .post(
            Who::Owner,
            &signoffs,
            json!({"source_ids": [source_id], "ap": "Ấp 1"}),
        )
        .await;
    assert!(
        status == StatusCode::CREATED && items(&whole)[0]["point_count"] == 4,
        "{whole}"
    );
    assert_eq!(
        survey.update("b1", json!({"so_nha": "7"})).await.0,
        StatusCode::CONFLICT
    );

    // Deactivating the plugin lifts the lock, so Core data is never frozen.
    let (status, off) = env
        .post(
            Who::Owner,
            &format!("{activations}/{activation_id}/deactivate"),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{off}");
    let unlocked = survey.update("b1", json!({"so_nha": "7"})).await;
    assert_eq!(unlocked.0, StatusCode::CREATED, "{}", unlocked.1);

    // Restore the shared fixture's activation before the outsider check (module routes need it).
    let (status, restored) = env
        .post(
            Who::Owner,
            &activations,
            json!({"manifest_id": manifest_id}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{restored}");
    let (status, denied) = env.get(Who::Outsider, &by_source).await;
    assert!(
        status == StatusCode::FORBIDDEN || status == StatusCode::NOT_FOUND,
        "{status} {denied}"
    );
}

fn items(value: &Value) -> &Vec<Value> {
    value["items"].as_array().expect("items array")
}
