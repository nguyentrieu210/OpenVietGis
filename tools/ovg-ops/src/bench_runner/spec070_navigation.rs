//! Real HTTP acceptance for the SPEC 070 backend contracts.
//! Uses the benchmark's disposable loopback PostgreSQL, seed and native API child.
//!
//! Set OVG_PARITY_PG_ADMIN_URL to the isolated 54330 lab, OVG_MIGRATE_BIN and
//! OVG_API_BIN to the built binaries. From the repository root:
//! cargo test --locked -p ovg-ops bench_runner::spec070_navigation -- --ignored --test-threads=1

use super::{
    assert_safe_admin_url, assert_safe_http_target, connect, create_temp_bench_db,
    drop_temp_bench_db, repo_root, run_migrations, runtime_url_for, seed_benchmark_database,
    spawn_native_server, stop_server, urlparse, uuid4_hex_prefix, wait_for_ready, Cleanup,
    DEFAULT_ADMIN_PG_URL, DEFAULT_CSRF_SECRET,
};
use ovg_pyjson::dumps;
use reqwest::{header, redirect::Policy, Client, Method, RequestBuilder, Response, StatusCode};
use serde_json::{json, Value};
use sqlx::PgConnection;
use std::fs;
use std::net::TcpListener;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::time::Duration;
use uuid::Uuid;

const FEATURES: [(&str, &str); 2] = [
    ("ed-0000001", "Đường thử nghiệm 12%"),
    ("ed-0000002", "Đường thử nghiệm 12X"),
];

struct Navigation {
    client: Client,
    origin: String,
    seed: Value,
}

impl Navigation {
    fn id(&self, field: &str) -> &str {
        self.seed[field].as_str().expect("benchmark fixture ID")
    }

    fn project(&self, side: &str) -> String {
        format!(
            "/api/v1/organizations/{}/projects/{}",
            self.id(&format!("org_{side}_id")),
            self.id(&format!("project_{side}_id"))
        )
    }

    fn request(&self, method: Method, path: &str, side: Option<&str>) -> RequestBuilder {
        let request = self
            .client
            .request(method, format!("{}{path}", self.origin));
        match side {
            Some(side) => request.header(
                header::COOKIE,
                format!("ovg_session={}", self.id(&format!("session_{side}_token"))),
            ),
            None => request,
        }
    }

    // Match the parity fixture's viewer and scoped-member transitions on the owner connection.
    async fn set_viewer(&self, owner: &mut PgConnection, scoped: bool) {
        let org = self.id("org_a_id");
        let actor = self.id("user_a_id");
        let project = self.id("project_a_id");
        let mut tx = sqlx::Connection::begin(owner)
            .await
            .expect("begin fixture transaction");
        let membership: String = sqlx::query_scalar(
            "UPDATE org.organization_memberships SET role = 'member'
             WHERE organization_id = $1::uuid AND user_id = $2::uuid RETURNING id::text",
        )
        .bind(org)
        .bind(actor)
        .fetch_one(&mut *tx)
        .await
        .expect("seeded actor membership");
        sqlx::query(
            "UPDATE org.resource_grants SET revoked_at = now()
             WHERE organization_id = $1::uuid AND membership_id = $2::uuid AND revoked_at IS NULL",
        )
        .bind(org)
        .bind(&membership)
        .execute(&mut *tx)
        .await
        .expect("revoke previous fixture grant");
        sqlx::query(
            "INSERT INTO org.resource_grants (
                 id, organization_id, subject_kind, membership_id, scope_kind, project_id,
                 role, created_at, created_by_actor_type, created_by_actor_id
             ) VALUES ($1::uuid, $2::uuid, 'membership', $3::uuid, 'project', $4::uuid,
                       'viewer', now(), 'human', $5::uuid)",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(org)
        .bind(&membership)
        .bind(project)
        .bind(actor)
        .execute(&mut *tx)
        .await
        .expect("grant fixture project viewer");
        let change_scope = if scoped {
            "INSERT INTO gis_access.scoped_members (organization_id, project_id, user_id)
             VALUES ($1::uuid, $2::uuid, $3::uuid) ON CONFLICT DO NOTHING"
        } else {
            "DELETE FROM gis_access.scoped_members
             WHERE organization_id = $1::uuid AND project_id = $2::uuid AND user_id = $3::uuid"
        };
        sqlx::query(change_scope)
            .bind(org)
            .bind(project)
            .bind(actor)
            .execute(&mut *tx)
            .await
            .expect("set fixture actor scope");
        tx.commit().await.expect("commit fixture grants");
    }
}

