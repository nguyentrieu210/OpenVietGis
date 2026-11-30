//! Project locator over catalog rows and reference features, inside a LayerAcl read.
use ovg_core::AppError;
use serde_json::{json, Value};

use crate::catalog::ProjectRead;

const RESULT_LIMIT: usize = 30;
const SEARCH: &str = r#"
WITH terms AS MATERIALIZED (
    SELECT DISTINCT lower(translate(normalize(input, NFD),
        U&'\0110\0111\0300\0301\0303\0309\0323\0302\0306\031B', 'Dd') COLLATE "C") AS word
    FROM unnest($3::text[]) AS input
), layers AS MATERIALIZED (
    SELECT l.id AS layer_id, l.name AS layer_name, l.layer_revision, s.id AS source_id,
           s.content_revision, s.schema_revision
    FROM spatial.layers l
    JOIN spatial.data_sources s
      ON (s.organization_id, s.project_id, s.id) = (l.organization_id, l.project_id, l.source_id)
    WHERE l.organization_id = $1 AND l.project_id = $2
      AND l.lifecycle = 'active' AND s.lifecycle = 'active' AND s.validation_state = 'ready'
), layer_hits AS (
    SELECT 'layer' AS kind, l.*, NULL::text AS feature_id, left(l.layer_name, 200) AS label
    FROM layers l
    WHERE $4 AND NOT EXISTS (
        SELECT 1 FROM terms WHERE strpos(lower(translate(normalize(l.layer_name, NFD),
            U&'\0110\0111\0300\0301\0303\0309\0323\0302\0306\031B', 'Dd') COLLATE "C"), word) = 0
    )
    ORDER BY l.layer_name COLLATE "C", l.layer_id LIMIT $6
), feature_hits AS (
    SELECT 'feature' AS kind, l.*, f.feature_id,
           left(COALESCE(NULLIF(f.attributes->>'name', ''), NULLIF(f.attributes->>'label', ''), f.feature_id), 200) AS label
    FROM (SELECT DISTINCT ON (source_id) * FROM layers ORDER BY source_id, layer_id) l
    JOIN spatial.reference_features f ON f.source_id = l.source_id
    WHERE $5 AND f.organization_id = $1 AND f.project_id = $2
      AND f.content_revision = l.content_revision AND f.schema_revision = l.schema_revision
      AND NOT EXISTS (
          SELECT 1 FROM terms WHERE strpos(lower(translate(normalize(concat_ws(' ', f.feature_id,
              left((SELECT string_agg(left(value, 256), ' ' ORDER BY key COLLATE "C")
                    FROM jsonb_each_text(CASE WHEN jsonb_typeof(f.attributes) = 'object'
                         THEN f.attributes ELSE '{}'::jsonb END)), 8192)), NFD),
              U&'\0110\0111\0300\0301\0303\0309\0323\0302\0306\031B', 'Dd') COLLATE "C"), word) = 0
      )
    ORDER BY l.source_id, f.feature_id COLLATE "C" LIMIT $6
), hits AS (
    SELECT * FROM layer_hits UNION ALL SELECT * FROM feature_hits
)
SELECT jsonb_strip_nulls(to_jsonb(hits)) FROM hits
ORDER BY kind DESC, CASE WHEN kind = 'layer' THEN layer_name END COLLATE "C", source_id,
         feature_id COLLATE "C", layer_id
"#;

fn unavailable(error: sqlx::Error) -> AppError {
    let timed_out =
        matches!(&error, sqlx::Error::Database(error) if error.code().as_deref() == Some("57014"));
    AppError::service_unavailable(
        if timed_out {
            "PROJECT_LOCATOR_TIMEOUT"
        } else {
            "PROJECT_LOCATOR_UNAVAILABLE"
        },
        "Project locator unavailable; narrow the search or retry.",
    )
}

pub async fn search(
    read: &mut ProjectRead<'_>,
    account_id: uuid::Uuid,
    terms: &[String],
    search_layers: bool,
    search_features: bool,
) -> Result<Value, AppError> {
    let organization = read.organization_id();
    let project = read.project_id();
    sqlx::query("SET LOCAL statement_timeout = '750ms'")
        .execute(&mut **read.transaction())
        .await
        .map_err(unavailable)?;
    let mut rows = sqlx::query_scalar::<_, Value>(SEARCH)
        .bind(organization)
        .bind(project)
        .bind(terms)
        .bind(search_layers)
        .bind(search_features)
        .bind(RESULT_LIMIT as i64 + 1)
        .fetch_all(&mut **read.transaction())
        .await
        .map_err(unavailable)?;
    let (mut layers, mut features) = (0, 0);
    let mut truncated = false;
    rows.retain(|row| {
        let count = if row["kind"] == "layer" {
            &mut layers
        } else {
            &mut features
        };
        *count += 1;
        truncated |= *count > RESULT_LIMIT;
        *count <= RESULT_LIMIT
    });
    Ok(
        json!({"account_id":account_id,"organization_id":organization,"project_id":project,
              "items":rows,"truncated":truncated}),
    )
}
