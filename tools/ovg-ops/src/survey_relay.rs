use std::fs::File;
use std::io::Read;
use std::time::Duration;

use hmac::{Hmac, Mac};
use reqwest::{redirect::Policy, Client, StatusCode, Url};
use serde_json::json;
use sha2::Sha256;
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use uuid::Uuid;

const HTTP_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RECEIPT_BYTES: usize = 256;
const MAX_BATCH: usize = 100;

// A checked login can see only its registered organization's opaque events.
// The condition on the upsert also protects a concurrent claim that wins after
// another worker picked the same candidate.
const CLAIM: &str = "
WITH candidate AS (
    SELECT e.organization_id, e.id
    FROM house_numbering.assignment_outbox e
    LEFT JOIN house_numbering.assignment_relay_delivery d
      ON (d.organization_id, d.event_id) = (e.organization_id, e.id)
    WHERE e.organization_id = $1::text::uuid
      AND (e.kind = 'survey_assigned' OR ($4 AND e.kind = 'survey_completed'))
      AND EXISTS (SELECT 1 FROM house_numbering.assignment_relay_scope() s
                  WHERE s.organization_id = e.organization_id AND s.binding_id = $3)
      AND (
        d.event_id IS NULL OR
        (d.received_at IS NULL AND d.next_attempt_at <= statement_timestamp()
         AND (d.lease_until IS NULL OR d.lease_until <= statement_timestamp()))
    )
    ORDER BY e.occurred_at, e.id LIMIT 1
), claimed AS (
    INSERT INTO house_numbering.assignment_relay_delivery AS d
        (organization_id,event_id,attempts,lease_id,lease_until)
    SELECT organization_id,id,1,$2::text::uuid,statement_timestamp()+interval '60 seconds'
    FROM candidate
    ON CONFLICT (organization_id,event_id) DO UPDATE SET
        attempts = d.attempts + 1, lease_id = EXCLUDED.lease_id, lease_until = EXCLUDED.lease_until
    WHERE d.received_at IS NULL AND d.next_attempt_at <= statement_timestamp()
      AND (d.lease_until IS NULL OR d.lease_until <= statement_timestamp())
    RETURNING organization_id,event_id,attempts
)
SELECT e.id::text, jsonb_build_object(
    'version',e.version, 'source_tenant_id',e.organization_id,
    'id',e.id, 'resource_id',e.assignment_id, 'resource_version',e.assignment_revision,
    'kind',e.kind,
    'occurred_at',to_char(e.occurred_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"')
)::text, c.attempts
FROM claimed c JOIN house_numbering.assignment_outbox e
  ON (e.organization_id,e.id) = (c.organization_id,c.event_id)";

const FINISH: &str = "
UPDATE house_numbering.assignment_relay_delivery
SET lease_id = NULL, lease_until = NULL, last_http_status = $4,
    received_at = CASE WHEN $5 THEN statement_timestamp() END,
    next_attempt_at = statement_timestamp() + $6::integer * interval '1 second'
WHERE organization_id = $1::text::uuid AND event_id = $2::text::uuid
  AND lease_id = $3::text::uuid AND lease_until > statement_timestamp()
  AND received_at IS NULL
  AND EXISTS (SELECT 1 FROM house_numbering.assignment_relay_scope() s
              WHERE s.organization_id = $1::text::uuid AND s.binding_id = $7)";

fn environment(key: &str) -> Result<String, String> {
    std::env::var(key).map_err(|_| format!("Invalid or missing {key}"))
}

fn endpoint(origin: &str, binding: &str) -> Result<Url, &'static str> {
    let valid_binding = (1..=64).contains(&binding.len())
        && binding
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    if !valid_binding {
        return Err("Invalid Framework binding ID");
    }
    let origin = Url::parse(origin).map_err(|_| "Invalid Framework origin")?;
    if origin.scheme() != "https"
        || origin.host_str().is_none()
        || !origin.username().is_empty()
        || origin.password().is_some()
        || origin.path() != "/"
        || origin.query().is_some()
        || origin.fragment().is_some()
    {
        return Err("Framework origin must be an HTTPS origin");
    }
    origin
        .join(&format!("api/ecosystem/sources/{binding}/events"))
        .map_err(|_| "Invalid Framework destination")
}

