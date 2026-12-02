//! Native `tools/test_database.py` + `tools/run_with_test_database.py`: target-safety
//! checks, isolated test environment, and the `run-with-test-database <command...>`
//! wrapper (migrate the dedicated database, start the native E08 backend, run the child).
//!
//! The SQLAlchemy `make_url` subset the checks need is implemented by hand
//! (`driver[+x]://user:pass@host:port/db?query`); percent-escapes in user and password are
//! decoded. Schema migration goes through the native runner only: see `MIGRATE_*` below.
//!
//! shortcut: the child backend is stopped with a hard kill (std has no SIGTERM); the
//! native E08 binary keeps no state outside the throw-away database and artifact dir.
//!
//! UNVERIFIED: not compiled or run.

use crate::fsutil::repo_root;
use crate::http_mini;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

pub const DEFAULT_TEST_DATABASE_URL: &str =
    "postgresql+psycopg://openvietgis:openvietgis@localhost:54330/openvietgis_test";

/// ASSUMPTION (lane 02 `ovg-migrate`): argument shapes of the native schema runner. The
/// owner URL is read from OPENVIETGIS_MIGRATION_DATABASE_URL. Everything that depends on
/// the runner's CLI is confined to these constants and `run_migrate`.
const MIGRATE_UP_CORE: [&str; 4] = ["upgrade", "--target", "head", "--apply"];
const MIGRATE_UP_MODULES: [&str; 3] = ["modules", "upgrade", "--apply"];
const MIGRATE_DOWN_BASE: [&str; 4] = ["downgrade", "--target", "base", "--apply"];

