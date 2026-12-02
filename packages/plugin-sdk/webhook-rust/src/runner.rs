//! Process entry points: environment, private state file, polling loop and backoff.
//! Environment variables, defaults and log lines match the Python workers so an existing
//! systemd unit and env file work unchanged once the binary replaces `python3 <script>`.
//! Secrets, URLs, response bodies and payloads are never logged.

use crate::core::{signature, NativeWorker, Relay};
use crate::fault::{runtime, Fault, R};
use crate::http::Http;
use crate::net::{public_target, system_resolver};
use crate::url::{https_url, urlencode};
use ovg_pyjson::J;
use rusqlite::Connection;
use std::fs::OpenOptions;
use std::io::Write;
use std::net::IpAddr;
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

fn env(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} is not set"))
}

fn uuid_env(name: &str) -> Result<String, String> {
    Uuid::parse_str(&env(name)?)
        .map(|id| id.hyphenated().to_string())
        .map_err(|_| format!("{name} is not a UUID"))
}

fn url_env(name: &str) -> Result<String, String> {
    https_url(&env(name)?).map_err(|fault| format!("{name}: {}", fault.message()))
}

/// `max(low, min(high, int(os.environ.get(name, default))))`.
fn seconds_env(name: &str, default: &str, low: i64, high: i64) -> Result<u64, String> {
    let raw = std::env::var(name).unwrap_or_else(|_| default.to_owned());
    let parsed: i64 = raw
        .trim()
        .parse()
        .map_err(|_| format!("{name} must be an integer"))?;
    Ok(parsed.clamp(low, high) as u64)
}