async fn expect_status(request: RequestBuilder, expected: StatusCode) -> Response {
    let response = request.send().await.expect("navigation HTTP response");
    assert_eq!(response.status(), expected, "{}", response.url());
    response
}

async fn snapshot(request: RequestBuilder) -> Value {
    let response = expect_status(request, StatusCode::OK).await;
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    response.json().await.expect("navigation JSON response")
}

async fn check_bookmarks(nav: &Navigation, owner: &mut PgConnection) {
    nav.set_viewer(owner, false).await;
    let path = format!("{}/me/navigation-bookmarks", nav.project("a"));
    let read = || nav.request(Method::GET, &path, Some("a"));
    let write = |data: &Value| {
        nav.request(Method::PUT, &path, Some("a"))
            .header("x-openvietgis-csrf", nav.id("csrf_a_token"))
            .json(data)
    };
    let empty = json!({
        "scope": {
            "account_id": nav.id("user_a_id"),
            "organization_id": nav.id("org_a_id"),
            "project_id": nav.id("project_a_id"),
        },
        "revision": 0, "crs": "EPSG:4326", "items": [],
    });
    assert_eq!(snapshot(read()).await, empty);
    let mut body = empty.clone();
    body["items"] = json!([{
        "id": Uuid::new_v4(),
        "label": "Biên Hòa",
        "point": [106.8, 10.9],
        "extent": [106.7, 10.8, 106.9, 11.0],
        "source": "OpenStreetMap", "osm_id": 42, "osm_type": "node",
        "attribution": "© OpenStreetMap contributors",
    }]);
    expect_status(
        nav.request(Method::PUT, &path, Some("a")).json(&body),
        StatusCode::FORBIDDEN,
    )
    .await;
    let mut saved = body.clone();
    saved["revision"] = json!(1);
    assert_eq!(snapshot(write(&body)).await, saved);
    expect_status(write(&body), StatusCode::CONFLICT).await;
    let mut forged = saved.clone();
    forged["scope"]["account_id"] = json!(nav.id("user_b_id"));
    expect_status(write(&forged), StatusCode::CONFLICT).await;
    assert_eq!(snapshot(read()).await, saved);

    expect_status(
        nav.request(Method::GET, &path, Some("b")),
        StatusCode::NOT_FOUND,
    )
    .await;
    let other = format!("{}/me/navigation-bookmarks", nav.project("b"));
    let foreign = snapshot(nav.request(Method::GET, &other, Some("b"))).await;
    assert_eq!(foreign["scope"]["account_id"], nav.id("user_b_id"));
    assert_eq!(foreign["items"], json!([]));

    nav.set_viewer(owner, true).await;
    expect_status(read(), StatusCode::FORBIDDEN).await;
    expect_status(write(&saved), StatusCode::FORBIDDEN).await;
    nav.set_viewer(owner, false).await;
    let mut clear = saved;
    clear["items"] = json!([]);
    let mut cleared = empty;
    cleared["revision"] = json!(2);
    assert_eq!(snapshot(write(&clear)).await, cleared);
}

