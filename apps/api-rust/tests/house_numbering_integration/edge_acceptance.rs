//! Ports of `modules/house_numbering/tests/integration/test_house_numbering_edge_acceptance.py`
//! (HN019 edge acceptance: lifecycle, geometry, concurrency, approval and offline replay).
//! UNVERIFIED: written without execution. The fixture is shared, so rule versions, route
//! names and land-asset codes carry random suffixes and assertions target rows created here.

use std::collections::BTreeSet;

use http::{Method, StatusCode};
use serde_json::{json, Map, Value};
use uuid::Uuid;

use crate::support;
use crate::support::{unique, Env, Who};

type Resp = (StatusCode, Value);

const LAND_MANIFEST: &str = include_str!("../../../../modules/land_asset/manifest.json");

fn ok(resp: Resp, expected: StatusCode) -> Value {
    assert_eq!(resp.0, expected, "{}", resp.1);
    resp.1
}

fn id_of(value: &Value) -> String {
    value["id"].as_str().expect("response id").to_owned()
}

fn uid(text: &str) -> Uuid {
    Uuid::parse_str(text).expect("uuid")
}

fn extent(min_x: i32, min_y: i32, max_x: i32, max_y: i32) -> Value {
    json!({"min_x": min_x, "min_y": min_y, "max_x": max_x, "max_y": max_y, "crs_code": 3857})
}

async fn point(env: &Env, feature: &str, x: i32, y: i32) -> Uuid {
    env.seed_source(
        "Point",
        feature,
        &format!("POINT({x} {y})"),
        extent(x, y, x, y),
    )
    .await
}

async fn post_empty(env: &Env, who: Who, path: &str) -> Resp {
    env.call(who, Method::POST, path, None).await
}

async fn user_id(env: &Env, who: Who) -> Uuid {
    let body = ok(env.get(who, "/api/v1/me").await, StatusCode::OK);
    uid(body["user"]["id"].as_str().expect("user id"))
}

/// Port of `_grant(owner, world, "membership", member_membership_id, role)` for the harness
/// `Who::Member`; returns the grant id.
async fn grant_member(env: &Env, role: &str) -> String {
    let member = user_id(env, Who::Member).await.to_string();
    let members = ok(
        env.get(Who::Owner, &format!("{}/members", env.org_path()))
            .await,
        StatusCode::OK,
    );
    let membership = members
        .as_array()
        .expect("members list")
        .iter()
        .find(|item| item["user_id"].as_str() == Some(member.as_str()))
        .expect("member membership");
    let body = ok(
        env.post(
            Who::Owner,
            &format!("{}/grants", env.org_path()),
            json!({
                "subject_kind": "membership",
                "subject_id": membership["id"],
                "scope_kind": "project",
                "project_id": env.project.to_string(),
                "role": role,
            }),
        )
        .await,
        StatusCode::CREATED,
    );
    id_of(&body)
}

async fn revoke_grant(env: &Env, grant: &str) {
    let (status, body) = post_empty(
        env,
        Who::Owner,
        &format!("{}/grants/{grant}/revoke", env.org_path()),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
}

async fn create_rule(env: &Env, version: &str, authoritative: bool, distance: f64) -> Value {
    ok(
        env.post(
            Who::Owner,
            &format!("{}/rules", env.hn()),
            json!({
                "version": version,
                "status": if authoritative { "authoritative" } else { "draft" },
                "authority_ref": if authoritative { json!(format!("SYNTH-{version}")) } else { Value::Null },
                "left_odd": true,
                "suffix_style": "letters",
                "max_distance_m": distance,
            }),
        )
        .await,
        StatusCode::CREATED,
    )
}

async fn create_route(
    env: &Env,
    name: &str,
    source: Uuid,
    feature: &str,
    parent: Option<&str>,
    prefix: Option<&str>,
) -> Value {
    ok(
        env.post(
            Who::Owner,
            &format!("{}/routes", env.hn()),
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
        .await,
        StatusCode::CREATED,
    )
}

async fn create_building(
    env: &Env,
    route: &str,
    source: Uuid,
    feature: &str,
    parcel_ref: Option<&str>,
) -> Value {
    ok(
        env.post(
            Who::Owner,
            &format!("{}/buildings", env.hn()),
            json!({
                "route_id": route,
                "source_id": source.to_string(),
                "feature_id": feature,
                "parcel_ref": parcel_ref,
                "eligibility": "eligible",
            }),
        )
        .await,
        StatusCode::CREATED,
    )
}

/// Direct `house_numbering.address_numbers` insert, as the Python tests do through the admin engine.
#[allow(clippy::too_many_arguments)]
async fn insert_number(
    env: &Env,
    building: &str,
    route: &str,
    number: &str,
    kind: &str,
    side: &str,
    measure: i32,
    rule: &str,
    actor: Uuid,
) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query(&format!(
        "INSERT INTO house_numbering.address_numbers (
            id,organization_id,project_id,building_id,route_id,number_text,kind,
            side,measure_m,rule_id,revision,created_by_actor_id,updated_by_actor_id,
            created_at,updated_at
         ) VALUES ($1,$2,$3,$4,$5,$6,'{kind}','{side}',{measure},$7,1,$8,$8,now(),now())"
    ))
    .bind(id)
    .bind(env.org)
    .bind(env.project)
    .bind(uid(building))
    .bind(uid(route))
    .bind(number)
    .bind(uid(rule))
    .bind(actor)
    .execute(&env.admin)
    .await
    .unwrap();
    id
}

