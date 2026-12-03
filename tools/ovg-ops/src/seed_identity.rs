//! Native `tools/seed_identity_e2e.py` (`seed-identity-e2e [--uninitialized]`): flips the
//! installation marker in the dedicated test database for the identity E2E runs.
//!
//! The UPDATE runs through `psql` (std process, password via PGPASSWORD) so no async
//! database dependency is needed. The only interpolated values are a boolean literal and a
//! client-generated UTC timestamp, both emitted as safely quoted literals.
//!
//! shortcut: `psql` must be on PATH (override with OVG_PSQL_BIN); swap for sqlx if the CLI
//! should not depend on the PostgreSQL client tools.
//!
//! UNVERIFIED: not compiled or run.

use crate::args;
use crate::reset_dev::Settings;
use crate::testdb::{assert_safe_test_target, env_executable, parse_url, DbUrl};
use std::collections::BTreeMap;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn assert_safe_seed_target(
    environment: &str,
    migration_url: &str,
    runtime_url: &str,
) -> Result<(), String> {
    if environment != "test" {
        return Err("Refusing identity E2E seed outside test environment".to_owned());
    }
    assert_safe_test_target(migration_url)?;
    assert_safe_test_target(runtime_url)?;
    let migration = parse_url(migration_url)?;
    let runtime = parse_url(runtime_url)?;
    // Same pin as native-dev-runtime.mjs: only the dev compose test cluster.
    if migration.port != Some(54330) || runtime.port != Some(54330) {
        return Err("Refusing identity E2E seed outside the dev compose test port".to_owned());
    }
    if (&migration.host, migration.port, &migration.database)
        != (&runtime.host, runtime.port, &runtime.database)
    {
        return Err("Refusing identity E2E seed for mismatched test database targets".to_owned());
    }
    if migration.username.as_deref().unwrap_or("").is_empty()
        || migration.username == runtime.username
        || runtime.username.as_deref() != Some("openvietgis_runtime")
    {
        return Err("Refusing identity E2E seed without distinct runtime role".to_owned());
    }
    Ok(())
}

/// (year, month, day) from days since 1970-01-01 (proleptic Gregorian, Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// `YYYY-MM-DD HH:MM:SS.ffffff+00` for a Unix time in microseconds.
fn format_utc(micros: i64) -> String {
    let seconds = micros.div_euclid(1_000_000);
    let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
    let in_day = seconds.rem_euclid(86_400);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}.{:06}+00",
        in_day / 3600,
        in_day % 3600 / 60,
        in_day % 60,
        micros.rem_euclid(1_000_000)
    )
}

fn sql_literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// The Python statement, with `:now` / `:uninitialized` bound as literals.
pub fn update_sql(uninitialized: bool, now: &str) -> String {
    let flag = if uninitialized { "true" } else { "false" };
    let now = format!("{}::timestamptz", sql_literal(now));
    format!(
        "UPDATE platform.installation_state\n\
         SET initialized_at = CASE WHEN {flag} THEN NULL\n\
                 ELSE COALESCE(initialized_at, {now}) END,\n\
             initial_organization_id = CASE WHEN {flag} THEN NULL\n\
                 ELSE initial_organization_id END,\n\
             initialized_by_user_id = CASE WHEN {flag} THEN NULL\n\
                 ELSE initialized_by_user_id END,\n\
             updated_at = {now}\n\
         WHERE singleton_key = 'installation'"
    )
}

