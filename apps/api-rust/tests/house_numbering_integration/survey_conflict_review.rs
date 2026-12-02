//! Ports of `modules/house_numbering/tests/integration/test_survey_conflict_review.py`.
//! UNVERIFIED: written without execution. The shared fixture is not recreated per test, so the
//! route code (`tuyen_id`), road names and every DB count are scoped to this run's own rows.

use std::collections::HashMap;

use http::{Method, StatusCode};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::support::{self, Env, Who};

fn items(value: &Value) -> &Vec<Value> {
    value["items"].as_array().expect("items array")
}

/// `{**base, **extra}` for JSON objects.
fn with(base: &Value, extra: Value) -> Value {
    let mut out = base.clone();
    for (key, value) in extra.as_object().expect("object") {
        out[key] = value.clone();
    }
    out
}

fn has_error(row: &Value, error: &str) -> bool {
    row["errors"]
        .as_array()
        .is_some_and(|e| e.contains(&json!(error)))
}

/// Python `seed(fid, wkt, family, attrs)`.
async fn seed(env: &Env, fid: &str, wkt: &str, family: &str, attrs: Value) -> Uuid {
    let extent = json!({"min_x": 0, "min_y": 0, "max_x": 100, "max_y": 150, "crs_code": 3857});
    let sid = env.seed_source(family, fid, wkt, extent).await;
    sqlx::query("UPDATE spatial.reference_features SET attributes=$1::jsonb WHERE source_id=$2")
        .bind(attrs)
        .bind(sid)
        .execute(&env.admin)
        .await
        .unwrap();
    sid
}