async fn number_count(env: &Env, buildings: Vec<Uuid>) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM house_numbering.address_numbers
         WHERE organization_id=$1 AND project_id=$2 AND building_id = ANY($3)",
    )
    .bind(env.org)
    .bind(env.project)
    .bind(buildings)
    .fetch_one(&env.admin)
    .await
    .unwrap()
}

async fn inspect(
    env: &Env,
    x: i64,
    y: i64,
    crs: i64,
    route: &str,
    rule: &str,
    existing: Option<&str>,
) -> Resp {
    env.post(
        Who::Owner,
        &format!("{}/inspect", env.hn()),
        json!({"x": x, "y": y, "crs_code": crs, "route_id": route, "rule_id": rule,
               "existing_building_id": existing}),
    )
    .await
}

async fn transition(
    env: &Env,
    proposal: &str,
    revision: i64,
    action: &str,
    comment: Option<&str>,
) -> Resp {
    let mut body = json!({"expected_revision": revision, "action": action});
    if let Some(comment) = comment {
        body["comment"] = json!(comment);
    }
    env.post(
        Who::Owner,
        &format!("{}/proposals/{proposal}/transition", env.hn()),
        body,
    )
    .await
}

async fn create_proposal(env: &Env, scope_route: &str, rule: &str, building: &str) -> Value {
    ok(
        env.post(
            Who::Owner,
            &format!("{}/proposals", env.hn()),
            json!({
                "scope_kind": "route",
                "scope_id": scope_route,
                "rule_id": rule,
                "building_ids": [building],
            }),
        )
        .await,
        StatusCode::CREATED,
    )
}

fn revisions(pairs: &[(&str, i64)]) -> Value {
    Value::Object(
        pairs
            .iter()
            .map(|(id, revision)| ((*id).to_owned(), json!(revision)))
            .collect::<Map<_, _>>(),
    )
}