/// Subset of a SQLAlchemy URL.
#[derive(Debug, Clone, PartialEq)]
pub struct DbUrl {
    pub driver: String,
    pub username: Option<String>,
    pub password: Option<String>,
    pub host: Option<String>,
    pub port: Option<u32>,
    pub database: Option<String>,
    /// `url.query` is truthy (`parse_qsl` drops pairs without a value).
    pub has_query: bool,
    query_text: String,
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escaped = if bytes[index] == b'%' {
            text.get(index + 1..index + 3)
                .filter(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()))
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
        } else {
            None
        };
        match escaped {
            Some(byte) => {
                out.push(byte);
                index += 3;
            }
            None => {
                out.push(bytes[index]);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// SQLAlchemy `_sqla_url_quote`: `quote(text, safe=" +")`.
fn url_quote(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"_.-~ +".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub fn parse_url(text: &str) -> Result<DbUrl, String> {
    let bad = || "Could not parse SQLAlchemy URL from given URL string".to_owned();
    let (driver, rest) = text.split_once("://").ok_or_else(bad)?;
    if driver.is_empty()
        || !driver
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '+')
    {
        return Err(bad());
    }
    let (mut username, mut password, mut rest) = (None, None, rest);
    if let Some(at) = rest.find('@') {
        let head = &rest[..at];
        let (user, pass) = match head.split_once(':') {
            Some((user, pass)) => (user, Some(pass)),
            None => (head, None),
        };
        if !user.contains('/') {
            username = Some(percent_decode(user));
            password = pass.map(percent_decode);
            rest = &rest[at + 1..];
        }
    }
    let split = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(split);
    let (host, port_text) = if let Some(inner) = authority.strip_prefix('[') {
        let close = inner.rfind(']').ok_or_else(bad)?;
        let after = &inner[close + 1..];
        (
            &inner[..close],
            match after {
                "" => None,
                _ => Some(after.strip_prefix(':').ok_or_else(bad)?),
            },
        )
    } else {
        match authority.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    let port = match port_text {
        Some(port) if !port.is_empty() => Some(port.parse::<u32>().map_err(|_| bad())?),
        _ => None,
    };
    let (database, query_text) = match tail.strip_prefix('/') {
        Some(after) => match after.split_once('?') {
            Some((database, query)) => (database, query),
            None => (after, ""),
        },
        None => ("", tail.strip_prefix('?').unwrap_or("")),
    };
    let has_query = query_text.split('&').any(|pair| {
        pair.split_once('=')
            .is_some_and(|(_, value)| !value.is_empty())
    });
    Ok(DbUrl {
        driver: driver.to_owned(),
        username,
        password,
        host: (!host.is_empty()).then(|| percent_decode(host)),
        port,
        database: (!database.is_empty()).then(|| database.to_owned()),
        has_query,
        query_text: query_text.to_owned(),
    })
}

impl DbUrl {
    /// `render_as_string(hide_password=False)`.
    pub fn render(&self) -> String {
        let mut out = format!("{}://", self.driver);
        if let Some(user) = &self.username {
            out.push_str(&url_quote(user));
            if let Some(password) = &self.password {
                out.push(':');
                out.push_str(&url_quote(password));
            }
            out.push('@');
        }
        if let Some(host) = &self.host {
            if host.contains(':') {
                out.push_str(&format!("[{host}]"));
            } else {
                out.push_str(host);
            }
        }
        if let Some(port) = self.port {
            out.push_str(&format!(":{port}"));
        }
        if let Some(database) = &self.database {
            out.push('/');
            out.push_str(database);
        }
        if !self.query_text.is_empty() {
            out.push('?');
            out.push_str(&self.query_text);
        }
        out
    }
}

/// `tools.reset_dev.assert_safe_target`.
pub fn assert_safe_target(environment: &str, database_url: &str) -> Result<(), String> {
    if environment != "development" && environment != "test" {
        return Err("Refusing reset outside development/test environment".to_owned());
    }
    let url = parse_url(database_url)?;
    if url.driver != "postgresql+psycopg" || url.has_query {
        return Err(
            "Refusing reset for unsupported driver or database URL query parameters".to_owned(),
        );
    }
    if !matches!(url.host.as_deref(), Some("localhost" | "127.0.0.1")) {
        return Err("Refusing reset for non-local database host".to_owned());
    }
    if !matches!(
        url.database.as_deref().unwrap_or(""),
        "openvietgis" | "openvietgis_dev" | "openvietgis_test"
    ) {
        return Err("Refusing reset for unexpected database name".to_owned());
    }
    Ok(())
}

pub fn assert_safe_test_target(database_url: &str) -> Result<(), String> {
    assert_safe_target("test", database_url)?;
    if parse_url(database_url)?.database.as_deref() != Some("openvietgis_test") {
        return Err("Refusing tests outside the dedicated openvietgis_test database".to_owned());
    }
    Ok(())
}

pub fn build_test_environment(
    environ: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    let database_url = environ
        .get("OPENVIETGIS_TEST_DATABASE_URL")
        .map_or(DEFAULT_TEST_DATABASE_URL, String::as_str)
        .to_owned();
    assert_safe_test_target(&database_url)?;
    let mut runtime = parse_url(&database_url)?;
    runtime.username = Some("openvietgis_runtime".to_owned());
    runtime.password = Some("openvietgis-runtime-dev".to_owned());
    let runtime_url = runtime.render();
    assert_safe_test_target(&runtime_url)?;
    let mut out = environ.clone();
    for (key, value) in [
        ("OPENVIETGIS_ENVIRONMENT", "test"),
        ("OPENVIETGIS_DATABASE_URL", database_url.as_str()),
        ("OPENVIETGIS_TEST_DATABASE_URL", database_url.as_str()),
        ("OPENVIETGIS_MIGRATION_DATABASE_URL", database_url.as_str()),
        ("OPENVIETGIS_RUNTIME_DATABASE_URL", runtime_url.as_str()),
        (
            "OPENVIETGIS_APPLICATION_SESSION_SECRET",
            "openvietgis-test-session-secret",
        ),
        ("OPENVIETGIS_CSRF_SECRET", "openvietgis-test-csrf-secret"),
        (
            "OPENVIETGIS_BOOTSTRAP_SECRET",
            "openvietgis-test-bootstrap-secret",
        ),
    ] {
        out.insert(key.to_owned(), value.to_owned());
    }
    Ok(out)
}

fn migrate_binary(environment: &BTreeMap<String, String>, root: &Path) -> PathBuf {
    environment.get("OVG_MIGRATE_BIN").map_or_else(
        || root.join("target/debug/ovg-migrate"),
        |path| PathBuf::from(path),
    )
}

/// Run the native schema runner with `args` against the environment's owner URL.
pub fn run_migrate(
    environment: &BTreeMap<String, String>,
    root: &Path,
    args: &[&str],
) -> Result<(), String> {
    let binary = migrate_binary(environment, root);
    let status = Command::new(&binary)
        .args(args)
        .current_dir(root)
        .env_clear()
        .envs(environment)
        .status()
        .map_err(|error| format!("cannot start {}: {error}", binary.display()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "{} {} failed ({status})",
            binary.display(),
            args[0]
        ))
    }
}

/// Core migrations to head only (Alembic `upgrade head`).
pub fn migrate_up_core(environment: &BTreeMap<String, String>, root: &Path) -> Result<(), String> {
    run_migrate(environment, root, &MIGRATE_UP_CORE)
}

/// Core migrations to head, then the official module migrations (Alembic + `migrate_official_modules`).
pub fn migrate_up(environment: &BTreeMap<String, String>, root: &Path) -> Result<(), String> {
    run_migrate(environment, root, &MIGRATE_UP_CORE)?;
    run_migrate(environment, root, &MIGRATE_UP_MODULES)
}

/// Full downgrade to base (used by `reset-dev`).
pub fn migrate_down_base(
    environment: &BTreeMap<String, String>,
    root: &Path,
) -> Result<(), String> {
    run_migrate(environment, root, &MIGRATE_DOWN_BASE)
}

fn free_port() -> Result<u16, String> {
    let probe = std::net::TcpListener::bind("127.0.0.1:0").map_err(|error| error.to_string())?;
    probe
        .local_addr()
        .map(|address| address.port())
        .map_err(|error| error.to_string())
}

/// Poll `/api/v1/health/ready` for up to 30 s; fail early when the child exits.
fn wait_ready(child: &mut std::process::Child, origin: &str) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(30);
    let url = format!("{origin}/api/v1/health/ready");
    while Instant::now() < deadline && matches!(child.try_wait(), Ok(None)) {
        if http_mini::request("GET", &url, &[], None, Duration::from_secs(2))
            .is_ok_and(|response| response.status == 200)
        {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err("Rust E08 test backend failed readiness".to_owned())
}

/// Run `command` with the (possibly E08-augmented) environment and return its exit code.
fn run_child(
    command: &[String],
    environment: &BTreeMap<String, String>,
    root: &Path,
) -> Result<i32, String> {
    let (program, args) = command
        .split_first()
        .ok_or_else(|| "A test command is required".to_owned())?;
    let status = Command::new(program)
        .args(args)
        .current_dir(root)
        .env_clear()
        .envs(environment)
        .status()
        .map_err(|error| format!("cannot start {program}: {error}"))?;
    Ok(status.code().unwrap_or(1))
}

/// Run the sole E08 implementation (native binary) against the isolated test database.
fn with_native_e08(
    command: &[String],
    environment: &BTreeMap<String, String>,
    root: &Path,
) -> Result<i32, String> {
    let binary = environment.get("OPENVIETGIS_RUST_TEST_BINARY").map_or_else(
        || root.join("target/debug/openvietgis-api-rust"),
        |path| PathBuf::from(path),
    );
    if !binary.is_file() {
        // Tests not exercising native E08 still run; E08 requests fail closed without the binary.
        let mut plain = environment.clone();
        plain.remove("OPENVIETGIS_E08_RUST_URL");
        return run_child(command, &plain, root);
    }
    let port = free_port()?;
    let origin = format!("http://127.0.0.1:{port}");
    let artifacts =
        std::env::temp_dir().join(format!("ovg-native-e08-{}-{port}", std::process::id()));
    std::fs::create_dir_all(&artifacts).map_err(|error| error.to_string())?;
    let mut native = environment.clone();
    native.insert("OPENVIETGIS_BIND_ADDR".into(), format!("127.0.0.1:{port}"));
    native.insert(
        "OPENVIETGIS_DATABASE_URL".into(),
        environment
            .get("OPENVIETGIS_RUNTIME_DATABASE_URL")
            .ok_or_else(|| "OPENVIETGIS_RUNTIME_DATABASE_URL missing".to_owned())?
            .replacen("postgresql+psycopg://", "postgresql://", 1),
    );
    native.insert("OPENVIETGIS_DB_MAX_CONNECTIONS".into(), "4".into());
    native.insert(
        "OPENVIETGIS_ARTIFACT_STORE_DIR".into(),
        artifacts.to_string_lossy().into_owned(),
    );
    let outcome = (|| -> Result<i32, String> {
        let binary = binary.canonicalize().unwrap_or(binary.clone());
        let mut child = Command::new(binary)
            .current_dir(root)
            .env_clear()
            .envs(&native)
            .spawn()
            .map_err(|error| error.to_string())?;
        let result = wait_ready(&mut child, &origin).and_then(|()| {
            let mut test_environment = environment.clone();
            test_environment.insert("OPENVIETGIS_E08_RUST_URL".into(), origin.clone());
            run_child(command, &test_environment, root)
        });
        let _ = child.kill();
        let _ = child.wait();
        result
    })();
    let _ = std::fs::remove_dir_all(&artifacts);
    outcome
}

pub fn run(rest: &[String]) -> i32 {
    if rest.is_empty() {
        eprintln!("RuntimeError: A test command is required");
        return 1;
    }
    let current: BTreeMap<String, String> = std::env::vars().collect();
    let outcome = (|| -> Result<i32, String> {
        let environment = build_test_environment(&current)?;
        let root = repo_root(None)?;
        migrate_up(&environment, &root)?;
        with_native_e08(rest, &environment, &root)
    })();
    match outcome {
        Ok(code) => code,
        Err(error) => {
            eprintln!("RuntimeError: {error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(items: &[(&str, &str)]) -> BTreeMap<String, String> {
        items
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn test_database_does_not_inherit_application_database() {
        let out = build_test_environment(&env(&[
            ("OPENVIETGIS_ENVIRONMENT", "production"),
            (
                "OPENVIETGIS_DATABASE_URL",
                "postgresql+psycopg://u:p@live.example.com/customer",
            ),
        ]))
        .unwrap();
        assert_eq!(out["OPENVIETGIS_ENVIRONMENT"], "test");
        assert_eq!(out["OPENVIETGIS_DATABASE_URL"], DEFAULT_TEST_DATABASE_URL);
        assert_eq!(
            out["OPENVIETGIS_RUNTIME_DATABASE_URL"],
            "postgresql+psycopg://openvietgis_runtime:openvietgis-runtime-dev@localhost:54330/openvietgis_test"
        );
    }

    #[test]
    fn explicit_dedicated_test_database_takes_precedence() {
        let target = "postgresql+psycopg://u:p@127.0.0.1:5432/openvietgis_test";
        let out =
            build_test_environment(&env(&[("OPENVIETGIS_TEST_DATABASE_URL", target)])).unwrap();
        assert_eq!(out["OPENVIETGIS_DATABASE_URL"], target);
    }

    #[test]
    fn runner_applies_core_then_official_module_migrations() {
        // Port of test_runner_applies_core_then_official_module_migrations: the order and
        // the explicit --apply are what the Python test pinned.
        assert_eq!(MIGRATE_UP_CORE, ["upgrade", "--target", "head", "--apply"]);
        assert_eq!(MIGRATE_UP_MODULES, ["modules", "upgrade", "--apply"]);
    }

    #[test]
    fn unsafe_test_targets_are_refused_before_any_side_effect() {
        for target in [
            "postgresql+psycopg://u:p@live.example.com/openvietgis_test",
            "postgresql+psycopg://u:p@localhost/openvietgis",
            "postgresql+psycopg://u:p@localhost/openvietgis_test?dbname=customer_prod",
            "postgresql+psycopg://u:p@localhost/openvietgis_test?host=live.example.com",
            "postgresql+psycopg://u:p@localhost/openvietgis_test?hostaddr=192.0.2.1",
            "postgresql+psycopg://u:p@localhost/openvietgis_test?service=live",
            "mysql://u:p@localhost/openvietgis_test",
            "postgresql+psycopg://u:p@localhost/openvietgis_prod",
            "postgresql+psycopg://u:p@localhost/openvietgis_customer_live",
        ] {
            let error = build_test_environment(&env(&[("OPENVIETGIS_TEST_DATABASE_URL", target)]))
                .unwrap_err();
            assert!(error.starts_with("Refusing"), "{target}: {error}");
        }
    }

    #[test]
    fn url_parser_matches_sqlalchemy_fields() {
        let url = parse_url("postgresql+psycopg://us%40er:p%3Aw@[::1]:5432/db?a=&b").unwrap();
        assert_eq!(url.username.as_deref(), Some("us@er"));
        assert_eq!(url.password.as_deref(), Some("p:w"));
        assert_eq!(url.host.as_deref(), Some("::1"));
        assert_eq!(
            (url.port, url.database.as_deref()),
            (Some(5432), Some("db"))
        );
        assert!(!url.has_query, "blank values are dropped like parse_qsl");
        assert!(parse_url("localhost/db").is_err());
        assert!(parse_url("postgresql+psycopg://h:notaport/db").is_err());
    }
}