fn signing_key(path: &str) -> Result<String, &'static str> {
    let file = File::open(path).map_err(|_| "Cannot open relay signing key file")?;
    let mut key = String::new();
    file.take(131)
        .read_to_string(&mut key)
        .map_err(|_| "Cannot read relay signing key file")?;
    let key = key.trim_end_matches(['\r', '\n']);
    if !(32..=128).contains(&key.len()) || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("Invalid relay signing key file");
    }
    Ok(key.to_owned())
}

fn http_client() -> Result<Client, &'static str> {
    let mut builder = Client::builder()
        .redirect(Policy::none())
        .no_proxy()
        .https_only(true)
        .timeout(HTTP_TIMEOUT);
    match std::env::var("OVG_SURVEY_RELAY_CA_FILE") {
        Ok(path) => {
            let mut certificate = Vec::new();
            File::open(path)
                .and_then(|file| file.take(65_537).read_to_end(&mut certificate))
                .map_err(|_| "Cannot read relay CA file")?;
            if certificate.len() > 65_536 {
                return Err("Relay CA file exceeds 64 KiB");
            }
            builder = builder.add_root_certificate(
                reqwest::Certificate::from_pem(&certificate).map_err(|_| "Invalid relay CA PEM")?,
            );
        }
        Err(std::env::VarError::NotPresent) => {}
        Err(_) => return Err("Invalid relay CA file path"),
    }
    builder
        .build()
        .map_err(|_| "Cannot initialize relay HTTP client")
}

fn signature(key: &str, body: &str) -> String {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(key.as_bytes()).expect("HMAC accepts any key size");
    mac.update(body.as_bytes());
    format!("sha256={:x}", mac.finalize().into_bytes())
}

async fn deliver(
    client: &Client,
    destination: &Url,
    key: &str,
    body: String,
) -> (Option<i16>, bool) {
    let mut response = match client
        .post(destination.clone())
        .header("content-type", "application/json")
        .header("x-ovf-signature", signature(key, &body))
        .body(body)
        .send()
        .await
    {
        Ok(response) => response,
        Err(_) => return (None, false),
    };
    let status = response.status();
    let code = Some(status.as_u16() as i16);
    let expected = match status {
        StatusCode::CREATED => "recorded",
        StatusCode::OK => "replay",
        _ => return (code, false),
    };
    let mut receipt = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) if receipt.len() + chunk.len() <= MAX_RECEIPT_BYTES => {
                receipt.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            _ => return (code, false),
        }
    }
    (
        code,
        serde_json::from_slice::<serde_json::Value>(&receipt).ok()
            == Some(json!({"status":expected})),
    )
}

async fn scope(pool: &PgPool, binding: &str) -> Result<String, &'static str> {
    let organization: Option<String> = sqlx::query_scalar(
        "SELECT s.organization_id::text FROM house_numbering.assignment_relay_scope() s
         WHERE s.binding_id=$1 AND current_user=session_user
           AND current_user <> 'openvietgis_runtime'
           AND row_security_active('house_numbering.assignment_outbox'::regclass)
           AND row_security_active('house_numbering.assignment_relay_delivery'::regclass)",
    )
    .bind(binding)
    .fetch_optional(pool)
    .await
    .map_err(|_| "Cannot verify relay database scope")?;
    organization.ok_or("Relay database login has no active matching binding")
}

fn completion_enabled(flag: Option<&str>, environment: Option<&str>) -> bool {
    flag == Some("1") && matches!(environment, Some("development" | "test" | "qa"))
}

