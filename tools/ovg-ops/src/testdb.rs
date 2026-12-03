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
    /// A `?` is present at all: libpq options (`host=`, `hostaddr=`, `service=`...) can hide
    /// in any query pair, including an empty-valued one.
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
    // url-crate / sqlx semantics: the authority ends at the first '/' or '?', and the userinfo
    // ends at the LAST '@' of the authority. Fragments, backslashes and a raw '@' inside the
    // userinfo are ambiguous between parsers, so they are refused.
    if rest.contains(['#', '\\']) {
        return Err(bad());
    }
    let split = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(split);
    let (mut username, mut password) = (None, None);
    let authority = match authority.rfind('@') {
        Some(at) => {
            let info = &authority[..at];
            if info.contains('@') {
                return Err(bad());
            }
            let (user, pass) = match info.split_once(':') {
                Some((user, pass)) => (user, Some(pass)),
                None => (info, None),
            };
            username = Some(percent_decode(user));
            password = pass.map(percent_decode);
            &authority[at + 1..]
        }
        None => authority,
    };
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
        Some(port) if !port.is_empty() => Some(u32::from(port.parse::<u16>().map_err(|_| bad())?)),
        _ => None,
    };
    let (path, query) = match tail.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (tail, None),
    };
    let database = path.strip_prefix('/').unwrap_or("");
    // An escaped host or database name could be decoded differently by the consumer.
    if host.contains('%') || database.contains(['/', '%']) {
        return Err(bad());
    }
    // Any '?' counts, even an empty one or an empty-valued pair such as `?host=`.
    let has_query = query.is_some();
    let query_text = query.unwrap_or("");
    Ok(DbUrl {
        driver: driver.to_owned(),
        username,
        password,
        host: (!host.is_empty()).then(|| host.to_owned()),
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

/// Database name -> the one port the dev compose publishes it on (`infra/dev/compose.yaml`:
/// postgres 54329, postgres-test 54330); the same table as `tools/native-dev-runtime.mjs`.
/// `openvietgis` is also the production default name, so the port is what makes a target the
/// dev compose cluster: a tunnel to a real server on another port is refused.
pub const DATABASE_PORTS: [(&str, u32); 3] = [
    ("openvietgis", 54329),
    ("openvietgis_dev", 54329),
    ("openvietgis_test", 54330),
];

/// libpq may take a host, host address or service from the environment, and an omitted port
/// from PGPORT; never depend on those for a guarded target.
pub fn assert_no_libpq_overrides(
    action: &str,
    url: &DbUrl,
    get: &dyn Fn(&str) -> Option<String>,
) -> Result<(), String> {
    let set = |key: &str| get(key).is_some_and(|value| !value.is_empty());
    if ["PGHOST", "PGHOSTADDR", "PGSERVICE", "PGSERVICEFILE"]
        .iter()
        .any(|key| set(key))
        || (url.port.is_none() && set("PGPORT"))
    {
        return Err(format!(
            "Refusing {action} with libpq destination overrides"
        ));
    }
    Ok(())
}

/// Extra guard for reset, any `downgrade` and any drop: an explicit dev compose port plus
/// `OVG_ALLOW_DESTRUCTIVE_RESET=<database>@<port>` that equals the target exactly.
pub fn assert_destructive_allowed(
    url: &DbUrl,
    get: &dyn Fn(&str) -> Option<String>,
) -> Result<(), String> {
    let database = url.database.as_deref().unwrap_or("");
    let compose_port = DATABASE_PORTS
        .iter()
        .find_map(|(name, port)| (*name == database).then_some(*port));
    let Some(port) = url.port.filter(|port| Some(*port) == compose_port) else {
        return Err(format!(
            "Refusing reset: {database} is only resettable on its dev compose port ({})",
            compose_port.map_or("none".to_owned(), |port| port.to_string())
        ));
    };
    confirm_destructive(database, port, get)
}

/// Scratch databases of the SPEC 085 PostGIS suites (spec085_migration_runner and the
/// project round trip downgrade an empty database): `ovg085_scratch_<name>` on the dev test
/// compose port only, no query parameters, and the same exact confirmation and CI opt-in as
/// every other destructive action.
pub const SCRATCH_DATABASE_PREFIX: &str = "ovg085_scratch_";
pub const SCRATCH_PORT: u32 = 54330;

pub fn assert_scratch_destructive_allowed(
    url: &DbUrl,
    get: &dyn Fn(&str) -> Option<String>,
) -> Result<(), String> {
    let database = url.database.as_deref().unwrap_or("");
    let suffix = database.strip_prefix(SCRATCH_DATABASE_PREFIX).unwrap_or("");
    let name_ok = !suffix.is_empty()
        && suffix.len() <= 40
        && suffix
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_');
    if !matches!(url.driver.as_str(), "postgresql" | "postgresql+psycopg")
        || url.has_query
        || !matches!(url.host.as_deref(), Some("localhost" | "127.0.0.1"))
        || !name_ok
    {
        return Err(format!(
            "Refusing reset: a scratch database must be a plain loopback URL naming {SCRATCH_DATABASE_PREFIX}<name> (lower-case letters, digits, underscore)"
        ));
    }
    if url.port != Some(SCRATCH_PORT) {
        return Err(format!(
            "Refusing reset: scratch databases live on the dev test compose port ({SCRATCH_PORT})"
        ));
    }
    confirm_destructive(database, SCRATCH_PORT, get)
}

/// CI opt-in and the exact `OVG_ALLOW_DESTRUCTIVE_RESET=<database>@<port>` confirmation.
fn confirm_destructive(
    database: &str,
    port: u32,
    get: &dyn Fn(&str) -> Option<String>,
) -> Result<(), String> {
    // A confirmation variable exported in a CI job (or inherited from a shared runner
    // environment) must not be enough on its own: CI also needs an explicit opt-in.
    let in_ci =
        get("CI").is_some_and(|value| matches!(value.to_ascii_lowercase().as_str(), "true" | "1"));
    if in_ci && get("OVG_ALLOW_DESTRUCTIVE_RESET_IN_CI").as_deref() != Some("1") {
        return Err(
            "Refusing reset in CI (CI=true): also set OVG_ALLOW_DESTRUCTIVE_RESET_IN_CI=1 if this job really owns the database"
                .to_owned(),
        );
    }
    let expected = format!("{database}@{port}");
    if get("OVG_ALLOW_DESTRUCTIVE_RESET").as_deref() != Some(expected.as_str()) {
        return Err(format!(
            "Refusing reset: set OVG_ALLOW_DESTRUCTIVE_RESET={expected} to confirm this destructive action"
        ));
    }
    Ok(())
}

/// Environment for the schema runner: the validated owner URL and environment replace any
/// inherited values (as `native-dev-runtime.mjs` passes `owner.href`).
pub fn pinned_environment(
    base: &BTreeMap<String, String>,
    environment: &str,
    owner_url: &str,
    database_url: &str,
) -> BTreeMap<String, String> {
    let mut out = base.clone();
    for (key, value) in [
        ("OPENVIETGIS_ENVIRONMENT", environment),
        ("OPENVIETGIS_MIGRATION_DATABASE_URL", owner_url),
        ("OPENVIETGIS_DATABASE_URL", database_url),
    ] {
        out.insert(key.to_owned(), value.to_owned());
    }
    out
}

/// An executable chosen by an environment variable must be an absolute path.
pub fn env_executable(
    environment: &BTreeMap<String, String>,
    key: &str,
) -> Result<Option<PathBuf>, String> {
    match environment.get(key).filter(|value| !value.is_empty()) {
        None => Ok(None),
        Some(value) if Path::new(value).is_absolute() => Ok(Some(PathBuf::from(value))),
        Some(_) => Err(format!("Refusing relative executable path in {key}")),
    }
}

pub fn build_test_environment(
    environ: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    let database_url = environ
        .get("OPENVIETGIS_TEST_DATABASE_URL")
        .map_or(DEFAULT_TEST_DATABASE_URL, String::as_str)
        .to_owned();
    assert_safe_test_target(&database_url)?;
    assert_no_libpq_overrides("tests", &parse_url(&database_url)?, &|key| {
        environ.get(key).cloned()
    })?;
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

fn migrate_binary(environment: &BTreeMap<String, String>, root: &Path) -> Result<PathBuf, String> {
    Ok(env_executable(environment, "OVG_MIGRATE_BIN")?
        .unwrap_or_else(|| root.join("target/debug/ovg-migrate")))
}

/// Run the native schema runner with `args` against the environment's owner URL. The
/// environment must come from `pinned_environment`/`build_test_environment`; libpq `PG*`
/// variables are never passed on. Every `downgrade`/`drop` re-checks the destructive guard
/// against the URL the runner will actually use.
pub fn run_migrate(
    environment: &BTreeMap<String, String>,
    root: &Path,
    args: &[&str],
) -> Result<(), String> {
    let binary = migrate_binary(environment, root)?;
    let mut destructive_database = None;
    if args.iter().any(|arg| matches!(*arg, "downgrade" | "drop")) {
        let get = |key: &str| environment.get(key).cloned();
        let owner = get("OPENVIETGIS_MIGRATION_DATABASE_URL")
            .ok_or_else(|| "Refusing reset without an owner database URL".to_owned())?;
        assert_safe_target(&get("OPENVIETGIS_ENVIRONMENT").unwrap_or_default(), &owner)?;
        let url = parse_url(&owner)?;
        assert_no_libpq_overrides("reset", &url, &get)?;
        assert_destructive_allowed(&url, &get)?;
        destructive_database = url.database.clone();
    }
    let mut full: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    if let Some(database) = destructive_database {
        // ovg-migrate (lane 02) wants the database named again for an applied downgrade.
        full.extend(["--allow-destructive".to_owned(), database]);
    }
    let status = Command::new(&binary)
        .args(&full)
        .current_dir(root)
        .env_clear()
        .envs(
            environment
                .iter()
                .filter(|(key, _)| !key.to_ascii_uppercase().starts_with("PG")),
        )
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

/// Core migrations to head only.
pub fn migrate_up_core(environment: &BTreeMap<String, String>, root: &Path) -> Result<(), String> {
    run_migrate(environment, root, &MIGRATE_UP_CORE)
}

/// Core migrations to head, then the official module migrations.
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

/// Start the native API against the isolated database. With no child command,
/// readiness itself is the check and the native API binary is required.
fn with_native_e08(
    command: Option<&[String]>,
    environment: &BTreeMap<String, String>,
    root: &Path,
) -> Result<i32, String> {
    let binary =
        env_executable(environment, "OPENVIETGIS_RUST_TEST_BINARY")?.unwrap_or_else(|| {
            root.join(format!(
                "target/debug/openvietgis-api-rust{}",
                std::env::consts::EXE_SUFFIX
            ))
        });
    if !binary.is_file() {
        let command = command.ok_or("Native API binary is required to probe the runtime role")?;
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
            let Some(command) = command else {
                return Ok(0);
            };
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
    let Some(first) = rest.first() else {
        eprintln!("RuntimeError: A test command or --probe-runtime is required");
        return 1;
    };
    let command = if first == "--probe-runtime" {
        if rest.len() != 1 {
            eprintln!("RuntimeError: --probe-runtime does not take a test command");
            return 1;
        }
        None
    } else {
        Some(rest)
    };
    let current: BTreeMap<String, String> = std::env::vars().collect();
    let outcome = (|| -> Result<i32, String> {
        // build_test_environment already pins ENVIRONMENT=test and the validated owner URL.
        let environment = build_test_environment(&current)?;
        let root = repo_root(None)?;
        migrate_up(&environment, &root)?;
        with_native_e08(command, &environment, &root)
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
    fn runtime_probe_requires_the_native_binary() {
        // A regular file cannot contain the default API binary path.
        let root = std::env::current_exe().unwrap();
        let result = with_native_e08(None, &env(&[]), &root).unwrap_err();
        assert_eq!(
            result,
            "Native API binary is required to probe the runtime role"
        );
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
        assert!(
            url.has_query,
            "any query pair counts, even empty-valued ones"
        );
        assert!(parse_url("localhost/db").is_err());
        assert!(parse_url("postgresql+psycopg://h:notaport/db").is_err());
        assert!(parse_url("postgresql+psycopg://h:70000/db").is_err());
    }

    #[test]
    fn parser_splits_userinfo_at_the_last_at_sign_like_the_url_crate() {
        // The consumer would connect to `evil.example`; a first-`@` split would see localhost.
        let url = parse_url("postgresql+psycopg://u:p@localhost@evil.example/openvietgis_test");
        assert!(url.is_err(), "raw '@' inside the userinfo is refused");
        let url =
            parse_url("postgresql+psycopg://u:p%40x@localhost:54330/openvietgis_test").unwrap();
        assert_eq!(url.password.as_deref(), Some("p@x"));
        assert_eq!(url.host.as_deref(), Some("localhost"));
        // A '@' after the authority is part of the path/query, never of the userinfo.
        assert!(parse_url("postgresql+psycopg://localhost/db@evil")
            .unwrap()
            .username
            .is_none());
        for odd in [
            "postgresql+psycopg://localhost/db#frag",
            "postgresql+psycopg://localhost\\@evil/db",
            "postgresql+psycopg://lo%63alhost/db",
            "postgresql+psycopg://localhost/openvietgis%5Ftest",
        ] {
            assert!(parse_url(odd).is_err(), "{odd}");
        }
    }

    #[test]
    fn empty_valued_query_pairs_are_refused() {
        for target in [
            "postgresql+psycopg://u:p@localhost:54330/openvietgis_test?host=",
            "postgresql+psycopg://u:p@localhost:54330/openvietgis_test?",
            "postgresql+psycopg://u:p@localhost:54330/openvietgis_test?service",
        ] {
            let error = build_test_environment(&env(&[("OPENVIETGIS_TEST_DATABASE_URL", target)]))
                .unwrap_err();
            assert!(error.starts_with("Refusing"), "{target}: {error}");
        }
    }

    #[test]
    fn test_path_refuses_libpq_environment_overrides() {
        for (key, value) in [
            ("PGHOST", "live.example.com"),
            ("PGHOSTADDR", "192.0.2.1"),
            ("PGSERVICE", "live"),
            ("PGSERVICEFILE", "/tmp/pg_service.conf"),
        ] {
            let error = build_test_environment(&env(&[(key, value)])).unwrap_err();
            assert!(
                error.starts_with("Refusing tests with libpq"),
                "{key}: {error}"
            );
        }
        // PGPORT only matters when the URL leaves the port out.
        let portless = "postgresql+psycopg://u:p@localhost/openvietgis_test";
        let error = build_test_environment(&env(&[
            ("OPENVIETGIS_TEST_DATABASE_URL", portless),
            ("PGPORT", "5433"),
        ]))
        .unwrap_err();
        assert!(error.starts_with("Refusing tests with libpq"), "{error}");
        build_test_environment(&env(&[("PGPORT", "5433")])).unwrap();
    }

    fn destructive_get(confirm: Option<&'static str>) -> impl Fn(&str) -> Option<String> {
        move |key: &str| {
            (key == "OVG_ALLOW_DESTRUCTIVE_RESET")
                .then(|| confirm.map(str::to_owned))
                .flatten()
        }
    }

    #[test]
    fn destructive_actions_refuse_a_tunnel_to_localhost_5433() {
        // `openvietgis` is also the production database name: a port-forward to a real
        // server on localhost must not be resettable, even with a matching confirmation.
        let url = parse_url("postgresql+psycopg://o:p@localhost:5433/openvietgis").unwrap();
        let error = assert_destructive_allowed(&url, &destructive_get(Some("openvietgis@5433")))
            .unwrap_err();
        assert!(error.starts_with("Refusing reset"), "{error}");
        let portless = parse_url("postgresql+psycopg://o:p@localhost/openvietgis").unwrap();
        assert!(
            assert_destructive_allowed(&portless, &destructive_get(Some("openvietgis@5432")))
                .is_err()
        );
    }

    #[test]
    fn destructive_actions_in_ci_need_an_explicit_opt_in() {
        let url = parse_url("postgresql+psycopg://o:p@127.0.0.1:54330/openvietgis_test").unwrap();
        let get = |ci: Option<&'static str>, opt_in: Option<&'static str>| {
            move |key: &str| match key {
                "OVG_ALLOW_DESTRUCTIVE_RESET" => Some("openvietgis_test@54330".to_owned()),
                "CI" => ci.map(str::to_owned),
                "OVG_ALLOW_DESTRUCTIVE_RESET_IN_CI" => opt_in.map(str::to_owned),
                _ => None,
            }
        };
        for ci in ["true", "TRUE", "1"] {
            let error = assert_destructive_allowed(&url, &get(Some(ci), None)).unwrap_err();
            assert!(error.starts_with("Refusing reset in CI"), "{ci}: {error}");
            assert!(assert_destructive_allowed(&url, &get(Some(ci), Some("0"))).is_err());
            assert_destructive_allowed(&url, &get(Some(ci), Some("1"))).unwrap();
        }
        assert_destructive_allowed(&url, &get(None, None)).unwrap();
        assert_destructive_allowed(&url, &get(Some("false"), None)).unwrap();
    }

    #[test]
    fn destructive_actions_need_the_exact_confirmation() {
        let url = parse_url("postgresql+psycopg://o:p@127.0.0.1:54330/openvietgis_test").unwrap();
        for confirm in [
            None,
            Some(""),
            Some("openvietgis_test"),
            Some("openvietgis_test@54329"),
            Some("openvietgis@54330"),
            Some("openvietgis_test@54330 "),
            Some("true"),
        ] {
            let error = assert_destructive_allowed(&url, &destructive_get(confirm)).unwrap_err();
            assert!(error.starts_with("Refusing reset"), "{confirm:?}: {error}");
        }
        assert_destructive_allowed(&url, &destructive_get(Some("openvietgis_test@54330"))).unwrap();
        let dev = parse_url("postgresql+psycopg://o:p@localhost:54329/openvietgis").unwrap();
        assert_destructive_allowed(&dev, &destructive_get(Some("openvietgis@54329"))).unwrap();
    }

    #[test]
    fn schema_runner_refuses_downgrade_without_the_guard_and_pins_nothing_inherited() {
        let root = Path::new(".");
        let base = env(&[("OPENVIETGIS_ENVIRONMENT", "production")]);
        let pinned = pinned_environment(
            &base,
            "development",
            "postgresql+psycopg://o:p@localhost:5433/openvietgis",
            "postgresql+psycopg://o:p@localhost:5433/openvietgis",
        );
        assert_eq!(pinned["OPENVIETGIS_ENVIRONMENT"], "development");
        for args in [
            &MIGRATE_DOWN_BASE[..],
            &["modules", "downgrade", "--apply"][..],
        ] {
            let error = run_migrate(&pinned, root, args).unwrap_err();
            assert!(error.starts_with("Refusing reset"), "{error}");
        }
    }

    #[test]
    fn executable_overrides_must_be_absolute() {
        let relative = env(&[("OVG_MIGRATE_BIN", "target/evil/ovg-migrate")]);
        assert!(run_migrate(&relative, Path::new("."), &MIGRATE_UP_CORE)
            .unwrap_err()
            .starts_with("Refusing relative executable path"));
        assert_eq!(env_executable(&env(&[]), "OVG_MIGRATE_BIN").unwrap(), None);
        #[cfg(unix)]
        assert!(
            env_executable(&env(&[("OVG_PSQL_BIN", "/usr/bin/psql")]), "OVG_PSQL_BIN")
                .unwrap()
                .is_some()
        );
    }
}