async fn check_locator(nav: &Navigation, owner: &mut PgConnection) {
    let path = format!("{}/navigation/locator", nav.project("a"));
    let layer = &nav.seed["layers"]["edit_4326"];
    let layer_id = layer["layer_id"].as_str().expect("mutable layer ID");
    let source_id = layer["source_id"].as_str().expect("mutable source ID");
    for (feature, label) in FEATURES {
        let updated = sqlx::query(
            "UPDATE spatial.reference_features
             SET attributes = attributes || jsonb_build_object('name', $1::text)
             WHERE source_id = $2::uuid AND feature_id = $3",
        )
        .bind(label)
        .bind(source_id)
        .bind(feature)
        .execute(&mut *owner)
        .await
        .expect("seed the two locator labels");
        assert_eq!(updated.rows_affected(), 1);
    }
    let request = |q: &str, kind: &str| {
        nav.request(Method::GET, &path, Some("a"))
            .query(&[("q", q), ("kind", kind)])
    };
    let search = |q, kind| {
        let request = request(q, kind);
        async move {
            let result = snapshot(request).await;
            assert_eq!(result["account_id"], nav.id("user_a_id"));
            assert_eq!(result["organization_id"], nav.id("org_a_id"));
            assert_eq!(result["project_id"], nav.id("project_a_id"));
            result
        }
    };
    let hit = |(feature, label)| {
        json!({
            "kind": "feature",
            "label": label, "feature_id": feature,
            "layer_id": layer_id, "layer_name": "Bench Mutable Edit Layer", "layer_revision": 1,
            "source_id": source_id, "content_revision": layer["content_revision"],
            "schema_revision": layer["schema_revision"],
        })
    };
    nav.set_viewer(owner, false).await;
    assert_eq!(
        search("DUONG thu nghiem", "feature").await["items"],
        json!([hit(FEATURES[0]), hit(FEATURES[1])]),
    );
    assert_eq!(
        search("duong 12%", "feature").await["items"],
        json!([hit(FEATURES[0])]),
    );
    let layer_hits = search("Mutable Edit", "layer").await["items"].clone();
    assert_eq!(layer_hits.as_array().expect("locator layer items").len(), 1);
    assert_eq!(layer_hits[0]["kind"], "layer");
    assert_eq!(layer_hits[0]["layer_id"], layer_id);
    let limited = search("ed-000", "feature").await;
    assert_eq!(limited["truncated"], true);
    assert_eq!(
        limited["items"].as_array().expect("locator items").len(),
        30
    );
    expect_status(
        nav.request(Method::GET, &path, Some("a"))
            .query(&[("q", "%_")]),
        StatusCode::UNPROCESSABLE_ENTITY,
    )
    .await;
    expect_status(
        nav.request(Method::GET, &path, None)
            .query(&[("q", "edit")]),
        StatusCode::UNAUTHORIZED,
    )
    .await;
    let foreign = format!("{}/navigation/locator", nav.project("b"));
    expect_status(
        nav.request(Method::GET, &foreign, Some("a"))
            .query(&[("q", "bench")]),
        StatusCode::NOT_FOUND,
    )
    .await;

    nav.set_viewer(owner, true).await;
    assert_eq!(search("duong", "feature").await["items"], json!([]));
    let rule = Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO gis_access.rules (
             organization_id, project_id, id, user_id, layer_id, source_id, actions, feature_ids
         ) VALUES ($1::uuid, $2::uuid, $3::uuid, $4::uuid, $5::uuid, $6::uuid,
                   ARRAY['read'], ARRAY['ed-0000002'])",
    )
    .bind(nav.id("org_a_id"))
    .bind(nav.id("project_a_id"))
    .bind(&rule)
    .bind(nav.id("user_a_id"))
    .bind(layer_id)
    .bind(source_id)
    .execute(&mut *owner)
    .await
    .expect("grant one locator feature");
    assert_eq!(
        search("duong thu nghiem", "feature").await["items"],
        json!([hit(FEATURES[1])]),
    );
    assert_eq!(search("mutable", "layer").await["items"], layer_hits);
    let revoked = sqlx::query("UPDATE gis_access.rules SET revoked_at = now() WHERE id = $1::uuid")
        .bind(&rule)
        .execute(&mut *owner)
        .await
        .expect("revoke the locator rule");
    assert_eq!(revoked.rows_affected(), 1);
    assert_eq!(search("duong", "feature").await["items"], json!([]));
    assert_eq!(search("mutable", "layer").await["items"], json!([]));
}

