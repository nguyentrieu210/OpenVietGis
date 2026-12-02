//! Port of modules/house_numbering/tests/integration/test_house_numbering_batch_100.py
use crate::support::{self, unique, Who};
use http::StatusCode;
use serde_json::json;
use uuid::Uuid;

/// Port of test_house_numbering_batch_100.py::test_document_batch_100_synthetic_buildings
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn document_batch_100_synthetic_buildings() {
    let env = support::fixture().await;
    env.activate_house_numbering().await;
    let hn = env.hn();
    let token = unique("b100");
    let short = &token[5..13];

    let line_source = env
        .seed_source(
            "LineString",
            "route-batch",
            "LINESTRING(0 0,1000 0)",
            json!({"min_x": 0, "min_y": 0, "max_x": 1000, "max_y": 0, "crs_code": 3857}),
        )
        .await;

    let (status, rule) = env
        .post(
            Who::Owner,
            &format!("{hn}/rules"),
            json!({
                "version": format!("BATCH-100-{short}"),
                "status": "authoritative",
                "authority_ref": "SYNTHETIC-BATCH-AUTHORITY",
                "left_odd": true,
                "suffix_style": "letters",
                "max_distance_m": 100,
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{rule}");
    let rule_id: Uuid = rule["id"].as_str().unwrap().parse().unwrap();

    let (status, route) = env
        .post(
            Who::Owner,
            &format!("{hn}/routes"),
            json!({
                "name": format!("Batch 100 route {token}"),
                "route_type": "street",
                "source_id": line_source.to_string(),
                "feature_id": "route-batch",
                "direction_state": "forward",
                "source_label": "synthetic batch fixture",
                "status": "confirmed",
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{route}");
    let route_id: Uuid = route["id"].as_str().unwrap().parse().unwrap();

    let mut building_ids: Vec<Uuid> = Vec::new();
    for index in 0..100 {
        let x = 5 + index * 8;
        let feature = format!("batch-{index}");
        let source_id = env
            .seed_source(
                "Point",
                &feature,
                &format!("POINT({x} -3)"),
                json!({"min_x": x, "min_y": -3, "max_x": x, "max_y": -3, "crs_code": 3857}),
            )
            .await;
        let (status, building) = env
            .post(
                Who::Owner,
                &format!("{hn}/buildings"),
                json!({
                    "route_id": route_id.to_string(),
                    "source_id": source_id.to_string(),
                    "feature_id": feature,
                    "parcel_ref": format!("BATCH-{:03}-{short}", index + 1),
                    "eligibility": "eligible",
                }),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{building}");
        building_ids.push(building["id"].as_str().unwrap().parse().unwrap());
    }

    let actor: Uuid =
        sqlx::query_scalar("SELECT created_by_actor_id FROM house_numbering.rules WHERE id=$1")
            .bind(rule_id)
            .fetch_one(&env.admin)
            .await
            .unwrap();
    for (index, building_id) in building_ids.iter().enumerate() {
        let index = index + 1;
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
        .bind(building_id)
        .bind(route_id)
        .bind((index * 2).to_string())
        .bind((index * 8) as f64)
        .bind(rule_id)
        .bind(actor)
        .execute(&env.admin)
        .await
        .unwrap();
    }

    let audit_before: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit.audit_events
         WHERE organization_id=$1 AND action='house_numbering.document.issue'
           AND resource_type='house_numbering_document'",
    )
    .bind(env.org)
    .fetch_one(&env.admin)
    .await
    .unwrap();

    let (status, batch) = env
        .post(
            Who::Owner,
            &format!("{hn}/documents/batch"),
            json!({
                "building_ids": building_ids.iter().map(Uuid::to_string).collect::<Vec<_>>(),
                "doc_type": "plate",
                "output_format": "pdf",
                "template_revision": "batch-100-v1",
                "template_verified": true,
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{batch}");
    let items = batch["items"].as_array().unwrap();
    assert_eq!(items.len(), 100);
    assert!(items.iter().all(|item| item["status"] == "official"));
    assert!(items.iter().all(|item| item["artifact_id"]
        .as_str()
        .is_some_and(|id| !id.is_empty())));

    for item in [&items[0], &items[items.len() - 1]] {
        let (status, _, bytes) = env
            .download(
                Who::Owner,
                &format!("{hn}/documents/{}/download", item["id"].as_str().unwrap()),
            )
            .await;
        assert_eq!(status, StatusCode::OK);
        assert!(bytes.starts_with(b"%PDF"));
    }

    // Shared fixture: count only the documents of the buildings created here.
    let document_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM house_numbering.documents
         WHERE organization_id=$1 AND project_id=$2
           AND doc_type='plate' AND status='official' AND building_id = ANY($3)",
    )
    .bind(env.org)
    .bind(env.project)
    .bind(&building_ids)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    // Audit rows are counted as a delta over the batch (the fixture is shared).
    let audit_after: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit.audit_events
         WHERE organization_id=$1 AND action='house_numbering.document.issue'
           AND resource_type='house_numbering_document'",
    )
    .bind(env.org)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert_eq!(document_count, 100);
    assert!(
        audit_after - audit_before >= 100,
        "audit delta {}",
        audit_after - audit_before
    );
}