/// Python `_create_route` from the edge-acceptance suite.
async fn create_route(
    env: &Env,
    module: &str,
    name: &str,
    source: Uuid,
    feature: &str,
    parent: Option<&str>,
    prefix: Option<&str>,
) -> Value {
    let (status, route) = env
        .post(
            Who::Owner,
            &format!("{module}/routes"),
            json!({
                "name": name,
                "route_type": if parent.is_some() { "alley" } else { "street" },
                "parent_route_id": parent,
                "prefix": prefix,
                "source_id": source.to_string(),
                "feature_id": feature,
                "direction_state": "forward",
                "source_label": "HN019 edge fixture",
                "status": "confirmed",
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{route}");
    route
}

async fn count(env: &Env, sql: &str, binds: &[&str]) -> i64 {
    let mut query = sqlx::query_scalar::<_, i64>(sql).bind(env.org);
    for bind in binds {
        query = query.bind(*bind);
    }
    query.fetch_one(&env.admin).await.unwrap()
}

/// Audit rows of one action tied to a geometry review (resource id or `geometry_review_id`).
async fn audit_count(env: &Env, action: &str, review: &str) -> i64 {
    count(
        env,
        "SELECT count(*) FROM audit.audit_events WHERE organization_id=$1 AND action=$2
           AND (resource_id::text=$3 OR metadata->>'geometry_review_id'=$3)",
        &[action, review],
    )
    .await
}

/// Port of test_survey_conflict_review.py::test_survey_conflict_breakdown_and_guard
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn survey_conflict_breakdown_and_guard() {
    let env = support::fixture().await;
    env.activate_house_numbering().await;
    let module = env.hn();
    let t = Uuid::new_v4().simple().to_string()[..8].to_owned();
    let (road, road_b, road_c) = (
        format!("Đường A {t}"),
        format!("Đường B {t}"),
        format!("Đường C {t}"),
    );
    let legacy = format!("legacy-{t}");

    let root_source = seed(
        &env,
        "root",
        "LINESTRING(0 0,100 0)",
        "LineString",
        json!({"ten": road}),
    )
    .await;
    let root = create_route(&env, &module, &road, root_source, "root", None, None).await;
    let root_id = root["id"].as_str().unwrap().to_owned();
    let route = seed(
        &env,
        "r",
        "LINESTRING(20 0,20 50)",
        "LineString",
        json!({
            "ten": format!("{road} hẻm 91"), "prefix": "91", "route_type": "alley",
            "route_code": legacy, "parent_code": root_id, "review_reason": "parent_required",
        }),
    )
    .await;

    let mut refs: HashMap<&str, Uuid> = HashMap::new();
    let mut bids: HashMap<&str, String> = HashMap::new();
    for (fid, building_road, alley) in [
        ("exact", Some(road.as_str()), Some("91")),
        ("desc", Some(road.as_str()), Some("91/14")),
        ("branch", Some(road.as_str()), Some("15")),
        ("road", Some(road_b.as_str()), Some("91")),
        ("missing", Some(road.as_str()), None),
        ("missing2", Some(road.as_str()), None),
        ("nameless", None, Some("91")),
    ] {
        let sid = seed(
            &env,
            fid,
            "POINT(20 5)",
            "Point",
            json!({"ten_duong": building_road, "hem": alley, "tuyen_id": legacy}),
        )
        .await;
        refs.insert(fid, sid);
        let (status, building) = env
            .post(
                Who::Owner,
                &format!("{module}/buildings"),
                json!({"source_id": sid.to_string(), "feature_id": fid, "eligibility": "eligible"}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{building}");
        bids.insert(fid, building["id"].as_str().unwrap().to_owned());
    }
    let key = format!("{route}:r");
    let body = json!({
        "layers": [{
            "source_id": route.to_string(),
            "mapping": {
                "name": "ten", "code": "route_code", "parent_code": "parent_code",
                "prefix": "prefix", "route_type": "route_type",
            },
        }],
        "overrides": {key.clone(): {"parent_code": root_id, "prefix": "91", "reviewed": true}},
    });
    let preview_url = format!("{module}/route-import/preview");
    let apply_url = format!("{module}/route-import/apply");

    let (status, plan) = env.post(Who::Owner, &preview_url, body.clone()).await;
    assert_eq!(status, StatusCode::OK, "{plan}");
    let row = &items(&plan)[0];
    assert_eq!(
        row["survey_evidence"],
        json!({"referenced": 7, "unassigned": 7, "address_conflicts": 3})
    );
    assert_eq!(
        row["survey_review"]["counts"],
        json!({
            "exact": 1, "descendant": 1, "different_branch": 1,
            "different_road": 1, "missing_prefix": 2, "missing_road": 1,
        })
    );
    let groups: HashMap<&str, &Value> = row["survey_review"]["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| (g["kind"].as_str().unwrap(), g))
        .collect();
    assert_eq!(
        groups["descendant"]["examples"],
        json!([{"source_id": refs["desc"].to_string(), "feature_id": "desc"}])
    );
    assert!(has_error(row, "review_survey_address_conflict"), "{row}");
    let (status, applied) = env
        .post(
            Who::Owner,
            &apply_url,
            with(
                &body,
                json!({"preview_token": plan["preview_token"], "selected_keys": [key]}),
            ),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{applied}");
    assert_eq!(row["geometry_stage_eligible"], true);

    // Geometry review is not a waiver of the address review checkbox.
    let stage_body = with(
        &body,
        json!({"overrides": {key.clone(): {"parent_code": root_id, "prefix": "91", "reviewed": false}}}),
    );
    let (_, draft) = env.post(Who::Owner, &preview_url, stage_body.clone()).await;
    assert_eq!(items(&draft)[0]["geometry_stage_eligible"], true);
    let endpoint = format!("{module}/route-import/stage-geometry");
    let payload = with(
        &stage_body,
        json!({
            "preview_token": draft["preview_token"],
            "selected_keys": [key],
            "reason": "Đã xác minh nối đúng tuyến cha, còn lỗi hồ sơ nhà",
        }),
    );
    let (status, stale_stage) = env
        .post(
            Who::Owner,
            &endpoint,
            with(&payload, json!({"preview_token": "0".repeat(64)})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{stale_stage}");
    let (status, unknown) = env
        .post(
            Who::Owner,
            &endpoint,
            with(&payload, json!({"selected_keys": ["unknown"]})),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{unknown}");
    let (status, result) = env.post(Who::Owner, &endpoint, payload.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{result}");
    assert!(
        result["staged"] == 1 && result["routes_created"] == 0 && result["buildings_assigned"] == 0,
        "{result}"
    );
    let (_, refreshed) = env.post(Who::Owner, &preview_url, stage_body.clone()).await;
    let (status, repeat) = env
        .post(
            Who::Owner,
            &endpoint,
            with(
                &payload,
                json!({"preview_token": refreshed["preview_token"]}),
            ),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{repeat}");
    assert_eq!(repeat, result);

    let (_, listing) = env
        .get(Who::Owner, &format!("{module}/geometry-reviews"))
        .await;
    let mine: Vec<&Value> = items(&listing)
        .iter()
        .filter(|r| r["route_code"] == legacy.as_str())
        .collect();
    assert_eq!(mine.len(), 1, "{listing}");
    assert_eq!(mine[0]["status"], "pending");
    assert_eq!(
        mine[0]["snapshot"]["survey_evidence"]["address_conflicts"],
        3
    );
    let review_id = mine[0]["id"].as_str().unwrap().to_owned();
    // Staging creates no route and assigns no building; one audit row per stage.
    let code_label = format!("route-tree-import:{legacy}");
    assert_eq!(
        count(&env, "SELECT count(*) FROM house_numbering.routes WHERE organization_id=$1 AND source_label=$2", &[code_label.as_str()]).await,
        0
    );
    let assigned: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM house_numbering.buildings WHERE organization_id=$1 AND route_id IS NOT NULL AND linked_source_id=ANY($2)",
    )
    .bind(env.org)
    .bind(refs.values().copied().collect::<Vec<Uuid>>())
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert_eq!(assigned, 0);
    assert_eq!(
        audit_count(&env, "house_numbering.route.stage_geometry", &review_id).await,
        1
    );

    // Changing the mapped route code cannot bypass the staged source.
    let mut alternate = body.clone();
    alternate["layers"][0]["mapping"]["code"] = json!("ten");
    let (_, alternate_plan) = env.post(Who::Owner, &preview_url, alternate).await;
    assert!(
        has_error(&items(&alternate_plan)[0], "review_stage_overlap"),
        "{alternate_plan}"
    );
    // A different already-catalogued branch is ranked by its full address and distance.
    let branch15 = seed(
        &env,
        "branch15",
        "LINESTRING(25 0,25 50)",
        "LineString",
        json!({"ten": format!("{road} hẻm 15")}),
    )
    .await;
    let alternate_route = create_route(
        &env,
        &module,
        &format!("{road} hẻm 15"),
        branch15,
        "branch15",
        Some(&root_id),
        Some("15"),
    )
    .await;

    // Verify exceptions individually without rewriting source material.
    let addresses = format!("{module}/geometry-reviews/{review_id}/addresses");
    let (status, report) = env.get(Who::Owner, &addresses).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert!(
        report["geometry_current"].as_bool() == Some(true),
        "{report}"
    );
    assert_eq!(
        report["counts"],
        json!({"total": 6, "verified": 0, "pending": 6, "blocked": 0})
    );
    let suggested: i64 = report["suggestion_counts"]
        .as_object()
        .unwrap()
        .values()
        .filter_map(Value::as_i64)
        .sum();
    assert_eq!(suggested, 6);
    let by_feature: HashMap<&str, &Value> = items(&report)
        .iter()
        .map(|i| (i["feature_id"].as_str().unwrap(), i))
        .collect();
    let branch = &by_feature["branch"]["suggestions"];
    assert_eq!(branch["priority"], "strong");
    assert_eq!(branch["candidates"][0]["route_id"], alternate_route["id"]);
    assert_eq!(branch["candidates"][0]["decision"], "other_address");
    assert_eq!(by_feature["missing"]["suggestions"]["priority"], "partial");
    assert_eq!(
        by_feature["missing"]["suggestions"]["candidates"][0]["origin"],
        "staged"
    );
    assert!(items(&report).iter().all(|i| i["suggestions"]["candidates"]
        .as_array()
        .is_some_and(|c| !c.is_empty())));
    assert!(!items(&report).iter().any(|i| i["status"] == "verified"));
    let groups = report["batch_groups"].as_array().unwrap();
    assert!(
        groups.len() == 1 && groups[0]["count"] == 2 && groups[0]["kind"] == "missing_prefix",
        "{report}"
    );
    let group = &groups[0];
    assert!(
        group["verified_prefix"] == "91" && group["verified_road"] == road.as_str(),
        "{group}"
    );

    let member = |item: &Value| {
        json!({
            "building_id": item["building_id"],
            "evidence_token": item["evidence_token"],
            "expected_revision": item["revision"],
        })
    };
    let members: Vec<Value> = group["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(member)
        .collect();
    let batch = json!({
        "key": group["key"],
        "members": members,
        "evidence": "Đối chiếu biên bản thực địa cho hai nhà mẫu",
        "confirmed": true,
    });
    let batch_url = format!("{addresses}/batch");
    let unprocessable = StatusCode::UNPROCESSABLE_ENTITY;
    let (status, _) = env
        .post(
            Who::Owner,
            &batch_url,
            with(&batch, json!({"confirmed": false})),
        )
        .await;
    assert_eq!(status, unprocessable);
    let (status, _) = env
        .post(
            Who::Owner,
            &batch_url,
            with(&batch, json!({"members": [members[0], members[0]]})),
        )
        .await;
    assert_eq!(status, unprocessable);
    let (status, _) = env
        .post(
            Who::Owner,
            &batch_url,
            with(&batch, json!({"key": "0".repeat(64)})),
        )
        .await;
    assert_eq!(status, unprocessable);
    let (status, _) = env
        .post(
            Who::Owner,
            &batch_url,
            with(
                &batch,
                json!({"members": [members[0], member(by_feature["desc"])]}),
            ),
        )
        .await;
    assert_eq!(status, unprocessable);
    let mut stale_member = members[1].clone();
    stale_member["evidence_token"] = json!("0".repeat(64));
    let (status, _) = env
        .post(
            Who::Owner,
            &batch_url,
            with(&batch, json!({"members": [members[0], stale_member]})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (_, current) = env.get(Who::Owner, &addresses).await;
    assert_eq!(current["counts"]["verified"], 0);
    let (status, saved_batch) = env.post(Who::Owner, &batch_url, batch.clone()).await;
    assert_eq!(status, StatusCode::OK, "{saved_batch}");
    assert!(
        saved_batch["verified"] == 2 && saved_batch["buildings_updated"] == 0,
        "{saved_batch}"
    );
    let (status, _) = env.post(Who::Owner, &batch_url, batch.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (_, after) = env.get(Who::Owner, &addresses).await;
    assert!(
        after["counts"]["verified"] == 2 && after["batch_groups"] == json!([]),
        "{after}"
    );
    let (_, pending) = env.post(Who::Owner, &preview_url, body.clone()).await;
    assert!(
        has_error(&items(&pending)[0], "review_address_pending"),
        "{pending}"
    );

    let mut last: Option<(String, Value)> = None;
    for (i, item) in items(&report)
        .iter()
        .filter(|r| r["kind"] != "missing_prefix")
        .enumerate()
    {
        let belongs = matches!(
            item["kind"].as_str(),
            Some("missing_prefix" | "missing_road" | "different_road")
        );
        let decision = json!({
            "evidence_token": item["evidence_token"],
            "expected_revision": item["revision"],
            "decision": if belongs { "belongs" } else { "other_address" },
            "verified_road": road,
            "verified_prefix": if belongs { json!("91") } else { item["alley"].clone() },
            "evidence": "Đối chiếu hồ sơ nghiệm thu thực địa thử nghiệm",
        });
        let url = format!("{addresses}/{}", item["building_id"].as_str().unwrap());
        if i == 0 {
            let (status, _) = env
                .call(
                    Who::Owner,
                    Method::PUT,
                    &url,
                    Some(with(&decision, json!({"evidence_token": "0".repeat(64)}))),
                )
                .await;
            assert_eq!(status, StatusCode::CONFLICT);
            let wrong = with(
                &decision,
                json!({"decision": "belongs", "verified_prefix": "99"}),
            );
            let (status, _) = env.call(Who::Owner, Method::PUT, &url, Some(wrong)).await;
            assert_eq!(status, unprocessable);
        }
        let (status, saved) = env
            .call(Who::Owner, Method::PUT, &url, Some(decision.clone()))
            .await;
        assert_eq!(status, StatusCode::OK, "{saved}");
        // Python also asserted `building_updated is False`; the Rust body is `{id, revision}`
        // and the unchanged-building guarantee is asserted through the DB counts below.
        // DIFF: Rust returns only the review entry id and revision.
        if i == 0 {
            let (status, _) = env
                .call(Who::Owner, Method::PUT, &url, Some(decision.clone()))
                .await;
            assert_eq!(status, StatusCode::CONFLICT);
            let (_, partial) = env.post(Who::Owner, &preview_url, body.clone()).await;
            assert!(
                has_error(&items(&partial)[0], "review_address_pending"),
                "{partial}"
            );
        }
        last = Some((url, decision));
    }
    let (_, verified) = env.get(Who::Owner, &addresses).await;
    assert_eq!(verified["counts"]["verified"], 6);
    let links = format!("{module}/geometry-reviews/{review_id}/verified-links");
    let (_, not_promoted) = env.get(Who::Owner, &links).await;
    assert_eq!(not_promoted["state"], "not_promoted");
    let (status, blocked) = env
        .post(
            Who::Owner,
            &links,
            json!({
                "preview_token": "0".repeat(64),
                "building_ids": [by_feature["missing"]["building_id"]],
                "confirmed": true,
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{blocked}");
    let (_, unchecked) = env.post(Who::Owner, &preview_url, stage_body.clone()).await;
    assert!(
        has_error(&items(&unchecked)[0], "review_required"),
        "{unchecked}"
    );
    let (_, fixed) = env.post(Who::Owner, &preview_url, body.clone()).await;
    assert!(
        items(&fixed)[0]["state"] == "ready"
            && items(&fixed)[0]["geometry_stage_eligible"] == false,
        "{fixed}"
    );
    let (status, promoted) = env
        .post(
            Who::Owner,
            &apply_url,
            with(
                &body,
                json!({"preview_token": fixed["preview_token"], "selected_keys": [key]}),
            ),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{promoted}");
    let (_, listing) = env
        .get(Who::Owner, &format!("{module}/geometry-reviews"))
        .await;
    let mine = items(&listing)
        .iter()
        .find(|r| r["route_code"] == legacy.as_str())
        .expect("review");
    assert!(
        mine["status"] == "promoted" && !mine["promoted_route_id"].is_null(),
        "{mine}"
    );
    let rid = mine["promoted_route_id"].as_str().unwrap().to_owned();
    let (status, _) = env.post(Who::Owner, &endpoint, payload.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (url, decision) = last.expect("at least one decision");
    let (status, _) = env
        .call(Who::Owner, Method::PUT, &url, Some(decision))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, plan) = env.get(Who::Owner, &links).await;
    assert_eq!(status, StatusCode::OK, "{plan}");
    assert!(
        plan["state"] == "current" && plan["route"]["id"] == rid.as_str(),
        "{plan}"
    );
    assert_eq!(
        plan["counts"],
        json!({"ready": 4, "linked": 0, "other_address": 2, "blocked": 0, "stale": 0})
    );
    let ids_with = |plan: &Value, state: &str| -> Vec<Value> {
        items(plan)
            .iter()
            .filter(|r| r["status"] == state)
            .map(|r| r["building_id"].clone())
            .collect()
    };
    let ready = ids_with(&plan, "ready");
    let other = ids_with(&plan, "other_address")[0].clone();
    let req =
        json!({"preview_token": plan["preview_token"], "building_ids": ready, "confirmed": true});
    let (status, _) = env
        .post(Who::Owner, &links, with(&req, json!({"confirmed": false})))
        .await;
    assert_eq!(status, unprocessable);
    let (status, _) = env
        .post(
            Who::Owner,
            &links,
            with(&req, json!({"building_ids": [other]})),
        )
        .await;
    assert_eq!(status, unprocessable);
    let (status, _) = env
        .post(
            Who::Owner,
            &links,
            with(&req, json!({"building_ids": [ready[0], ready[0]]})),
        )
        .await;
    assert_eq!(status, unprocessable);
    let (status, _) = env
        .post(
            Who::Owner,
            &links,
            with(&req, json!({"preview_token": "0".repeat(64)})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    sqlx::query(
        "UPDATE spatial.reference_features SET attributes=jsonb_set(attributes,'{ten_duong}',to_jsonb(CAST($1 AS text))) WHERE source_id=$2",
    )
    .bind(&road_c)
    .bind(refs["road"])
    .execute(&env.admin)
    .await
    .unwrap();
    let (status, _) = env.post(Who::Owner, &links, req.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (_, plan) = env.get(Who::Owner, &links).await;
    assert_eq!(
        plan["counts"],
        json!({"ready": 3, "linked": 0, "other_address": 2, "blocked": 0, "stale": 1})
    );
    let ready = ids_with(&plan, "ready");
    let req =
        json!({"preview_token": plan["preview_token"], "building_ids": ready, "confirmed": true});
    let (status, result) = env.post(Who::Owner, &links, req.clone()).await;
    assert_eq!(status, StatusCode::OK, "{result}");
    assert!(
        result["linked"] == 3 && result["numbers_created"] == 0,
        "{result}"
    );
    let (status, _) = env.post(Who::Owner, &links, req).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (_, remaining) = env.get(Who::Owner, &links).await;
    assert_eq!(
        remaining["counts"],
        json!({"ready": 0, "linked": 3, "other_address": 2, "blocked": 0, "stale": 1})
    );
    let (status, targets) = env
        .get(
            Who::Owner,
            &format!("{module}/numbering-targets?route_id={rid}&include_descendants=false"),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{targets}");
    let mut got: Vec<&str> = items(&targets)
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    let mut want: Vec<&str> = ready.iter().map(|v| v.as_str().unwrap()).collect();
    got.sort_unstable();
    want.sort_unstable();
    assert_eq!(got, want);

    let all_refs = refs.values().copied().collect::<Vec<Uuid>>();
    let linked: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM house_numbering.buildings WHERE organization_id=$1 AND route_id IS NOT NULL AND linked_source_id=ANY($2)",
    )
    .bind(env.org)
    .bind(&all_refs)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert_eq!(linked, 3);
    let building_uuids: Vec<Uuid> = bids.values().map(|b| b.parse().unwrap()).collect();
    let numbers: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM house_numbering.address_numbers WHERE organization_id=$1 AND building_id=ANY($2)",
    )
    .bind(env.org)
    .bind(&building_uuids)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert_eq!(numbers, 0);
    assert_eq!(
        audit_count(
            &env,
            "house_numbering.building.link_verified_address",
            &review_id
        )
        .await,
        3
    );
    let hem: Option<String> = sqlx::query_scalar(
        "SELECT attributes->>'hem' FROM spatial.reference_features WHERE source_id=$1",
    )
    .bind(refs["desc"])
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert_eq!(hem.as_deref(), Some("91/14"));
    assert_eq!(
        audit_count(&env, "house_numbering.building.verify_address", &review_id).await,
        6
    );
    assert_eq!(
        audit_count(
            &env,
            "house_numbering.building.verify_address_batch",
            &review_id
        )
        .await,
        1
    );
}