/// Minimal valid 8x8 white RGB PNG (stored deflate), replacing the Python PIL fixture.
fn png_8x8_white() -> Vec<u8> {
    fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = (data.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let mut crc = crc32fast::Hasher::new();
        crc.update(kind);
        crc.update(data);
        out.extend_from_slice(&crc.finalize().to_be_bytes());
        out
    }
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&8u32.to_be_bytes());
    ihdr.extend_from_slice(&8u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut raw = Vec::new();
    for _ in 0..8 {
        raw.push(0u8);
        raw.extend_from_slice(&[255u8; 24]);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for byte in &raw {
        a = (a + u32::from(*byte)) % 65521;
        b = (b + a) % 65521;
    }
    let len = raw.len() as u16;
    let mut zlib = vec![0x78, 0x01, 0x01];
    zlib.extend_from_slice(&len.to_le_bytes());
    zlib.extend_from_slice(&(!len).to_le_bytes());
    zlib.extend_from_slice(&raw);
    zlib.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend(chunk(b"IHDR", &ihdr));
    png.extend(chunk(b"IDAT", &zlib));
    png.extend(chunk(b"IEND", &[]));
    png
}

/// Port of test_house_numbering_edge_acceptance.py::test_lifecycle_scope_and_land_asset_coexistence
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn lifecycle_scope_and_land_asset_coexistence() {
    let env = support::fixture().await;
    let org = env.org_path();
    let project = env.project_path();
    let editor_grant = grant_member(&env, "editor").await;

    let register = format!("{org}/extensions/official/house_numbering/register");
    let denied_register = env.post(Who::Member, &register, json!({})).await;
    assert_eq!(
        denied_register.0,
        StatusCode::FORBIDDEN,
        "{}",
        denied_register.1
    );

    let manifest = ok(
        env.post(Who::Owner, &register, json!({})).await,
        StatusCode::CREATED,
    );
    let manifest_id = id_of(&manifest);

    let activations = format!("{project}/extensions/activations");
    let denied_activate = env
        .post(
            Who::Member,
            &activations,
            json!({"manifest_id": manifest_id}),
        )
        .await;
    assert_eq!(
        denied_activate.0,
        StatusCode::FORBIDDEN,
        "{}",
        denied_activate.1
    );

    // DIFF: the shared fixture may already have the module active, so 409 is also accepted.
    let (status, body) = env
        .post(
            Who::Owner,
            &activations,
            json!({"manifest_id": manifest_id}),
        )
        .await;
    assert!(
        status == StatusCode::CREATED || status == StatusCode::CONFLICT,
        "{status} {body}"
    );

    let denied_disable = post_empty(
        &env,
        Who::Member,
        &format!("{project}/extensions/house_numbering/disable"),
    )
    .await;
    assert_eq!(
        denied_disable.0,
        StatusCode::FORBIDDEN,
        "{}",
        denied_disable.1
    );

    let module = env.hn();
    let outsider = env.get(Who::Outsider, &format!("{module}/routes")).await;
    assert!(
        outsider.0 == StatusCode::FORBIDDEN || outsider.0 == StatusCode::NOT_FOUND,
        "{} {}",
        outsider.0,
        outsider.1
    );

    // Sibling project in the same organization: the module is not active there.
    let current = ok(env.get(Who::Owner, &project).await, StatusCode::OK);
    let mut sibling_body = json!({
        "name": "HN sibling",
        "slug": format!("hn-sibling-{}", &Uuid::new_v4().simple().to_string()[..12]),
    });
    if let Some(workspace) = current["workspace_id"].as_str() {
        sibling_body["workspace_id"] = json!(workspace);
    }
    let sibling = ok(
        env.post(Who::Owner, &format!("{org}/projects"), sibling_body)
            .await,
        StatusCode::CREATED,
    );
    let sibling_module = format!("{org}/projects/{}/modules/house-numbering", id_of(&sibling));
    let sibling_routes = env
        .get(Who::Owner, &format!("{sibling_module}/routes"))
        .await;
    assert_eq!(
        sibling_routes.0,
        StatusCode::NOT_FOUND,
        "{}",
        sibling_routes.1
    );

    // Land-asset coexistence.
    let land: Value = serde_json::from_str(LAND_MANIFEST).unwrap();
    let (status, body) = env
        .post(
            Who::Owner,
            &format!("{org}/extensions/manifests"),
            land.clone(),
        )
        .await;
    let land_id = if status == StatusCode::CREATED {
        id_of(&body)
    } else {
        // DIFF: the shared fixture may already hold land_asset 1.0.0 from another test; reuse it.
        let listed = ok(
            env.get(Who::Owner, &format!("{org}/extensions/manifests"))
                .await,
            StatusCode::OK,
        );
        let found = listed["items"].as_array().unwrap().iter().find(|item| {
            item["extension_key"] == land["extension_key"] && item["version"] == land["version"]
        });
        id_of(found.unwrap_or_else(|| panic!("land manifest register failed: {status} {body}")))
    };
    let (status, body) = env
        .post(Who::Owner, &activations, json!({"manifest_id": land_id}))
        .await;
    assert!(
        status == StatusCode::CREATED || status == StatusCode::CONFLICT,
        "{status} {body}"
    );

    let asset_code = unique("HN019-LAND");
    ok(
        env.post(
            Who::Owner,
            &format!("{project}/extensions/land_asset/records"),
            json!({"entity_name": "asset_inspection", "payload": {
                "asset_code": asset_code,
                "land_use_code": "ODT",
                "area_m2": 123.5,
                "condition_score": 5,
                "inspector_note": "Synthetic coexistence",
            }}),
        )
        .await,
        StatusCode::CREATED,
    );

    let rule = create_rule(&env, &unique("COEXIST-019"), true, 5.0).await;
    assert_eq!(rule["status"], "authoritative");
    let records = ok(
        env.get(
            Who::Owner,
            &format!("{project}/extensions/land_asset/records"),
        )
        .await,
        StatusCode::OK,
    );
    // DIFF: any item, not items[0]; the shared fixture holds other land records.
    assert!(records["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["payload"]["asset_code"] == json!(asset_code)));

    revoke_grant(&env, &editor_grant).await;
}

/// Port of test_house_numbering_edge_acceptance.py::test_geometry_preview_and_proposal_guards
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn geometry_preview_and_proposal_guards() {
    let env = support::fixture().await;
    env.activate_house_numbering().await;
    let module = env.hn();
    let owner = user_id(&env, Who::Owner).await;
    let straight = env
        .seed_source(
            "LineString",
            "straight",
            "LINESTRING(0 0,100 0)",
            extent(0, 0, 100, 0),
        )
        .await;
    let bend = env
        .seed_source(
            "LineString",
            "bend",
            "LINESTRING(0 0,10 0,10 10)",
            extent(0, 0, 10, 10),
        )
        .await;
    let p1 = point(&env, "p1", 20, -1).await;
    let p2 = point(&env, "p2", 40, -1).await;

    let draft_rule = create_rule(&env, &unique("DRAFT-EDGE-019"), false, 5.0).await;
    let auth_rule = create_rule(&env, &unique("AUTH-EDGE-019"), true, 5.0).await;
    let (draft_rule_id, auth_rule_id) = (id_of(&draft_rule), id_of(&auth_rule));

    let parent = create_route(&env, &unique("Parent"), straight, "straight", None, None).await;
    let alley = create_route(
        &env,
        &unique("Nested alley"),
        straight,
        "straight",
        Some(&id_of(&parent)),
        Some("155/3"),
    )
    .await;
    let alley_id = id_of(&alley);
    let bend_route = create_route(&env, &unique("Bend"), bend, "bend", None, None).await;
    let b1 = create_building(&env, &alley_id, p1, "p1", Some("EDGE-PARCEL-1")).await;
    let b2 = create_building(&env, &alley_id, p2, "p2", None).await;
    let (b1_id, b2_id) = (id_of(&b1), id_of(&b2));

    sqlx::query(
        "INSERT INTO house_numbering.evidence (
            id,organization_id,project_id,building_id,route_id,origin,
            raw_number,source_reference,evidence_date,confidence,
            private_ref,created_by_actor_id,created_at
         ) VALUES ($1,$2,$3,$4,$5,'certificate','155/3/2','EDGE-CERT-1',NULL,'authoritative',
                   NULL,$6,now())",
    )
    .bind(Uuid::new_v4())
    .bind(env.org)
    .bind(env.project)
    .bind(uid(&b1_id))
    .bind(uid(&alley_id))
    .bind(owner)
    .execute(&env.admin)
    .await
    .unwrap();

    let contextual = ok(
        inspect(&env, 20, -1, 3857, &alley_id, &auth_rule_id, Some(&b1_id)).await,
        StatusCode::OK,
    );
    assert_eq!(
        contextual["context"]["building"]["parcel_ref"],
        "EDGE-PARCEL-1"
    );
    assert_eq!(
        contextual["context"]["evidence"][0]["origin"],
        "certificate"
    );
    assert_eq!(
        contextual["context"]["evidence"][0]["raw_number"],
        "155/3/2"
    );

    let on_route = ok(
        inspect(&env, 20, 0, 3857, &alley_id, &auth_rule_id, None).await,
        StatusCode::OK,
    );
    assert_eq!(on_route["suggestion"]["reason"], "ambiguous_route_side");

    let tie = ok(
        inspect(&env, 9, 1, 3857, &id_of(&bend_route), &auth_rule_id, None).await,
        StatusCode::OK,
    );
    assert_eq!(tie["suggestion"]["reason"], "ambiguous_route_side");

    let far = ok(
        inspect(&env, 20, -10, 3857, &alley_id, &auth_rule_id, None).await,
        StatusCode::OK,
    );
    assert_eq!(
        far["suggestion"],
        json!({
            "number": null,
            "reason": "outside_route_distance",
            "rule_version": auth_rule["version"],
        })
    );
    let bad_crs = inspect(&env, 20, -1, 0, &alley_id, &auth_rule_id, None).await;
    assert_eq!(bad_crs.0, StatusCode::UNPROCESSABLE_ENTITY, "{}", bad_crs.1);

    let preview_body = |operation: Uuid| json!({"building_ids": [b1_id], "rule_id": draft_rule_id, "operation_id": operation.to_string()});
    let draft_preview = ok(
        env.post(
            Who::Owner,
            &format!("{module}/previews"),
            preview_body(Uuid::new_v4()),
        )
        .await,
        StatusCode::CREATED,
    );
    assert!(draft_preview["candidate_changes"][0]["number"]
        .as_str()
        .unwrap()
        .starts_with("155/3/"));

    ok(
        env.patch(
            Who::Owner,
            &format!("{module}/buildings/{b1_id}/eligibility"),
            json!({"expected_revision": 1, "eligibility": "eligible", "reason": null}),
        )
        .await,
        StatusCode::OK,
    );
    let stale_apply = post_empty(
        &env,
        Who::Owner,
        &format!("{module}/previews/{}/apply", id_of(&draft_preview)),
    )
    .await;
    assert_eq!(stale_apply.0, StatusCode::CONFLICT, "{}", stale_apply.1);
    assert_eq!(number_count(&env, vec![uid(&b1_id)]).await, 0);

    let preview = ok(
        env.post(
            Who::Owner,
            &format!("{module}/previews"),
            preview_body(Uuid::new_v4()),
        )
        .await,
        StatusCode::CREATED,
    );
    let apply_path = format!("{module}/previews/{}/apply", id_of(&preview));
    let first_apply = ok(
        post_empty(&env, Who::Owner, &apply_path).await,
        StatusCode::OK,
    );
    let second_apply = ok(
        post_empty(&env, Who::Owner, &apply_path).await,
        StatusCode::OK,
    );
    assert_eq!(
        first_apply["items"][0]["id"],
        second_apply["items"][0]["id"]
    );

    // Draft-rule proposal: approval is impossible, rejection needs a reason.
    let draft_proposal = create_proposal(&env, &alley_id, &draft_rule_id, &b1_id).await;
    let draft_pid = id_of(&draft_proposal["proposal"]);
    ok(
        transition(&env, &draft_pid, 1, "submit", None).await,
        StatusCode::OK,
    );
    let approve_draft = transition(&env, &draft_pid, 2, "approve", None).await;
    assert_eq!(approve_draft.0, StatusCode::CONFLICT, "{}", approve_draft.1);
    let no_reason = transition(&env, &draft_pid, 2, "reject", None).await;
    assert_eq!(
        no_reason.0,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        no_reason.1
    );
    let rejected = ok(
        transition(
            &env,
            &draft_pid,
            2,
            "reject",
            Some("Synthetic correction required"),
        )
        .await,
        StatusCode::OK,
    );
    assert_eq!(rejected["status"], "draft");

    // Withdrawal needs a reason.
    let withdrawal = create_proposal(&env, &alley_id, &auth_rule_id, &b1_id).await;
    let withdrawal_id = id_of(&withdrawal["proposal"]);
    ok(
        transition(&env, &withdrawal_id, 1, "submit", None).await,
        StatusCode::OK,
    );
    let missing_reason = transition(&env, &withdrawal_id, 2, "withdraw", None).await;
    assert_eq!(
        missing_reason.0,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        missing_reason.1
    );
    let withdrawn = ok(
        transition(
            &env,
            &withdrawal_id,
            2,
            "withdraw",
            Some("Synthetic owner withdrawal"),
        )
        .await,
        StatusCode::OK,
    );
    assert_eq!(withdrawn["status"], "draft");

    // Authoritative proposal: stale revision rejected, then approved.
    let authoritative = create_proposal(&env, &alley_id, &auth_rule_id, &b1_id).await;
    let pid = id_of(&authoritative["proposal"]);
    ok(
        transition(&env, &pid, 1, "submit", None).await,
        StatusCode::OK,
    );
    let stale = transition(&env, &pid, 1, "approve", None).await;
    assert_eq!(stale.0, StatusCode::CONFLICT, "{}", stale.1);
    ok(
        transition(&env, &pid, 2, "approve", None).await,
        StatusCode::OK,
    );

    let direction_locked = env
        .call(
            Who::Owner,
            Method::PUT,
            &format!("{module}/routes/{alley_id}"),
            Some(json!({
                "expected_revision": 1,
                "name": alley["name"],
                "direction_state": "reverse",
                "status": "confirmed",
            })),
        )
        .await;
    assert_eq!(
        direction_locked.0,
        StatusCode::CONFLICT,
        "{}",
        direction_locked.1
    );
    let route_delete = env
        .call(
            Who::Owner,
            Method::DELETE,
            &format!("{module}/routes/{alley_id}"),
            None,
        )
        .await;
    assert_eq!(route_delete.0, StatusCode::CONFLICT, "{}", route_delete.1);

    // A duplicate may exist while proposed, but must fail before becoming official.
    let duplicate_number = first_apply["items"][0]["number_text"]
        .as_str()
        .unwrap()
        .to_owned();
    insert_number(
        &env,
        &b2_id,
        &alley_id,
        &duplicate_number,
        "proposed",
        "right",
        40,
        &auth_rule_id,
        owner,
    )
    .await;
    let duplicate_proposal = create_proposal(&env, &alley_id, &auth_rule_id, &b2_id).await;
    let duplicate_submit = transition(
        &env,
        &id_of(&duplicate_proposal["proposal"]),
        1,
        "submit",
        None,
    )
    .await;
    assert_eq!(
        duplicate_submit.0,
        StatusCode::CONFLICT,
        "{}",
        duplicate_submit.1
    );
}

/// Port of test_house_numbering_edge_acceptance.py::test_offline_batch_of_50_replays_and_conflicts
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn offline_batch_of_50_replays_and_conflicts() {
    let env = support::fixture().await;
    env.activate_house_numbering().await;
    let module = env.hn();
    let png = png_8x8_white();
    let photo = ok(
        env.multipart(
            Who::Owner,
            &format!("{module}/survey/photos"),
            &[],
            ("offline.png", "image/png", &png[..]),
        )
        .await,
        StatusCode::CREATED,
    );
    let photo_id = id_of(&photo);
    let operations: Vec<Value> = (0..50)
        .map(|index| {
            json!({
                "client_uuid": Uuid::new_v4().to_string(),
                "condition": if index % 2 == 0 { "house" } else { "vacant" },
                "photo_artifact_ids": [photo_id],
            })
        })
        .collect();
    let sync = format!("{module}/survey/sync");

    let first = ok(
        env.post(Who::Owner, &sync, json!({"operations": operations}))
            .await,
        StatusCode::OK,
    );
    assert_eq!(first["applied"].as_array().unwrap().len(), 50);
    assert_eq!(first["conflicts"], json!([]));

    let replay = ok(
        env.post(Who::Owner, &sync, json!({"operations": operations}))
            .await,
        StatusCode::OK,
    );
    assert_eq!(replay["replayed"].as_array().unwrap().len(), 50);
    assert_eq!(replay["applied"], json!([]));

    let mut changed = operations[0].clone();
    changed["condition"] = json!("other");
    let conflict = ok(
        env.post(Who::Owner, &sync, json!({"operations": [changed]}))
            .await,
        StatusCode::OK,
    );
    assert_eq!(
        conflict["conflicts"],
        json!([{
            "client_uuid": operations[0]["client_uuid"],
            "code": "CLIENT_UUID_PAYLOAD_CONFLICT",
        }])
    );
}

/// Port of test_house_numbering_edge_acceptance.py::test_gps_quality_and_delegated_submission
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn gps_quality_and_delegated_submission() {
    let env = support::fixture().await;
    env.activate_house_numbering().await;
    let module = env.hn();
    let point_source = point(&env, "gps-house", 20, -1).await;
    let line_source = env
        .seed_source(
            "LineString",
            "gps-route",
            "LINESTRING(0 0,100 0)",
            extent(0, 0, 100, 0),
        )
        .await;
    let owner_id = user_id(&env, Who::Owner).await;
    let member_id = user_id(&env, Who::Member).await;
    let editor_grant = grant_member(&env, "editor").await;

    let route = create_route(
        &env,
        &unique("GPS route"),
        line_source,
        "gps-route",
        None,
        None,
    )
    .await;
    let building = create_building(&env, &id_of(&route), point_source, "gps-house", None).await;
    let sync = format!("{module}/survey/sync");

    let client_uuid = Uuid::new_v4().to_string();
    let delegated = json!({
        "client_uuid": client_uuid,
        "building_id": building["id"],
        "x": 50,
        "y": -1,
        "crs_code": 3857,
        "gps_accuracy_m": 5,
        "recorded_by_actor_id": member_id.to_string(),
        "condition": "house",
        "photo_artifact_ids": [],
    });
    let synced = ok(
        env.post(Who::Owner, &sync, json!({"operations": [delegated]}))
            .await,
        StatusCode::OK,
    );
    assert_eq!(synced["applied"].as_array().unwrap().len(), 1);
    assert_eq!(synced["warnings"][0]["code"], "GPS_DEVIATION");
    assert_eq!(synced["warnings"][0]["accuracy_m"].as_f64(), Some(5.0));
    assert!(synced["warnings"][0]["deviation_m"].as_f64().unwrap() > 20.0);

    let survey_id = uid(synced["applied"][0].as_str().unwrap());
    let survey: (Uuid, Uuid, i32, f64, f64, Value, String) = sqlx::query_as(
        "SELECT recorded_by_actor_id, submitted_by_actor_id, crs_code::int4,
                gps_accuracy_m::float8, gps_deviation_m::float8, warnings,
                payload_fingerprint::text
         FROM house_numbering.surveys
         WHERE organization_id=$1 AND project_id=$2 AND id=$3",
    )
    .bind(env.org)
    .bind(env.project)
    .bind(survey_id)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert_eq!(survey.0, member_id);
    assert_eq!(survey.1, owner_id);
    assert_eq!(survey.2, 3857);
    assert_eq!(survey.3, 5.0);
    assert!(survey.4 > 20.0);
    assert_eq!(survey.5[0]["code"], "GPS_DEVIATION");
    assert_eq!(survey.6.len(), 64);

    // Replay remains idempotent even if Core geometry changes after the original sync.
    sqlx::query(
        "UPDATE spatial.reference_features
         SET geometry=ST_GeomFromText('POINT(80 -1)',3857)
         WHERE organization_id=$1 AND project_id=$2
           AND source_id=$3 AND feature_id='gps-house'",
    )
    .bind(env.org)
    .bind(env.project)
    .bind(point_source)
    .execute(&env.admin)
    .await
    .unwrap();
    let replay = ok(
        env.post(Who::Owner, &sync, json!({"operations": [delegated]}))
            .await,
        StatusCode::OK,
    );
    assert_eq!(replay["replayed"], json!([survey_id.to_string()]));
    assert_eq!(replay["applied"], json!([]));

    let missing_accuracy = json!({
        "client_uuid": Uuid::new_v4().to_string(),
        "building_id": building["id"],
        "x": 80,
        "y": -1,
        "crs_code": 3857,
        "condition": "other",
        "photo_artifact_ids": [],
    });
    let warned = ok(
        env.post(Who::Owner, &sync, json!({"operations": [missing_accuracy]}))
            .await,
        StatusCode::OK,
    );
    assert_eq!(warned["warnings"][0]["code"], "GPS_ACCURACY_MISSING");

    let invalid_delegate = json!({
        "client_uuid": Uuid::new_v4().to_string(),
        "condition": "other",
        "recorded_by_actor_id": Uuid::new_v4().to_string(),
        "photo_artifact_ids": [],
    });
    let invalid = env
        .post(Who::Owner, &sync, json!({"operations": [invalid_delegate]}))
        .await;
    assert_eq!(invalid.0, StatusCode::UNPROCESSABLE_ENTITY, "{}", invalid.1);

    let editor_delegate = json!({
        "client_uuid": Uuid::new_v4().to_string(),
        "condition": "other",
        "recorded_by_actor_id": owner_id.to_string(),
        "photo_artifact_ids": [],
    });
    let denied = env
        .post(Who::Member, &sync, json!({"operations": [editor_delegate]}))
        .await;
    assert_eq!(denied.0, StatusCode::FORBIDDEN, "{}", denied.1);

    revoke_grant(&env, &editor_grant).await;
}

/// Port of test_house_numbering_edge_acceptance.py::test_plaque_split_merge_history_and_role_revocation
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn plaque_split_merge_history_and_role_revocation() {
    let env = support::fixture().await;
    env.activate_house_numbering().await;
    let module = env.hn();
    let owner_id = user_id(&env, Who::Owner).await;
    let route_source = env
        .seed_source(
            "LineString",
            "lineage-route",
            "LINESTRING(0 0,200 0)",
            extent(0, 0, 200, 0),
        )
        .await;
    let original_source = point(&env, "original", 20, -3).await;
    let split_a_source = point(&env, "split-a", 22, -3).await;
    let split_b_source = point(&env, "split-b", 28, -3).await;
    let merged_source = point(&env, "merged", 25, -3).await;

    let rule = create_rule(&env, &unique("LINEAGE-019"), true, 50.0).await;
    let route = create_route(
        &env,
        &unique("Lineage route"),
        route_source,
        "lineage-route",
        None,
        None,
    )
    .await;
    let route_id = id_of(&route);
    let original = id_of(
        &create_building(
            &env,
            &route_id,
            original_source,
            "original",
            Some("ORIGINAL"),
        )
        .await,
    );
    let split_a =
        id_of(&create_building(&env, &route_id, split_a_source, "split-a", Some("SPLIT-A")).await);
    let split_b =
        id_of(&create_building(&env, &route_id, split_b_source, "split-b", Some("SPLIT-B")).await);
    let merged =
        id_of(&create_building(&env, &route_id, merged_source, "merged", Some("MERGED")).await);

    let approved_number_id = insert_number(
        &env,
        &original,
        &route_id,
        "20",
        "approved",
        "right",
        20,
        &id_of(&rule),
        owner_id,
    )
    .await;

    let installed = ok(
        env.patch(
            Who::Owner,
            &format!("{module}/buildings/{original}/plaque"),
            json!({"expected_revision": 1, "status": "installed"}),
        )
        .await,
        StatusCode::OK,
    );
    assert_eq!(installed["plaque_status"], "installed");
    assert_eq!(installed["revision"], 2);

    let denied_without_number = env
        .patch(
            Who::Owner,
            &format!("{module}/buildings/{split_a}/plaque"),
            json!({"expected_revision": 1, "status": "installed"}),
        )
        .await;
    assert_eq!(
        denied_without_number.0,
        StatusCode::CONFLICT,
        "{}",
        denied_without_number.1
    );

    let lineage = format!("{module}/buildings/lineage");
    let split_payload = json!({
        "relation_kind": "split",
        "operation_id": Uuid::new_v4().to_string(),
        "predecessor_building_ids": [original],
        "successor_building_ids": [split_a, split_b],
        "expected_revisions": revisions(&[(&original, 2), (&split_a, 1), (&split_b, 1)]),
    });
    let split = ok(
        env.post(Who::Owner, &lineage, split_payload.clone()).await,
        StatusCode::CREATED,
    );
    assert_eq!(split["items"].as_array().unwrap().len(), 2);

    let replay = ok(
        env.post(Who::Owner, &lineage, split_payload.clone()).await,
        StatusCode::CREATED,
    );
    let ids = |body: &Value| -> BTreeSet<String> {
        body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(id_of)
            .collect()
    };
    assert_eq!(ids(&replay), ids(&split));

    let mut conflict_payload = split_payload.clone();
    conflict_payload["successor_building_ids"] = json!([split_a, merged]);
    conflict_payload["expected_revisions"] =
        revisions(&[(&original, 2), (&split_a, 1), (&merged, 1)]);
    let operation_conflict = env.post(Who::Owner, &lineage, conflict_payload).await;
    assert_eq!(
        operation_conflict.0,
        StatusCode::CONFLICT,
        "{}",
        operation_conflict.1
    );

    let merge = ok(
        env.post(
            Who::Owner,
            &lineage,
            json!({
                "relation_kind": "merge",
                "operation_id": Uuid::new_v4().to_string(),
                "predecessor_building_ids": [split_a, split_b],
                "successor_building_ids": [merged],
                "expected_revisions": revisions(&[(&split_a, 1), (&split_b, 1), (&merged, 1)]),
            }),
        )
        .await,
        StatusCode::CREATED,
    );
    assert_eq!(merge["items"].as_array().unwrap().len(), 2);

    let history = ok(
        env.get(Who::Owner, &format!("{module}/buildings/{merged}/lineage"))
            .await,
        StatusCode::OK,
    );
    let kinds: BTreeSet<&str> = history["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["relation_kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, BTreeSet::from(["merge"]));

    let (state, plaque): (String, String) = sqlx::query_as(
        "SELECT state::text, plaque_status::text FROM house_numbering.buildings
         WHERE organization_id=$1 AND project_id=$2 AND id=$3",
    )
    .bind(env.org)
    .bind(env.project)
    .bind(uid(&original))
    .fetch_one(&env.admin)
    .await
    .unwrap();
    let (kind, live, number_text): (String, bool, String) = sqlx::query_as(
        "SELECT kind::text, retired_at IS NULL, number_text FROM house_numbering.address_numbers
         WHERE organization_id=$1 AND project_id=$2 AND id=$3",
    )
    .bind(env.org)
    .bind(env.project)
    .bind(approved_number_id)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    let successor_numbers =
        number_count(&env, vec![uid(&split_a), uid(&split_b), uid(&merged)]).await;
    assert_eq!(state, "removed");
    assert_eq!(plaque, "removed");
    assert_eq!(kind, "approved");
    assert!(live, "approved number must not be retired");
    assert_eq!(number_text, "20");
    assert_eq!(successor_numbers, 0);

    // Role revocation: a manager grant lets the member change plaques; revoking removes it.
    let manager_grant = grant_member(&env, "manager").await;
    let manager_update = ok(
        env.patch(
            Who::Member,
            &format!("{module}/buildings/{merged}/plaque"),
            json!({"expected_revision": 1, "status": "planned"}),
        )
        .await,
        StatusCode::OK,
    );
    assert_eq!(manager_update["revision"], 2);

    revoke_grant(&env, &manager_grant).await;
    let after_revoke = env
        .patch(
            Who::Member,
            &format!("{module}/buildings/{merged}/plaque"),
            json!({"expected_revision": 2, "status": "not_planned"}),
        )
        .await;
    assert!(
        after_revoke.0 == StatusCode::FORBIDDEN || after_revoke.0 == StatusCode::NOT_FOUND,
        "{} {}",
        after_revoke.0,
        after_revoke.1
    );
}

/// Port of test_house_numbering_edge_acceptance.py::test_registry_crud_revision_dependency_and_audit
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn registry_crud_revision_dependency_and_audit() {
    let env = support::fixture().await;
    env.activate_house_numbering().await;
    let module = env.hn();
    let owner_id = user_id(&env, Who::Owner).await;
    let line_source = env
        .seed_source(
            "LineString",
            "crud-route",
            "LINESTRING(0 0,100 0)",
            extent(0, 0, 100, 0),
        )
        .await;
    let point_a = point(&env, "crud-a", 10, -2).await;
    let point_b = point(&env, "crud-b", 12, -2).await;

    let area_update = |id: &str, body: Value| {
        let path = format!("{module}/areas/{id}");
        let env = &env;
        async move { env.call(Who::Owner, Method::PUT, &path, Some(body)).await }
    };
    let delete = |path: String, revision: i64| {
        let env = &env;
        async move {
            env.call(
                Who::Owner,
                Method::DELETE,
                &format!("{path}?expected_revision={revision}"),
                None,
            )
            .await
        }
    };

    let root = ok(
        env.post(
            Who::Owner,
            &format!("{module}/areas"),
            json!({"name": "Root", "kind": "current"}),
        )
        .await,
        StatusCode::CREATED,
    );
    let root_id = id_of(&root);
    let root_revision = root["revision"].as_i64().unwrap();
    let child = ok(
        env.post(
            Who::Owner,
            &format!("{module}/areas"),
            json!({"name": "Child", "kind": "historic", "parent_id": root_id}),
        )
        .await,
        StatusCode::CREATED,
    );
    let child_id = id_of(&child);
    let child_revision = child["revision"].as_i64().unwrap();

    let cycle = area_update(
        &root_id,
        json!({"expected_revision": root_revision, "name": "Root", "kind": "current",
               "parent_id": child_id, "source_id": null, "feature_id": null}),
    )
    .await;
    assert_eq!(cycle.0, StatusCode::CONFLICT, "{}", cycle.1);
    let blocked_delete = delete(format!("{module}/areas/{root_id}"), root_revision).await;
    assert_eq!(
        blocked_delete.0,
        StatusCode::CONFLICT,
        "{}",
        blocked_delete.1
    );

    let renamed = ok(
        area_update(
            &child_id,
            json!({"expected_revision": child_revision, "name": "Child renamed", "kind": "historic",
                   "parent_id": root_id, "source_id": null, "feature_id": null}),
        )
        .await,
        StatusCode::OK,
    );
    assert_eq!(renamed["revision"], 2);
    let stale_area = area_update(
        &child_id,
        json!({"expected_revision": 1, "name": "stale", "kind": "historic",
               "parent_id": root_id, "source_id": null, "feature_id": null}),
    )
    .await;
    assert_eq!(stale_area.0, StatusCode::CONFLICT, "{}", stale_area.1);
    let deleted_child = delete(format!("{module}/areas/{child_id}"), 2).await;
    assert_eq!(
        deleted_child.0,
        StatusCode::NO_CONTENT,
        "{}",
        deleted_child.1
    );

    let route = create_route(
        &env,
        &unique("CRUD route"),
        line_source,
        "crud-route",
        None,
        None,
    )
    .await;
    let route_id = id_of(&route);
    let building = create_building(&env, &route_id, point_a, "crud-a", Some("PARCEL-A")).await;
    let building_id = id_of(&building);
    let building_path = format!("{module}/buildings/{building_id}");
    let building_update = |revision: i64, parcel: &str, source: Uuid, feature: &str| {
        let body = json!({
            "expected_revision": revision,
            "route_id": route_id,
            "area_id": root_id,
            "parcel_ref": parcel,
            "source_id": source.to_string(),
            "feature_id": feature,
        });
        let path = building_path.clone();
        let env = &env;
        async move { env.call(Who::Owner, Method::PUT, &path, Some(body)).await }
    };
    let updated = ok(
        building_update(1, "PARCEL-B", point_b, "crud-b").await,
        StatusCode::OK,
    );
    assert_eq!(updated["revision"], 2);
    assert_eq!(updated["parcel_ref"], "PARCEL-B");
    assert_eq!(updated["linked_feature_id"], "crud-b");
    let stale_building = building_update(1, "stale", point_a, "crud-a").await;
    assert_eq!(
        stale_building.0,
        StatusCode::CONFLICT,
        "{}",
        stale_building.1
    );

    let area_with_building = delete(format!("{module}/areas/{root_id}"), root_revision).await;
    assert_eq!(
        area_with_building.0,
        StatusCode::CONFLICT,
        "{}",
        area_with_building.1
    );
    let retired = delete(building_path.clone(), 2).await;
    assert_eq!(retired.0, StatusCode::NO_CONTENT, "{}", retired.1);
    let root_deleted = delete(format!("{module}/areas/{root_id}"), root_revision).await;
    assert_eq!(root_deleted.0, StatusCode::CONFLICT, "{}", root_deleted.1);

    let protected =
        id_of(&create_building(&env, &route_id, point_a, "crud-a", Some("OFFICIAL")).await);
    let rule = create_rule(&env, &unique("CRUD-OFFICIAL-019"), true, 5.0).await;
    insert_number(
        &env,
        &protected,
        &route_id,
        "88",
        "approved",
        "right",
        10,
        &id_of(&rule),
        owner_id,
    )
    .await;
    let protected_delete = delete(format!("{module}/buildings/{protected}"), 1).await;
    assert_eq!(
        protected_delete.0,
        StatusCode::CONFLICT,
        "{}",
        protected_delete.1
    );

    let actions: BTreeSet<String> = sqlx::query_scalar::<_, String>(
        "SELECT action FROM audit.audit_events
         WHERE organization_id=$1 AND resource_id = ANY($2)
           AND action IN (
             'house_numbering.area.update', 'house_numbering.area.delete',
             'house_numbering.building.update', 'house_numbering.building.retire')",
    )
    .bind(env.org)
    .bind(vec![uid(&child_id), uid(&building_id)])
    .fetch_all(&env.admin)
    .await
    .unwrap()
    .into_iter()
    .collect();
    assert_eq!(
        actions,
        [
            "house_numbering.area.update",
            "house_numbering.area.delete",
            "house_numbering.building.update",
            "house_numbering.building.retire",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect::<BTreeSet<_>>()
    );
}
