//! Port of modules/house_numbering/tests/integration/test_official_runtime_contract.py.
use crate::support::{self, Env, Who};
use http::StatusCode;
use serde_json::{json, Value};

fn hn_activation(listed: &Value) -> Value {
    listed["items"]
        .as_array()
        .expect("activations items")
        .iter()
        .find(|item| item["extension_key"] == "house_numbering")
        .cloned()
        .expect("house_numbering activation present")
}

async fn activation(env: &Env) -> Value {
    let (status, listed) = env
        .get(
            Who::Owner,
            &format!("{}/extensions/activations", env.project_path()),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    hn_activation(&listed)
}

/// Port of test_official_runtime_contract.py::test_official_runtime_contract_is_pinned
///
/// The Python test leaves the manifest corrupted; the fixture here is shared, so the
/// original capabilities are restored (and the activation re-enabled) before the
/// observations are asserted.
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn official_runtime_contract_is_pinned() {
    let env = support::fixture().await;
    let org = env.org_path();
    let project = env.project_path();

    // DIFF: the Rust catalog endpoint exposes the shipped key/version (not entity_schemas),
    // so the shipped manifest body is rebuilt from it; the 409 is decided on the official key.
    let (status, catalog) = env
        .get(Who::Owner, &format!("{org}/extensions/official"))
        .await;
    assert_eq!(status, StatusCode::OK, "{catalog}");
    let shipped = catalog["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["extension_key"] == "house_numbering")
        .cloned()
        .expect("shipped house_numbering manifest");
    let shipped_version = shipped["version"].as_str().unwrap().to_owned();

    let (status, rejected) = env
        .post(
            Who::Owner,
            &format!("{org}/extensions/manifests"),
            json!({
                "extension_key": "house_numbering",
                "version": shipped_version,
                "display_name": shipped["display_name"],
                "description": shipped["description"],
                "capabilities": shipped["capabilities"],
                "ui_contributions": shipped["ui_contributions"],
                "entity_schemas": {},
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{rejected}");

    let (status, official) = env
        .post(
            Who::Owner,
            &format!("{org}/extensions/official/house_numbering/register"),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{official}");
    let mid = official["id"].as_str().unwrap().to_owned();
    let (_, repeat) = env
        .post(
            Who::Owner,
            &format!("{org}/extensions/official/house_numbering/register"),
            json!({}),
        )
        .await;
    assert_eq!(repeat["id"], mid);

    let (status, activated) = env
        .post(
            Who::Owner,
            &format!("{project}/extensions/activations"),
            json!({"manifest_id": mid}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{activated}");
    let active = activation(&env).await;
    assert_eq!(active["manifest_version"], shipped_version.as_str());
    assert_eq!(active["runtime_compatible"], true);
    let runtime = format!("{}/routes", env.hn());
    assert_eq!(env.get(Who::Owner, &runtime).await.0, StatusCode::OK);

    // Simulate a legacy, same-version metadata collision in the isolated test database.
    let mid_uuid: uuid::Uuid = mid.parse().unwrap();
    let original: Value =
        sqlx::query_scalar("SELECT capabilities FROM extensions.manifests WHERE id=$1")
            .bind(mid_uuid)
            .fetch_one(&env.admin)
            .await
            .unwrap();
    sqlx::query("UPDATE extensions.manifests SET capabilities=$1::jsonb WHERE id=$2")
        .bind(json!(["different_capability"]))
        .bind(mid_uuid)
        .execute(&env.admin)
        .await
        .unwrap();
    let register_collision = env
        .post(
            Who::Owner,
            &format!("{org}/extensions/official/house_numbering/register"),
            json!({}),
        )
        .await
        .0;
    let incompatible = activation(&env).await;
    let runtime_after = env.get(Who::Owner, &runtime).await.0;
    let reactivate_collision = env
        .post(
            Who::Owner,
            &format!("{project}/extensions/activations"),
            json!({"manifest_id": mid}),
        )
        .await
        .0;
    // Restore the shared fixture before asserting so a failure cannot poison later tests.
    sqlx::query("UPDATE extensions.manifests SET capabilities=$1::jsonb WHERE id=$2")
        .bind(original)
        .bind(mid_uuid)
        .execute(&env.admin)
        .await
        .unwrap();
    assert_eq!(register_collision, StatusCode::CONFLICT);
    assert_eq!(incompatible["runtime_compatible"], false);
    assert_eq!(runtime_after, StatusCode::NOT_FOUND);
    assert_eq!(reactivate_collision, StatusCode::CONFLICT);

    let (status, disabled) = env
        .post(
            Who::Owner,
            &format!("{project}/extensions/house_numbering/disable"),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{disabled}");
    // Leave the shared fixture usable for the other tests.
    env.activate_house_numbering().await;
}