/// `min(300, base * 2**min(failures, 4))`.
pub fn backoff_seconds(base: u64, failures: u32) -> u64 {
    (base.saturating_mul(1u64 << failures.min(4))).min(300)
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

/// Create the state file mode 0600 if absent and refuse one readable by group/others.
pub fn ensure_private_state(path: &Path) -> Result<(), String> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
        .open(path)
        .map_err(|error| format!("cannot open state file: {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(path)
            .map_err(|error| format!("cannot stat state file: {error}"))?
            .permissions()
            .mode();
        if mode & 0o077 != 0 {
            return Err("state file must be private (chmod 600)".to_owned());
        }
    }
    Ok(())
}

struct Common {
    root: String,
    org: String,
    project: String,
    token: String,
    target: String,
    secret: Vec<u8>,
}

fn common() -> Result<Common, String> {
    let root = url_env("OVG_API_BASE")?;
    let org = uuid_env("OVG_ORG_ID")?;
    let project = uuid_env("OVG_PROJECT_ID")?;
    let token = env("OVG_SERVICE_TOKEN")?;
    let target = url_env("WEBHOOK_URL")?;
    let secret = env("WEBHOOK_SECRET")?.into_bytes();
    if secret.len() < 32 {
        return Err("WEBHOOK_SECRET must be at least 32 bytes".to_owned());
    }
    Ok(Common {
        root,
        org,
        project,
        token,
        target,
        secret,
    })
}

fn headers(event_id: &str, stamp: &str, secret: &[u8], body: &[u8]) -> Vec<(&'static str, String)> {
    vec![
        ("Content-Type", "application/json".to_owned()),
        ("X-OVG-Event-Id", event_id.to_owned()),
        ("X-OVG-Timestamp", stamp.to_owned()),
        ("X-OVG-Signature", signature(secret, stamp, body)),
    ]
}

fn log_pause(prefix: &str, fault: &Fault, failures: u32) {
    // Class name only: never URLs, tokens, response bodies or event payloads.
    println!("{prefix} paused ({}); retry {failures}", fault.class());
    let _ = std::io::stdout().flush();
}

fn sleep(seconds: u64) {
    std::thread::sleep(Duration::from_secs(seconds));
}

fn finish(result: Result<(), String>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

/// `native_webhook_worker.py`
pub fn run_native() -> ExitCode {
    finish(native_main())
}

fn native_main() -> Result<(), String> {
    let config = common()?;
    let state = env("RELAY_STATE_DB")?;
    ensure_private_state(Path::new(&state))?;
    let endpoint = format!(
        "{}/organizations/{}/projects/{}/integrations/events",
        config.root, config.org, config.project
    );
    let interval = seconds_env("POLL_SECONDS", "10", 5, 300)?;
    let replay = std::env::var("REPLAY_JOURNAL").is_ok_and(|value| value == "1");
    let http = Http::new().map_err(|fault| fault.message().to_owned())?;
    let reader = http
        .client(None)
        .map_err(|fault| fault.message().to_owned())?;
    let connection =
        Connection::open(&state).map_err(|error| format!("cannot open state database: {error}"))?;
    let worker = NativeWorker::new(connection, &config.project, replay)
        .map_err(|fault| fault.message().to_owned())?;

    let mut page = |after: i64| -> R<J> {
        let query = urlencode(&[("after", after.to_string()), ("limit", "200".to_owned())]);
        http.get_json(
            &reader,
            &format!("{endpoint}?{query}"),
            &config.token,
            1_000_000,
        )
    };
    let mut deliver = |event_id: &str, body: &[u8]| -> R<()> {
        let stamp = now_unix().to_string();
        // Re-resolve and re-validate every destination address on each delivery, then pin one.
        let (host, ip, path) = public_target(&config.target, &system_resolver)?;
        let client = http.client(Some((host.as_str(), IpAddr::V4(ip))))?;
        let status = http.post(
            &client,
            &format!("https://{host}{path}"),
            body,
            &headers(event_id, &stamp, &config.secret, body),
        )?;
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(runtime("delivery rejected"))
        }
    };

    let mut failures: u32 = 0;
    loop {
        // Re-check the project credential before flushing even an existing queue.
        let step = worker.poll(&mut page).and_then(|polled| {
            worker
                .flush(&mut deliver, 100)
                .map(|delivered| (polled, delivered))
        });
        match step {
            Ok((polled, delivered)) => {
                failures = 0;
                if polled < 200 && delivered < 100 {
                    sleep(interval);
                }
            }
            Err(fault) if fault.retryable() => {
                failures += 1;
                log_pause("Webhook delivery", &fault, failures);
                sleep(backoff_seconds(interval, failures));
            }
            Err(fault) => return Err(fault.message().to_owned()),
        }
    }
}

/// `webhook_relay.py`
pub fn run_relay() -> ExitCode {
    finish(relay_main())
}

fn relay_main() -> Result<(), String> {
    let config = common()?;
    let endpoint = format!(
        "{}/organizations/{}/projects/{}/collaboration/activities",
        config.root, config.org, config.project
    );
    let state =
        std::env::var("RELAY_STATE_DB").unwrap_or_else(|_| "openvietgis-webhook.sqlite".to_owned());
    let poll_seconds = seconds_env("POLL_SECONDS", "30", 10, 3600)?;
    ensure_private_state(Path::new(&state))?;
    let http = Http::new().map_err(|fault| fault.message().to_owned())?;
    let client = http
        .client(None)
        .map_err(|fault| fault.message().to_owned())?;
    let connection =
        Connection::open(&state).map_err(|error| format!("cannot open state database: {error}"))?;
    let relay =
        Relay::new(connection, &config.project).map_err(|fault| fault.message().to_owned())?;

    let mut page = |cursor: Option<&str>| -> R<J> {
        let mut pairs = vec![("limit", "200".to_owned())];
        if let Some(cursor) = cursor.filter(|value| !value.is_empty()) {
            pairs.push(("cursor", cursor.to_owned()));
        }
        http.get_json(
            &client,
            &format!("{endpoint}?{}", urlencode(&pairs)),
            &config.token,
            4_000_000,
        )
    };
    let mut deliver = |event_id: &str, body: &[u8]| -> R<()> {
        let stamp = now_unix().to_string();
        let status = http.post(
            &client,
            &config.target,
            body,
            &headers(event_id, &stamp, &config.secret, body),
        )?;
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(Fault::Os("Webhook delivery not acknowledged".to_owned()))
        }
    };

    let mut failures: u32 = 0;
    loop {
        // Always re-check API authorization before delivering queued events.
        let step = relay
            .poll(&mut page)
            .and_then(|_| relay.flush(&mut deliver, 100));
        match step {
            Ok(_) => {
                failures = 0;
                sleep(poll_seconds);
            }
            Err(fault) if fault.retryable() => {
                failures += 1;
                log_pause("Relay", &fault, failures);
                sleep(backoff_seconds(poll_seconds, failures));
            }
            Err(fault) => return Err(fault.message().to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_to_a_cap_of_five_minutes() {
        assert_eq!(backoff_seconds(10, 1), 20);
        assert_eq!(backoff_seconds(10, 4), 160);
        assert_eq!(backoff_seconds(10, 9), 160);
        assert_eq!(backoff_seconds(30, 4), 300);
    }

    #[test]
    fn signed_headers_carry_event_identity_and_hmac() {
        let list = headers("e-1", "1700000000", &[b's'; 32], b"{}");
        assert_eq!(list[1], ("X-OVG-Event-Id", "e-1".to_owned()));
        assert!(list[3].1.starts_with("sha256="));
    }

    #[cfg(unix)]
    #[test]
    fn state_file_must_not_be_group_or_world_accessible() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("ovg-webhook-state-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        ensure_private_state(&path).unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o077,
            0
        );
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(ensure_private_state(&path).is_err());
        let _ = std::fs::remove_file(&path);
    }
}
