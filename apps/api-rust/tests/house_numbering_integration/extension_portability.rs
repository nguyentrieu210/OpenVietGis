//! Port of tests/modules/test_extension_portability.py (R014 independent module histories and
//! copies). UNVERIFIED: written without execution.
//!
//! The Python tests seed fresh two-organization "worlds" in the database. The harness has one
//! org/project, so each test works in a FRESH PROJECT of the fixture org (created through the
//! Rust API by the Owner session; fresh state keeps exact history/emptiness assertions valid on
//! the shared fixture). Where Python needs a second organization, the Outsider session creates its
//! own organization and project through the Rust API and acts as that world's owner. The Python
//! `_grant`/`seed_access_world` helpers become `POST /grants` plus SQL lookups of the cookie owners.

use crate::support::{self, unique, Env, Who};
use axum::body::Body;
use http::{Method, Request, StatusCode};
use ovg_storage::extensions::bundle_digest;
use serde_json::{json, Value};
use tower::ServiceExt;
use uuid::Uuid;

/// An organization + project pair addressed through `/api/v1`.
pub(crate) struct World {
    pub org: String,
    pub org_id: Uuid,
    pub project: String,
    pub project_id: Uuid,
}

/// `modules/<name>/manifest.json` (Python `manifest()`).
pub(crate) fn manifest(name: &str) -> Value {
    let path = format!(
        "{}/../../modules/{name}/manifest.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
    serde_json::from_str(&text).unwrap()
}

fn cookie(who: Who) -> String {
    let name = match who {
        Who::Owner => "OWNER",
        Who::Member => "MEMBER",
        Who::Outsider => "OUTSIDER",
    };
    std::env::var(format!("OVG_HN_TEST_{name}_COOKIE"))
        .expect("cookie variable required (see support.rs)")
}

/// User id behind a fixture cookie (`ovg_session=ovgs_<session uuid>.<secret>`).
pub(crate) async fn user_id(env: &Env, who: Who) -> Uuid {
    let value = cookie(who);
    let token = value
        .split("ovgs_")
        .nth(1)
        .unwrap_or_else(|| panic!("{who:?} cookie is not an ovgs_ session token"));
    let session: Uuid = token
        .split('.')
        .next()
        .unwrap()
        .parse()
        .expect("session id");
    sqlx::query_scalar::<_, Uuid>("SELECT user_id FROM identity.web_sessions WHERE id = $1")
        .bind(session)
        .fetch_one(&env.admin)
        .await
        .unwrap()
}

pub(crate) async fn membership_id(env: &Env, user: Uuid) -> Uuid {
    sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM org.organization_memberships WHERE organization_id = $1 AND user_id = $2",
    )
    .bind(env.org)
    .bind(user)
    .fetch_one(&env.admin)
    .await
    .unwrap()
}