async fn drain() -> Result<(), String> {
    let binding = environment("OVG_SURVEY_RELAY_BINDING")?;
    let destination = endpoint(&environment("OVG_SURVEY_RELAY_FRAMEWORK_ORIGIN")?, &binding)?;
    let key = signing_key(&environment("OVG_SURVEY_RELAY_SIGNING_KEY_FILE")?)?;
    let batch = match std::env::var("OVG_SURVEY_RELAY_BATCH") {
        Ok(value) => value.parse().ok(),
        Err(std::env::VarError::NotPresent) => Some(25),
        Err(_) => None,
    }
    .filter(|batch| (1..=MAX_BATCH).contains(batch))
    .ok_or("Relay batch must be between 1 and 100")?;
    let client = http_client()?;
    let completion = completion_enabled(
        std::env::var("OVG_SURVEY_RELAY_COMPLETION_CANDIDATE")
            .ok()
            .as_deref(),
        std::env::var("OPENVIETGIS_ENVIRONMENT").ok().as_deref(),
    );
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(HTTP_TIMEOUT)
        .connect(&environment("OVG_SURVEY_RELAY_DATABASE_URL")?)
        .await
        .map_err(|_| "Cannot connect to relay database")?;
    let organization = scope(&pool, &binding).await?;
    let (mut received, mut retry, mut expired) = (0, 0, 0);
    for _ in 0..batch {
        let lease = Uuid::new_v4().to_string();
        let claim: Option<(String, String, i64)> = tokio::time::timeout(
            HTTP_TIMEOUT,
            sqlx::query_as(CLAIM)
                .bind(&organization)
                .bind(&lease)
                .bind(&binding)
                .bind(completion)
                .fetch_optional(&pool),
        )
        .await
        .map_err(|_| "Survey event claim timed out")?
        .map_err(|_| "Cannot claim a survey event")?;
        let Some((id, body, attempts)) = claim else {
            break;
        };
        let (code, accepted) = deliver(&client, &destination, &key, body).await;
        let wait_seconds = 5 * (1 << attempts.clamp(0, 7));
        let updated = tokio::time::timeout(
            HTTP_TIMEOUT,
            sqlx::query(FINISH)
                .bind(&organization)
                .bind(id)
                .bind(lease)
                .bind(code)
                .bind(accepted)
                .bind(wait_seconds)
                .bind(&binding)
                .execute(&pool),
        )
        .await
        .map_err(|_| "Survey receipt write timed out; the lease will expire")?
        .map_err(|_| "Cannot record survey delivery attempt; the lease will expire")?;
        if updated.rows_affected() == 0 {
            expired += 1;
        } else if accepted {
            received += 1;
        } else {
            retry += 1;
        }
    }
    println!(
        "{}",
        json!({"received":received,"retry_scheduled":retry,"lease_lost":expired})
    );
    Ok(())
}

pub fn run(args: &[String]) -> i32 {
    if !args.is_empty() {
        eprintln!("Usage: ovg-ops survey-assignment-relay");
        return 2;
    }
    match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => match runtime.block_on(drain()) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("{error}");
                1
            }
        },
        Err(_) => {
            eprintln!("Cannot initialize relay runtime");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survey_relay_destination_requires_exact_https_origin_and_binding() {
        let valid = endpoint("https://framework.example.test:8443", "gis-qa").unwrap();
        assert_eq!(
            valid.as_str(),
            "https://framework.example.test:8443/api/ecosystem/sources/gis-qa/events"
        );
        for origin in [
            "http://framework.example.test",
            "https://someone@framework.example.test",
            "https://framework.example.test/elsewhere",
            "https://framework.example.test/?next=any",
            "https://framework.example.test/#fragment",
        ] {
            assert!(endpoint(origin, "gis-qa").is_err());
        }
        for binding in ["", "..", "GIS-QA", "gis/qa"] {
            assert!(endpoint("https://framework.example.test", binding).is_err());
        }
    }

    #[test]
    fn survey_relay_signs_the_exact_body() {
        assert_eq!(
            signature("key", "The quick brown fox jumps over the lazy dog"),
            "sha256=f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"
        );
    }

    #[test]
    fn survey_relay_completion_requires_explicit_qa_opt_in() {
        assert!(completion_enabled(Some("1"), Some("qa")));
        assert!(!completion_enabled(None, Some("qa")));
        assert!(!completion_enabled(Some("1"), Some("production")));
        assert!(!completion_enabled(Some("1"), None));
    }
}