pub fn psql_execute(url: &DbUrl, sql: &str) -> Result<(), String> {
    let current: BTreeMap<String, String> = std::env::vars().collect();
    let program = env_executable(&current, "OVG_PSQL_BIN")?.map_or_else(
        || "psql".to_owned(),
        |path| path.to_string_lossy().into_owned(),
    );
    let mut command = Command::new(&program);
    command.args(["-X", "-q", "-v", "ON_ERROR_STOP=1"]);
    if let Some(host) = &url.host {
        command.args(["-h", host]);
    }
    if let Some(port) = url.port {
        command.args(["-p", &port.to_string()]);
    }
    if let Some(user) = &url.username {
        command.args(["-U", user]);
    }
    if let Some(database) = &url.database {
        command.args(["-d", database]);
    }
    // Never let ambient libpq settings (any PG* variable) redirect the write.
    for key in current
        .keys()
        .filter(|key| key.to_ascii_uppercase().starts_with("PG"))
    {
        command.env_remove(key);
    }
    if let Some(password) = &url.password {
        command.env("PGPASSWORD", password);
    }
    let output = command
        .args(["-c", sql])
        .output()
        .map_err(|error| format!("cannot start {program}: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        // psql errors never echo the password; the SQL has no secrets either.
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

/// `main(uninitialized=...)` with the database write injected, so refusals are testable.
pub fn seed(
    settings: &Settings,
    uninitialized: bool,
    now_micros: i64,
    execute: &mut dyn FnMut(&DbUrl, &str) -> Result<(), String>,
) -> Result<(), String> {
    let migration_url = settings.migration_db_url()?;
    assert_safe_seed_target(
        &settings.environment,
        &migration_url,
        &settings.runtime_db_url()?,
    )?;
    execute(
        &parse_url(&migration_url)?,
        &update_sql(uninitialized, &format_utc(now_micros)),
    )?;
    let marker = if uninitialized {
        "uninitialized"
    } else {
        "initialized"
    };
    println!("E2E installation marker {marker} (dedicated test database only).");
    Ok(())
}

pub fn run(rest: &[String]) -> i32 {
    let parsed = match args::parse(rest, &[], &["uninitialized"]) {
        Ok(parsed) if parsed.positional.is_empty() => parsed,
        Ok(_) => {
            eprintln!("error: unrecognized arguments");
            return 2;
        }
        Err(error) => {
            eprintln!("error: {error}");
            return 2;
        }
    };
    let uninitialized = parsed.opt("uninitialized").is_some();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_micros() as i64);
    let outcome = Settings::from_env(&|key| std::env::var(key).ok())
        .and_then(|settings| seed(&settings, uninitialized, now, &mut psql_execute));
    match outcome {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("RuntimeError: {error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWNER: &str = "postgresql+psycopg://owner:password@localhost:54330/openvietgis_test";
    const RUNTIME: &str =
        "postgresql+psycopg://openvietgis_runtime:password@localhost:54330/openvietgis_test";

    fn settings(environment: &str, migration: &str, runtime: &str) -> Settings {
        // Settings fields beyond these are private to reset_dev; build through the env reader.
        let values = [
            ("OPENVIETGIS_ENVIRONMENT", environment),
            ("OPENVIETGIS_DATABASE_URL", migration),
            ("OPENVIETGIS_MIGRATION_DATABASE_URL", migration),
            ("OPENVIETGIS_RUNTIME_DATABASE_URL", runtime),
        ];
        Settings::from_env(&|key| {
            values
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| (*value).to_owned())
        })
        .unwrap()
    }

    #[test]
    fn unsafe_seed_never_connects() {
        let cases = [
            ("development", OWNER.to_owned(), RUNTIME.to_owned()),
            (
                "test",
                OWNER.replace("openvietgis_test", "openvietgis"),
                RUNTIME.to_owned(),
            ),
            (
                "test",
                OWNER.to_owned(),
                RUNTIME.replace("openvietgis_test", "openvietgis_dev"),
            ),
            (
                "test",
                OWNER.replace("localhost", "live.example.com"),
                RUNTIME.to_owned(),
            ),
            (
                "test",
                OWNER.to_owned(),
                RUNTIME.replace("localhost", "live.example.com"),
            ),
            ("test", OWNER.to_owned(), RUNTIME.replace("54330", "5432")),
            // both URLs on the same non-compose port (a tunnel to localhost:5433)
            (
                "test",
                OWNER.replace("54330", "5433"),
                RUNTIME.replace("54330", "5433"),
            ),
            (
                "test",
                OWNER.replace("54330", "54329"),
                RUNTIME.replace("54330", "54329"),
            ),
            // an empty-valued query pair is still a query
            ("test", format!("{OWNER}?host="), RUNTIME.to_owned()),
            (
                "test",
                OWNER.to_owned(),
                format!("{RUNTIME}?dbname=customer"),
            ),
            ("test", OWNER.to_owned(), OWNER.to_owned()),
            (
                "test",
                OWNER.to_owned(),
                RUNTIME.replace("openvietgis_runtime", "administrator"),
            ),
        ];
        for (environment, migration, runtime) in cases {
            for uninitialized in [false, true] {
                let mut connections = 0;
                let result = seed(
                    &settings(environment, &migration, &runtime),
                    uninitialized,
                    0,
                    &mut |_, _| {
                        connections += 1;
                        Ok(())
                    },
                );
                assert!(
                    result.is_err_and(|error| error.starts_with("Refusing")
                        || error.starts_with("Runtime and migration")),
                    "{environment} {migration} {runtime}"
                );
                assert_eq!(connections, 0);
            }
        }
    }

    #[test]
    fn dedicated_seed_target_allowed() {
        assert_safe_seed_target("test", OWNER, RUNTIME).unwrap();
        let mut statements = Vec::new();
        seed(
            &settings("test", OWNER, RUNTIME),
            true,
            1_000_000_000_000_000,
            &mut |_, sql| {
                statements.push(sql.to_owned());
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(statements.len(), 1);
        assert!(statements[0].contains("CASE WHEN true THEN NULL"));
        assert!(statements[0].contains("'2001-09-09 01:46:40.000000+00'::timestamptz"));
    }

    #[test]
    fn civil_dates_follow_the_gregorian_calendar() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(11_574), (2001, 9, 9));
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
        assert_eq!(
            format_utc(1_700_000_000_123_456),
            "2023-11-14 22:13:20.123456+00"
        );
    }
}
