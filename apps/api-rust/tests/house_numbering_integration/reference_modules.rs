//! Port of tests/modules/test_reference_modules.py: two materially distinct vertical modules
//! (house_numbering, land_asset) validated through the Core extension API (R014 ADR-008).
//! UNVERIFIED: written without execution.

use crate::extension_portability::{
    activate, fresh_project, manifest, register_house, register_manifest,
};
use crate::support::{self, Who};
use http::StatusCode;
use serde_json::json;

/// Port of test_two_independent_reference_modules_validate_core_extension_model.
///
/// DIFF: the Python "world" is a fresh organization; here it is a fresh project of the fixture
/// organization, so the exact record counts below hold on the shared fixture.
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn two_independent_reference_modules_validate_core_extension_model() {
    let env = support::fixture().await;
    let world = fresh_project(&env).await;
    let proj_base = world.project.clone();
    let house_manifest = manifest("house_numbering");
    let land_manifest = manifest("land_asset");

    // Register & activate Reference Module 1: House Numbering (rejects the raw manifest first).
    register_house(&env, Who::Owner, &world, &house_manifest).await;
    for number in [1, 3, 5] {
        let plate = json!({
            "street_name": "Tran Hung Dao",
            "house_number": number.to_string(),
            "side": "left",
            "ward_code": "W01",
            "verified": true,
        });
        let (status, record) = env
            .post(
                Who::Owner,
                &format!("{proj_base}/extensions/house_numbering/records"),
                json!({"entity_name": "address_plate", "payload": plate}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{record}");
    }

    // Register & activate Reference Module 2: Land & Asset Registry.
    let land_id = register_manifest(&env, Who::Owner, &world.org, &land_manifest).await;
    activate(&env, Who::Owner, &proj_base, &land_id).await;
    let inspection = json!({
        "asset_code": "LND-QN-0042",
        "land_use_code": "ODT",
        "area_m2": 185.5,
        "condition_score": 5,
        "inspector_note": "Verified boundary markers",
    });
    let (status, record) = env
        .post(
            Who::Owner,
            &format!("{proj_base}/extensions/land_asset/records"),
            json!({"entity_name": "asset_inspection", "payload": inspection}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{record}");

    // Both modules operate independently in the same project.
    let (status, houses) = env
        .get(
            Who::Owner,
            &format!("{proj_base}/extensions/house_numbering/records"),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{houses}");
    let (status, lands) = env
        .get(
            Who::Owner,
            &format!("{proj_base}/extensions/land_asset/records"),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{lands}");
    assert_eq!(houses["items"].as_array().unwrap().len(), 3);
    assert_eq!(lands["items"].as_array().unwrap().len(), 1);
    assert_eq!(lands["items"][0]["payload"]["asset_code"], "LND-QN-0042");
}
