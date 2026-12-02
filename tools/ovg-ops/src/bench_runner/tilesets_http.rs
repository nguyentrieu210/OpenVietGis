//! Live 3D Tiles catalog and manifest checks against the archived E10 HTTP responses.

use super::{connect, jstr, native_fixture, DEFAULT_EDIT_FEATURES};
use reqwest::{header, redirect::Policy, Client, RequestBuilder};
use serde_json::{json, Value};
use std::time::Duration;
use uuid::Uuid;

// Captured from the FastAPI/Alembic fixture at 3d10cf34087548e6461a20d6cef02722c733d0be.
// The archived comparator was run with fixture UUIDs 1, 2 and 3.
const ORACLE: &str = include_str!("tilesets_http_oracle.json");

async fn expect(request: RequestBuilder, label: &str, expected: &Value) -> Result<(), String> {
    let response = request.send().await.map_err(|error| error.to_string())?;
    assert_eq!(
        json!(response.status().as_u16()),
        expected["status"],
        "{label}"
    );
    for (name, value) in expected["headers"].as_object().expect("oracle headers") {
        let actual = response
            .headers()
            .get(name.as_str())
            .and_then(|field| field.to_str().ok());
        assert_eq!(actual, value.as_str(), "{label} header {name}");
    }
    let actual: Value = response.json().await.map_err(|error| error.to_string())?;
    assert_eq!(actual, expected["json"], "{label}");
    println!("PASS {label}");
    Ok(())
}

async fn check(fixture: native_fixture::Fixture<'_>) -> Result<(), String> {
    let oracle: Value = serde_json::from_str(ORACLE).expect("archived E10 response fixture");
    let org = jstr(fixture.seed, &["org_a_id"])?;
    let project = jstr(fixture.seed, &["project_a_id"])?;
    let owner = jstr(fixture.seed, &["user_a_id"])?;
    let first = Uuid::from_u128(1);
    let second = Uuid::from_u128(2);
    let missing = Uuid::from_u128(3);
    let manifest = &oracle["E10 tileset manifest"]["json"];
    let mut conn = connect(fixture.owner).await?;
    for (id, name, bytes, date) in [
        (first, "First", 1234_i64, "2026-11-26T11:12:13.123456+00:00"),
        (
            second,
            "Second",
            1235_i64,
            "2026-11-26T11:12:14.123456+00:00",
        ),
    ] {
        sqlx::query(
            "INSERT INTO spatial.tilesets
             (organization_id, project_id, id, name, manifest, byte_size, tile_count,
              actor_id, created_at, provenance)
             VALUES ($1::uuid, $2::uuid, $3::uuid, $4, $5, $6, 1, $7::uuid,
                     $8::text::timestamptz, $9)",
        )
        .bind(org.as_str())
        .bind(project.as_str())
        .bind(id.to_string())
        .bind(name)
        .bind(manifest)
        .bind(bytes)
        .bind(owner.as_str())
        .bind(date)
        .bind(json!({"kind": "imported", "feature_picking": false}))
        .execute(&mut conn)
        .await
        .map_err(|error| error.to_string())?;
    }

    let client = Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|error| error.to_string())?;
    let base = format!(
        "{}/api/v1/organizations/{org}/projects/{project}/3d/tilesets",
        fixture.origin
    );
    let cookie = format!("ovg_session={}", jstr(fixture.seed, &["session_a_token"])?);
    let foreign = format!("ovg_session={}", jstr(fixture.seed, &["session_b_token"])?);
    for (label, url, cookie) in [
        ("E10 tileset catalog", base.clone(), &cookie),
        (
            "E10 tileset manifest",
            format!("{base}/{first}/tileset.json"),
            &cookie,
        ),
        (
            "E10 tileset missing",
            format!("{base}/{missing}/tileset.json"),
            &cookie,
        ),
        ("E10 tileset foreign denied", base, &foreign),
    ] {
        expect(
            client.get(url).header(header::COOKIE, cookie),
            label,
            &oracle[label],
        )
        .await?;
    }
    Ok(())
}

#[test]
#[ignore = "requires the dedicated loopback 54330 PostGIS fixture and the built Rust API and migrations"]
fn e10_tilesets_http_on_migrated_postgis() {
    native_fixture::run(
        20_261_126,
        &["1k".into()],
        DEFAULT_EDIT_FEATURES,
        |runtime, fixture| runtime.block_on(check(fixture)),
    );
}