async fn check_network_guards(nav: &Navigation) {
    let cases = [
        (
            "matrix",
            &[
                ("sources", "106.5,11"),
                ("targets", "106.7,10.8;106.8,10.9"),
            ][..],
            ("sources", "106.5,91"),
        ),
        (
            "isochrone",
            &[("lon", "106.5"), ("lat", "11"), ("minutes", "5,20")][..],
            ("minutes", "5,5"),
        ),
        (
            "optimize",
            &[("locations", "106.5,11;106.7,10.8;106.8,10.9")][..],
            ("locations", "106.5,11;106.8,10.9"),
        ),
    ];
    // The benchmark child strips inherited OVG_* variables, including OVG_VALHALLA_URL.
    for (action, valid, (invalid_key, invalid_value)) in cases {
        let path = format!("/api/v1/routing/{action}");
        let get = |side| nav.request(Method::GET, &path, side);
        expect_status(get(None).query(valid), StatusCode::UNAUTHORIZED).await;
        let malformed: Vec<_> = valid
            .iter()
            .map(|&(key, value)| {
                (
                    key,
                    if key == invalid_key {
                        invalid_value
                    } else {
                        value
                    },
                )
            })
            .collect();
        expect_status(
            get(Some("a")).query(&malformed),
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
        expect_status(
            get(Some("a"))
                .query(valid)
                .query(&[("provider_url", "provider")]),
            StatusCode::BAD_REQUEST,
        )
        .await;
        expect_status(get(Some("a")).query(valid), StatusCode::SERVICE_UNAVAILABLE).await;
    }
}

#[test]
#[ignore = "requires the dedicated loopback 54330 PostGIS fixture and built Rust API and migrations"]
fn spec070_navigation_http_on_migrated_postgis() {
    let root = repo_root(None).expect("repository root");
    let admin = std::env::var("OVG_PARITY_PG_ADMIN_URL")
        .unwrap_or_else(|_| DEFAULT_ADMIN_PG_URL.to_owned());
    assert_safe_admin_url(&admin).expect("isolated PostGIS admin URL");
    let parsed = urlparse(&admin);
    assert_eq!(parsed.port, Some(54330), "benchmark fixture port");
    assert_eq!(
        parsed.username.as_deref(),
        Some("openvietgis"),
        "fixture owner"
    );
    let suffix = uuid4_hex_prefix(12).expect("unique disposable fixture suffix");
    let database = format!("openvietgis_bench_parity_test_{suffix}");
    let artifacts = std::env::temp_dir().join(format!("ovg-spec070-navigation-{suffix}"));
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("navigation Tokio runtime");
    let mut cleanup = Cleanup::default();

    let outcome = catch_unwind(AssertUnwindSafe(|| -> Result<(), String> {
        let (listener, port) = (18890..19000)
            .find_map(|port| {
                TcpListener::bind(("127.0.0.1", port))
                    .ok()
                    .map(|sock| (sock, port))
            })
            .ok_or("no available isolated benchmark API port")?;
        let origin = format!("http://127.0.0.1:{port}");
        assert_safe_http_target(&origin)?;
        let owner = rt.block_on(create_temp_bench_db(&admin, &database))?;
        cleanup.created_db = true;
        let runtime_url = runtime_url_for(&owner);
        run_migrations(&root, &owner, &runtime_url)?;
        let seed = rt.block_on(seed_benchmark_database(
            &owner,
            20_261_130,
            &["1k".to_owned()],
            DEFAULT_CSRF_SECRET,
        ))?;
        fs::create_dir(&artifacts).map_err(|err| err.to_string())?;
        cleanup.temp_dir = Some(artifacts.clone());
        drop(listener);
        spawn_native_server(&root, port, &runtime_url, &owner, &artifacts, &mut cleanup)?;
        wait_for_ready(&origin, 30.0)?;
        if let Some(status) = cleanup
            .server
            .as_mut()
            .expect("owned native API child")
            .try_wait()
            .map_err(|err| err.to_string())?
        {
            return Err(format!("native API exited during startup ({status})"));
        }
        rt.block_on(async {
            let client = Client::builder()
                .no_proxy()
                .redirect(Policy::none())
                .timeout(Duration::from_secs(10))
                .build()
                .map_err(|err| err.to_string())?;
            let seed = serde_json::from_str(&dumps(&seed)).map_err(|err| err.to_string())?;
            let navigation = Navigation {
                client,
                origin,
                seed,
            };
            let mut db = connect(&owner).await?;
            check_bookmarks(&navigation, &mut db).await;
            check_locator(&navigation, &mut db).await;
            check_network_guards(&navigation).await;
            Ok(())
        })
    }));
    if let Some(mut server) = cleanup.server.take() {
        stop_server(&mut server);
    }
    let files = cleanup.temp_dir.map(fs::remove_dir_all).transpose();
    let database_removed = cleanup
        .created_db
        .then(|| rt.block_on(drop_temp_bench_db(&admin, &database)))
        .transpose();
    if let Err(err) = &files {
        eprintln!("navigation artifact cleanup failed: {err}");
    }
    if let Err(err) = &database_removed {
        eprintln!("navigation database cleanup failed: {err}");
    }
    outcome
        .unwrap_or_else(|panic| resume_unwind(panic))
        .expect("SPEC 070 navigation fixture and checks");
    files.expect("remove the owned navigation artifact directory");
    database_removed.expect("drop the owned navigation test database");
}