async fn create_project(env: &Env, who: Who, org: &str, org_id: Uuid) -> World {
    let (status, project) = env
        .post(
            who,
            &format!("{org}/projects"),
            json!({"name": unique("Portability"), "slug": unique("p")}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{project}");
    let project_id: Uuid = project["id"].as_str().unwrap().parse().unwrap();
    World {
        org: org.to_owned(),
        org_id,
        project: format!("{org}/projects/{project_id}"),
        project_id,
    }
}

/// Fresh project in the fixture organization, created by the Owner.
pub(crate) async fn fresh_project(env: &Env) -> World {
    create_project(env, Who::Owner, &env.org_path(), env.org).await
}

/// Fresh organization + project owned by `who` (stands in for Python's second world).
pub(crate) async fn fresh_world(env: &Env, who: Who) -> World {
    let slug = unique("org");
    let (status, created) = env
        .post(
            who,
            "/api/v1/organizations",
            json!({"name": format!("Org {slug}"), "slug": slug}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let org_id: Uuid = created["organization"]["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    create_project(env, who, &format!("/api/v1/organizations/{org_id}"), org_id).await
}

/// Register a manifest and return its id. Re-runs against the persistent fixture reuse the
/// already-registered `key@version` (409 MANIFEST_EXISTS) instead of failing.
pub(crate) async fn register_manifest(env: &Env, who: Who, org: &str, body: &Value) -> String {
    let (status, created) = env
        .post(who, &format!("{org}/extensions/manifests"), body.clone())
        .await;
    if status == StatusCode::CREATED {
        return created["id"].as_str().unwrap().to_owned();
    }
    assert_eq!(status, StatusCode::CONFLICT, "{created}");
    assert_eq!(created["code"], "MANIFEST_EXISTS", "{created}");
    let (status, listed) = env.get(who, &format!("{org}/extensions/manifests")).await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["extension_key"] == body["extension_key"] && m["version"] == body["version"])
        .expect("existing manifest")["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Activate `manifest_id` in the project; returns the activation id.
pub(crate) async fn activate(env: &Env, who: Who, project: &str, manifest_id: &str) -> String {
    let (status, activation) = env
        .post(
            who,
            &format!("{project}/extensions/activations"),
            json!({"manifest_id": manifest_id}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{activation}");
    activation["id"].as_str().unwrap().to_owned()
}

/// Python `registration()` for house_numbering: the raw manifest is rejected, the official
/// endpoint registers it. Returns `(manifest_id, activation_id)`.
pub(crate) async fn register_house(
    env: &Env,
    who: Who,
    world: &World,
    body: &Value,
) -> (String, String) {
    let (status, rejected) = env
        .post(
            who,
            &format!("{}/extensions/manifests", world.org),
            body.clone(),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{rejected}");
    assert_eq!(rejected["code"], "OFFICIAL_MANIFEST_REQUIRED", "{rejected}");
    let (status, created) = env
        .post(
            who,
            &format!("{}/extensions/official/house_numbering/register", world.org),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let mid = created["id"].as_str().unwrap().to_owned();
    let aid = activate(env, who, &world.project, &mid).await;
    (mid, aid)
}

/// Python `registration()` for a non-official module.
pub(crate) async fn register_plain(
    env: &Env,
    who: Who,
    world: &World,
    body: &Value,
) -> (String, String) {
    let mid = register_manifest(env, who, &world.org, body).await;
    let aid = activate(env, who, &world.project, &mid).await;
    (mid, aid)
}

async fn put(env: &Env, who: Who, path: &str, body: Value) -> (StatusCode, Value) {
    env.call(who, Method::PUT, path, Some(body)).await
}

/// Python `_grant(..., "membership", id, role)` at project scope; returns the grant id.
async fn grant(env: &Env, world: &World, membership: Uuid, role: &str) -> String {
    let (status, grant) = env
        .post(
            Who::Owner,
            &format!("{}/grants", world.org),
            json!({
                "subject_kind": "membership",
                "subject_id": membership,
                "scope_kind": "project",
                "project_id": world.project_id,
                "role": role,
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{grant}");
    grant["id"].as_str().unwrap().to_owned()
}

/// GET returning the `cache-control` header next to the JSON body.
async fn get_with_cache_control(
    env: &Env,
    who: Who,
    path: &str,
) -> (StatusCode, Option<String>, Value) {
    let response = env
        .app
        .clone()
        .oneshot(
            Request::builder()
                .uri(path)
                .header("cookie", cookie(who))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let cache = response
        .headers()
        .get("cache-control")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        cache,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn denied(status: StatusCode) -> bool {
    status == StatusCode::FORBIDDEN || status == StatusCode::NOT_FOUND
}

/// Reference-source fixture with one feature and an active layer on it, in `world`'s project.
/// Port of `_import_geojson` (the Rust fixture seeds the rows in SQL as support.rs `seed_source`
/// does; the layer row mirrors `catalog/write.rs`). Returns `(layer_id, source_id)`.
/// DIFF: source is a EPSG:3857 `reference_fixture` source, not an imported GeoJSON (stored_crs 3857).
async fn seed_layer(env: &Env, world: &World, feature_id: &str) -> (Uuid, Uuid) {
    let (source, layer) = (Uuid::new_v4(), Uuid::new_v4());
    let (content, schema, digest) = ("a".repeat(64), "b".repeat(64), "c".repeat(64));
    sqlx::query(
        "INSERT INTO spatial.data_sources (
            id, organization_id, project_id, name, kind, reference_key, fixture_version,
            manifest_digest, source_asset_id, lifecycle, validation_state, validation_reason,
            source_crs, stored_crs, schema_state, geometry_family, dimensions,
            feature_count_state, feature_count, extent_state, extent,
            catalog_revision, content_revision, schema_revision, created_at, updated_at, retired_at
         ) VALUES ($1,$2,$3,$4,'reference_fixture',$5,'hn-test-v1',$6,NULL,'active','ready',NULL,
            3857,3857,'known','Point','XY','known',1,'available',$7,1,$8,$9,now(),now(),NULL)",
    )
    .bind(source)
    .bind(world.org_id)
    .bind(world.project_id)
    .bind(unique("Address points"))
    .bind(format!("hn_ref_{}", source.simple()))
    .bind(&digest)
    .bind(json!({"min_x": 0, "min_y": 0, "max_x": 0, "max_y": 0, "crs_code": 3857}))
    .bind(&content)
    .bind(&schema)
    .execute(&env.admin)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO spatial.reference_features (
            organization_id,project_id,source_id,feature_id,attributes,geometry,
            geometry_state,content_revision,schema_revision
         ) VALUES ($1,$2,$3,$4,'{}'::jsonb,ST_GeomFromText('POINT(0 0)',3857),
            'present',$5,$6)",
    )
    .bind(world.org_id)
    .bind(world.project_id)
    .bind(source)
    .bind(feature_id)
    .bind(&content)
    .bind(&schema)
    .execute(&env.admin)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO spatial.layers (
            id, organization_id, project_id, source_id, name, lifecycle,
            layer_revision, created_at, updated_at, retired_at
         ) VALUES ($1,$2,$3,$4,$5,'active',1,now(),now(),NULL)",
    )
    .bind(layer)
    .bind(world.org_id)
    .bind(world.project_id)
    .bind(source)
    .bind(unique("Address points"))
    .execute(&env.admin)
    .await
    .unwrap();
    (layer, source)
}

/// Port of test_linked_house_record_history_disabled_portability_and_scope.
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn linked_house_record_history_disabled_portability_and_scope() {
    let env = support::fixture().await;
    let world = fresh_project(&env).await;
    let (org, project) = (world.org.clone(), world.project.clone());
    let records = format!("{project}/extensions/house_numbering/records");
    let export = format!("{project}/extensions/house_numbering/portable-export");
    let (owner_user, member_user) = (
        user_id(&env, Who::Owner).await,
        user_id(&env, Who::Member).await,
    );

    let house = manifest("house_numbering");
    let (mid, aid) = register_house(&env, Who::Owner, &world, &house).await;
    let editor_grant = grant(
        &env,
        &world,
        membership_id(&env, member_user).await,
        "editor",
    )
    .await;

    let (lid, source) = seed_layer(&env, &world, "address1").await;
    let pin = json!({
        "status": "pinned",
        "source_id": source.to_string(),
        "content_revision": "a".repeat(64),
        "schema_revision": "b".repeat(64),
        "stored_crs": 3857,
    });
    let payload = json!({
        "street_name": "Tran Hung Dao",
        "house_number": "12A",
        "side": "right",
        "ward_code": null,
        "verified": false,
    });
    let create = json!({
        "entity_name": "address_plate",
        "payload": payload,
        "linked_layer_id": lid,
        "linked_feature_id": "address1",
    });
    // A link without an explicit pinned Core revision is refused.
    let (status, stale) = env.post(Who::Owner, &records, create.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{stale}");
    let mut pinned = create.clone();
    pinned["expected_link_context"] = pin.clone();
    let (status, made) = env.post(Who::Owner, &records, pinned).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let rid = made["id"].as_str().unwrap().to_owned();
    assert_eq!(made["link_context"], pin);
    assert_eq!(made["revision"], 1);
    assert_eq!(made["manifest_id"], mid);

    let mut changed = payload.clone();
    changed["house_number"] = json!("14A");
    changed["verified"] = json!(true);
    let update = json!({
        "expected_revision": 1,
        "expected_manifest_id": mid,
        "payload": changed,
        "expected_link_context": pin,
    });
    let record = format!("{records}/{rid}");
    let (status, second) = put(&env, Who::Member, &record, update.clone()).await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(second["revision"], 2);
    assert_eq!(second["payload"], changed);
    // Replaying the stale revision-1 update is a conflict.
    let (status, replay) = put(&env, Who::Owner, &record, update.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{replay}");

    let (status, _) = env.get(Who::Outsider, &format!("{record}/history")).await;
    assert!(denied(status), "{status}");
    let (status, history) = env.get(Who::Owner, &format!("{record}/history")).await;
    assert_eq!(status, StatusCode::OK, "{history}");
    let history = history["items"].clone();
    let items = history.as_array().unwrap();
    let pick = |key: &str| {
        items
            .iter()
            .map(|item| item[key].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(pick("revision"), vec![json!(1), json!(2)]);
    assert_eq!(pick("payload"), vec![payload.clone(), changed.clone()]);
    assert_eq!(
        pick("actor_id"),
        vec![
            json!(owner_user.to_string()),
            json!(member_user.to_string())
        ]
    );
    assert_eq!(pick("link_context"), vec![pin.clone(), pin.clone()]);

    // A Core edit invalidates the linked spatial pin without touching module data.
    // DIFF: simulated by bumping the source and feature content revision in one transaction
    // (the pin FK is deferred) instead of a changeset, because the seeded source is a read-only
    // reference fixture.
    let moved = "d".repeat(64);
    let mut tx = env.admin.begin().await.unwrap();
    sqlx::query(
        "UPDATE spatial.data_sources SET content_revision = $1, updated_at = now() WHERE id = $2",
    )
    .bind(&moved)
    .bind(source)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query("UPDATE spatial.reference_features SET content_revision = $1 WHERE source_id = $2")
        .bind(&moved)
        .bind(source)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let mut third = update.clone();
    third["expected_revision"] = json!(2);
    let (status, body) = put(&env, Who::Member, &record, third.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");

    let (status, disabled) = env
        .call(
            Who::Owner,
            Method::POST,
            &format!("{project}/extensions/activations/{aid}/deactivate"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{disabled}");
    let (status, body) = put(&env, Who::Owner, &record, third).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, listed) = env.get(Who::Owner, &records).await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert_eq!(listed["items"].as_array().unwrap().len(), 1);
    assert_eq!(listed["items"][0]["payload"], changed);

    let (status, cache, portable) = get_with_cache_control(&env, Who::Owner, &export).await;
    assert_eq!(status, StatusCode::OK, "{portable}");
    assert_eq!(cache.as_deref(), Some("no-store"));
    let bundle = &portable["bundle"];
    assert_eq!(
        bundle_digest(bundle).unwrap(),
        portable["sha256"].as_str().unwrap()
    );
    assert_eq!(bundle["activation_status"], "disabled");
    assert_eq!(
        bundle["origin"],
        json!({"organization_id": world.org_id.to_string(), "project_id": world.project_id.to_string()})
    );
    assert_eq!(bundle["records"][0]["record_id"], rid);
    assert_eq!(bundle["records"][0]["history"], history);
    assert_eq!(
        bundle["manifests"][0]["entity_schemas"],
        house["entity_schemas"]
    );
    let events: Vec<&Value> = bundle["activation_history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| &e["event"])
        .collect();
    assert_eq!(events, vec!["activate", "deactivate"]);
    let (status, _, _) = get_with_cache_control(&env, Who::Outsider, &export).await;
    assert!(denied(status), "{status}");
    let (status, _) = env
        .post(
            Who::Owner,
            &format!("{org}/grants/{editor_grant}/revoke"),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _, _) = get_with_cache_control(&env, Who::Member, &export).await;
    assert!(denied(status), "{status}");
    let (status, _) = env.get(Who::Member, &format!("{record}/history")).await;
    assert!(denied(status), "{status}");

    // New scope can independently register the same module but an exported Core link must not
    // be silently remapped to a different tenant/project.
    // DIFF: the destination world is an organization created by the Outsider session.
    let other = fresh_world(&env, Who::Outsider).await;
    let (omid, _) = register_house(&env, Who::Outsider, &other, &house).await;
    let (status, bad) = env
        .post(
            Who::Outsider,
            &format!("{}/extensions/house_numbering/portable-import", other.project),
            json!({"bundle": portable["bundle"], "sha256": portable["sha256"], "expected_manifest_id": omid}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{bad}");
    assert_eq!(bad["code"], "EXTENSION_IMPORT_LINK_REMAP_REQUIRED", "{bad}");
    let (status, none) = env
        .get(
            Who::Outsider,
            &format!("{}/extensions/house_numbering/records", other.project),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{none}");
    assert_eq!(none["items"], json!([]));
}

/// Port of test_land_asset_atomic_copy_explicit_transition_and_replay.
#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture (see support.rs); mutates it"]
async fn land_asset_atomic_copy_explicit_transition_and_replay() {
    let env = support::fixture().await;
    // DIFF: origin is an organization created by the Outsider session; destination is a fresh
    // project of the fixture org (its Member plays the Python destination viewer).
    let origin = fresh_world(&env, Who::Outsider).await;
    let dest = fresh_project(&env).await;
    let rec = format!("{}/extensions/land_asset/records", dest.project);
    let land = manifest("land_asset");
    let (_source_mid, source_aid) = register_plain(&env, Who::Outsider, &origin, &land).await;
    let (mid, aid) = register_plain(&env, Who::Owner, &dest, &land).await;
    let source_records = format!("{}/extensions/land_asset/records", origin.project);
    let payload = json!({
        "asset_code": "LND-01",
        "land_use_code": "ODT",
        "area_m2": 185.5,
        "condition_score": 5,
        "inspector_note": null,
    });
    let (status, one) = env
        .post(
            Who::Outsider,
            &source_records,
            json!({"entity_name": "asset_inspection", "payload": payload}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{one}");
    let mut second_payload = payload.clone();
    second_payload["asset_code"] = json!("LND-02");
    let (status, two) = env
        .post(
            Who::Outsider,
            &source_records,
            json!({"entity_name": "asset_inspection", "payload": second_payload}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{two}");
    let (status, off) = env
        .call(
            Who::Outsider,
            Method::POST,
            &format!(
                "{}/extensions/activations/{source_aid}/deactivate",
                origin.project
            ),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{off}");
    let (status, portable) = env
        .get(
            Who::Outsider,
            &format!("{}/extensions/land_asset/portable-export", origin.project),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{portable}");
    let target = format!("{}/extensions/land_asset/portable-import", dest.project);
    let request = json!({"bundle": portable["bundle"], "sha256": portable["sha256"], "expected_manifest_id": mid});

    grant(
        &env,
        &dest,
        membership_id(&env, user_id(&env, Who::Member).await).await,
        "viewer",
    )
    .await;
    let (status, body) = env.post(Who::Member, &target, request.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (status, body) = env
        .get(
            Who::Member,
            &format!("{}/extensions/land_asset/portable-export", dest.project),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let mut wrong_digest = request.clone();
    wrong_digest["sha256"] = json!("0".repeat(64));
    let (status, body) = env.post(Who::Owner, &target, wrong_digest).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    // One malformed record rejects the whole bundle (atomic copy).
    let mut malformed = portable["bundle"].clone();
    malformed["records"][1]["payload"]["condition_score"] = json!(true);
    let (status, invalid) = env
        .post(
            Who::Owner,
            &target,
            json!({
                "bundle": malformed,
                "sha256": bundle_digest(&malformed).unwrap(),
                "expected_manifest_id": mid,
            }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{invalid}");
    let (_, empty) = env.get(Who::Owner, &rec).await;
    assert_eq!(empty["items"], json!([]));

    let (status, receipt) = env.post(Who::Owner, &target, request.clone()).await;
    assert_eq!(status, StatusCode::OK, "{receipt}");
    assert_eq!(receipt["replayed"], false);
    assert_eq!(receipt["mappings"].as_array().unwrap().len(), 2);
    let (status, again) = env.post(Who::Owner, &target, request.clone()).await;
    assert_eq!(status, StatusCode::OK, "{again}");
    let mut replayed = receipt.clone();
    replayed["replayed"] = json!(true);
    assert_eq!(again, replayed);

    let (_, copied) = env.get(Who::Owner, &rec).await;
    let copied = copied["items"].as_array().unwrap().clone();
    let mut codes: Vec<&str> = copied
        .iter()
        .map(|r| r["payload"]["asset_code"].as_str().unwrap())
        .collect();
    codes.sort_unstable();
    assert_eq!(codes, vec!["LND-01", "LND-02"]);
    assert!(copied
        .iter()
        .all(|r| r["payload"]["inspector_note"].is_null() && r["payload"]["area_m2"] == 185.5));
    assert!(copied
        .iter()
        .all(|r| r["id"] != one["id"] && r["id"] != two["id"]));
    let rid = copied[0]["id"].as_str().unwrap().to_owned();
    let (_, history) = env.get(Who::Owner, &format!("{rec}/{rid}/history")).await;
    let first = &history["items"][0];
    assert_eq!(first["event"], "import");
    assert_eq!(
        first["actor_id"],
        user_id(&env, Who::Owner).await.to_string()
    );
    assert_eq!(first["import_origin"]["verified_origin"], false);
    assert_eq!(first["import_origin"]["bundle_sha256"], portable["sha256"]);

    // Only an explicitly compatible forward same-major metadata transition is accepted.
    let mut next = body_with_version(&land, "1.1.0");
    let nextid = register_manifest(&env, Who::Owner, &dest.org, &next).await;
    let route = format!("{}/extensions/activations/{aid}/transition", dest.project);
    let transition = json!({"expected_manifest_id": mid, "target_manifest_id": nextid});
    let (status, _) = env.post(Who::Member, &route, transition.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = env
        .post(
            Who::Owner,
            &format!("{}/extensions/activations", dest.project),
            json!({"manifest_id": nextid}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, moved) = env.post(Who::Owner, &route, transition.clone()).await;
    assert_eq!(status, StatusCode::OK, "{moved}");
    let (status, _) = env.post(Who::Owner, &route, transition).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = env
        .post(
            Who::Owner,
            &route,
            json!({"expected_manifest_id": nextid, "target_manifest_id": mid}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    next = body_with_version(&land, "1.2.0");
    next["permissions"]
        .as_array_mut()
        .unwrap()
        .push(json!("ext.land_asset.extra"));
    let invalid_id = register_manifest(&env, Who::Owner, &dest.org, &next).await;
    let (status, _) = env
        .post(
            Who::Owner,
            &route,
            json!({"expected_manifest_id": nextid, "target_manifest_id": invalid_id}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let record = format!("{rec}/{rid}");
    let (status, _) = put(
        &env,
        Who::Owner,
        &record,
        json!({"expected_revision": 1, "expected_manifest_id": mid, "payload": copied[0]["payload"]}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let mut lowered = copied[0]["payload"].clone();
    lowered["condition_score"] = json!(4);
    let (status, changed) = put(
        &env,
        Who::Owner,
        &record,
        json!({"expected_revision": 1, "expected_manifest_id": nextid, "payload": lowered}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{changed}");
    assert_eq!(changed["revision"], 2);
    let (_, versions) = env.get(Who::Owner, &format!("{record}/history")).await;
    let manifests: Vec<&Value> = versions["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| &v["manifest_id"])
        .collect();
    assert_eq!(manifests, vec![&json!(mid), &json!(nextid)]);
    let (_, events) = env
        .get(
            Who::Owner,
            &format!("{}/extensions/activations/{aid}/history", dest.project),
        )
        .await;
    let events = events["items"].as_array().unwrap();
    let names: Vec<&Value> = events.iter().map(|e| &e["event"]).collect();
    assert_eq!(names, vec!["activate", "transition"]);
    assert_eq!(events[1]["previous_manifest_id"], mid);
    assert_eq!(events[1]["manifest_id"], nextid);

    // An unrelated module has no activation in this project. A 404 is the existing contract;
    // verify directly that no records leaked.
    let (status, unrelated) = env
        .get(
            Who::Owner,
            &format!("{}/extensions/house_numbering/records", dest.project),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{unrelated}");
    let leaked: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM extensions.records
         WHERE organization_id = $1 AND project_id = $2 AND extension_key = 'house_numbering'",
    )
    .bind(dest.org_id)
    .bind(dest.project_id)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert_eq!(leaked, 0);

    // Database enforceability, not merely absence of an HTTP DELETE endpoint.
    for name in ["record_revisions", "activation_events", "import_receipts"] {
        let table = format!("extensions.{name}");
        let privileges: (bool, bool, bool, bool) = sqlx::query_as(
            "SELECT has_table_privilege('openvietgis_runtime', $1::text, 'SELECT'),
                    has_table_privilege('openvietgis_runtime', $1::text, 'INSERT'),
                    has_table_privilege('openvietgis_runtime', $1::text, 'UPDATE'),
                    has_table_privilege('openvietgis_runtime', $1::text, 'DELETE')",
        )
        .bind(&table)
        .fetch_one(&env.admin)
        .await
        .unwrap();
        assert_eq!(privileges, (true, true, false, false), "{table}");
        let forced: bool = sqlx::query_scalar(
            "SELECT relrowsecurity AND relforcerowsecurity FROM pg_class WHERE oid = $1::text::regclass",
        )
        .bind(&table)
        .fetch_one(&env.admin)
        .await
        .unwrap();
        assert!(forced, "{table}");
    }
}

/// `{**body, "version": version}`.
fn body_with_version(body: &Value, version: &str) -> Value {
    let mut copy = body.clone();
    copy["version"] = json!(version);
    copy
}
