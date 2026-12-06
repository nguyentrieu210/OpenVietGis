//! SPEC 089/095 Web parity: runs the exact executor SQL (`processing_jobs::analysis_sql`, or
//! `sample_sql` + `sample_rows` for the shared Rust sample tools) on PostGIS against the shared
//! fixture that `crates/ovg-mobile-engine/tests/spec089_analysis.rs` checks offline. The live
//! part runs only when `OVG_POSTGIS_SCRATCH_URL` names a throwaway PostGIS database; it
//! creates a minimal `spatial.reference_features` inside a rolled-back transaction.

use ovg_processing::registry::{algorithm_registry, validate_algorithm_parameters, AlgorithmId};
use ovg_processing::sample_analysis;
use ovg_storage::processing_jobs::{
    analysis_limit_sql, analysis_numbers, analysis_sql, sample_rows, sample_sql, AnalysisRow,
};
use serde_json::Value;
use sqlx::{Connection, PgConnection, Postgres, Transaction};
use uuid::Uuid;

const FIXTURE: &str =
    include_str!("../../ovg-processing/tests/fixtures/vector_analysis_parity.json");

fn close(a: &Value, b: &Value, tolerance: f64) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => (x - y).abs() <= tolerance,
        _ => a == b,
    }
}

#[test]
fn fixture_covers_every_spec089_algorithm() {
    let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
    let covered: Vec<AlgorithmId> = fixture["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| serde_json::from_value(c["algorithm"].clone()).unwrap())
        .collect();
    for descriptor in algorithm_registry().iter().skip(8) {
        assert!(covered.contains(&descriptor.id), "{:?}", descriptor.id);
    }
}

struct Scope {
    org: Uuid,
    project: Uuid,
    input: Uuid,
    overlay: Uuid,
}

async fn insert(
    tx: &mut Transaction<'_, Postgres>,
    scope: &Scope,
    source: Uuid,
    rows: &Value,
    epsg: i32,
) {
    for row in rows.as_array().unwrap() {
        sqlx::query(
            "INSERT INTO spatial.reference_features
             VALUES ($1, $2, $3, $4, $5, ST_SetSRID(ST_GeomFromGeoJSON($6::text), $7))",
        )
        .bind(scope.org)
        .bind(scope.project)
        .bind(source)
        .bind(row["id"].as_str().unwrap())
        .bind(&row["attributes"])
        .bind(row["geometry"].to_string())
        .bind(epsg)
        .execute(&mut **tx)
        .await
        .unwrap();
    }
}

async fn limit_exceeded(
    tx: &mut Transaction<'_, Postgres>,
    scope: &Scope,
    tool: AlgorithmId,
    p1: f64,
) -> bool {
    let Some(sql) = analysis_limit_sql(tool) else {
        return false;
    };
    let query = sqlx::query_scalar(sql)
        .bind(scope.org)
        .bind(scope.project)
        .bind(scope.input)
        .bind(p1);
    let query = if tool.requires_overlay() {
        query.bind(scope.overlay)
    } else {
        query
    };
    query.fetch_one(&mut **tx).await.unwrap()
}

/// One fixture case inside its own savepoint; returns every mismatch as text.
async fn check_case(
    tx: &mut Transaction<'_, Postgres>,
    case: &Value,
    tolerance: f64,
) -> Result<(), String> {
    let text = |e: sqlx::Error| e.to_string();
    let tool: AlgorithmId = serde_json::from_value(case["algorithm"].clone()).unwrap();
    let epsg = case["epsg"].as_i64().unwrap() as i32;
    let params =
        validate_algorithm_parameters(tool, case["parameters"].as_object().unwrap()).unwrap();
    let (p1, p2) = analysis_numbers(tool, &params).unwrap();
    let scope = Scope {
        org: Uuid::new_v4(),
        project: Uuid::new_v4(),
        input: Uuid::new_v4(),
        overlay: if tool.requires_overlay() {
            Uuid::new_v4()
        } else {
            Uuid::nil()
        },
    };
    insert(tx, &scope, scope.input, &case["input"], epsg).await;
    insert(tx, &scope, scope.overlay, &case["overlay"], epsg).await;
    if limit_exceeded(tx, &scope, tool, p1).await {
        return Err("refused by the vertex bound".into());
    }
    let family = tool.output_family().unwrap_or_else(|| {
        match case["input"][0]["geometry"]["type"].as_str().unwrap() {
            "Point" => "Point",
            "LineString" => "LineString",
            _ => "Polygon",
        }
    });
    let rows: Vec<AnalysisRow> = if sample_analysis::handles(tool) {
        let rows = sqlx::query(&sample_sql())
            .bind(scope.org)
            .bind(scope.project)
            .bind(scope.input)
            .fetch_all(&mut **tx)
            .await
            .map_err(text)?;
        sample_rows(tool, &params, &rows).map_err(|e| format!("{e:?}"))?
    } else {
        sqlx::query(&analysis_sql(tool, "ov.geometry"))
            .bind(scope.org)
            .bind(scope.project)
            .bind(scope.input)
            .bind(scope.overlay)
            .bind(50_001_i64)
            .bind(p1)
            .bind(p2)
            .bind(format!("ST_{family}"))
            .bind(&params)
            .fetch_all(&mut **tx)
            .await
            .map_err(text)?
            .iter()
            .map(|row| AnalysisRow::from_pg(row).map_err(|e| format!("{e:?}")))
            .collect::<Result<_, _>>()?
    };
    let expected = case["expected"].as_array().unwrap();
    let mut unmatched: Vec<&Value> = expected.iter().collect();
    let mut errors = Vec::new();
    for row in &rows {
        let (aid, bid, extra) = (&row.aid, &row.bid, &row.extra);
        let Some(wkb) = &row.wkb else {
            errors.push(format!("{aid:?}/{bid:?}: geometry failed the output guard"));
            continue;
        };
        let srid = row.srid.unwrap_or_default();
        if srid != epsg {
            errors.push(format!("{aid:?}/{bid:?}: SRID {srid}, expected {epsg}"));
        }
        let mut found = None;
        for (index, want) in unmatched.iter().enumerate() {
            let (distance, same_vertices): (f64, bool) = sqlx::query_as(
                "SELECT ST_HausdorffDistance(g, w), ST_NPoints(g) = ST_NPoints(w)
                 FROM (SELECT ST_SetSRID(ST_GeomFromWKB($1), 0) AS g,
                              ST_SetSRID(ST_GeomFromGeoJSON($2::text), 0) AS w) AS pair",
            )
            .bind(wkb)
            .bind(want["geometry"].to_string())
            .fetch_one(&mut **tx)
            .await
            .map_err(text)?;
            let values_match = want["values"].as_object().is_none_or(|values| {
                values.iter().all(|(k, v)| {
                    let actual = extra.as_ref().and_then(|e| e.get(k));
                    close(actual.unwrap_or(&Value::Null), v, tolerance)
                })
            });
            if aid.as_deref() == want["source"].as_str()
                && bid.as_deref() == want["overlay"].as_str()
                && values_match
                && distance <= tolerance
                && (case["vertices"] != true || same_vertices)
            {
                found = Some(index);
                break;
            }
        }
        match found {
            Some(index) => {
                unmatched.remove(index);
            }
            None => {
                let wkt: Option<String> =
                    sqlx::query_scalar("SELECT ST_AsText(ST_GeomFromWKB($1))")
                        .bind(wkb)
                        .fetch_one(&mut **tx)
                        .await
                        .map_err(text)?;
                errors.push(format!("unexpected row {aid:?}/{bid:?} {extra:?} {wkt:?}"));
            }
        }
    }
    for want in unmatched {
        errors.push(format!("missing {want}"));
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

#[tokio::test]
async fn postgis_executor_matches_shared_fixture() {
    let Ok(url) = std::env::var("OVG_POSTGIS_SCRATCH_URL") else {
        eprintln!("skipped: OVG_POSTGIS_SCRATCH_URL is not set");
        return;
    };
    let mut conn = PgConnection::connect(&url).await.unwrap();
    let mut tx = conn.begin().await.unwrap();
    for ddl in [
        "CREATE EXTENSION IF NOT EXISTS postgis",
        "CREATE SCHEMA IF NOT EXISTS spatial",
        "CREATE TABLE spatial.reference_features (
           organization_id uuid NOT NULL, project_id uuid NOT NULL, source_id uuid NOT NULL,
           feature_id text NOT NULL, attributes jsonb NOT NULL, geometry geometry NOT NULL)",
    ] {
        sqlx::query(ddl).execute(&mut *tx).await.unwrap();
    }
    let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
    let tolerance = fixture["tolerance"].as_f64().unwrap();
    let mut failures = Vec::new();
    for case in fixture["cases"].as_array().unwrap() {
        let mut savepoint = tx.begin().await.unwrap();
        if let Err(error) = check_case(&mut savepoint, case, tolerance).await {
            failures.push(format!("{}: {error}", case["name"].as_str().unwrap()));
        }
        savepoint.rollback().await.unwrap();
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));

    // The per-feature 4096 bound is refused before any work, as on desktop/mobile.
    let scope = Scope {
        org: Uuid::new_v4(),
        project: Uuid::new_v4(),
        input: Uuid::new_v4(),
        overlay: Uuid::nil(),
    };
    let long = serde_json::json!([{"id": "l", "attributes": {},
        "geometry": {"type": "LineString", "coordinates": [[0.0, 0.0], [10000.0, 0.0]]}}]);
    insert(&mut tx, &scope, scope.input, &long, 3857).await;
    assert!(limit_exceeded(&mut tx, &scope, AlgorithmId::Densify, 1.0).await);
    assert!(limit_exceeded(&mut tx, &scope, AlgorithmId::PointsAlongLines, 1.0).await);
    assert!(!limit_exceeded(&mut tx, &scope, AlgorithmId::PointsAlongLines, 2500.0).await);

    // Pairwise and sample tools refuse more than 5000 features before loading them, and the
    // distance matrix more than 5000 x 5000 input x overlay pairs.
    let pairs = Scope {
        overlay: Uuid::new_v4(),
        ..scope
    };
    for source in [scope.input, pairs.overlay] {
        sqlx::query(
            "INSERT INTO spatial.reference_features
             SELECT $1, $2, $3, 'p' || i, '{}'::jsonb, ST_MakePoint(i, 0)
             FROM generate_series(1, 5000) AS i",
        )
        .bind(scope.org)
        .bind(scope.project)
        .bind(source)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    for tool in [AlgorithmId::Kriging, AlgorithmId::Delaunay] {
        assert!(limit_exceeded(&mut tx, &scope, tool, 1.0).await, "{tool:?}");
    }
    assert!(limit_exceeded(&mut tx, &pairs, AlgorithmId::DistanceMatrix, 1.0).await);
    tx.rollback().await.unwrap();
}
