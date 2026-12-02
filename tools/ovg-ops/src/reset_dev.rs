//! Native `tools/reset_dev.py` (`reset-dev`): downgrade the local development/test
//! database to base and re-apply head, after refusing every non-local or ambiguous target.
//! Settings come from the same `OPENVIETGIS_*` variables the Python `Settings` read.
//!
//! shortcut: no `.env` file loading and no validation of the unrelated secret settings
//! pydantic required; add them if reset must run from a `.env` alone.
//!
//! UNVERIFIED: not compiled or run.

use crate::fsutil::repo_root;
use crate::testdb::{assert_safe_target, migrate_down_base, migrate_up_core, parse_url};
use std::collections::BTreeMap;

/// The database-related subset of `openvietgis_api.config.Settings`.
pub struct Settings {
    pub environment: String,
    pub database_url: String,
    migration_database_url: Option<String>,
    runtime_database_url: Option<String>,
}

impl Settings {
    pub fn from_env(get: &dyn Fn(&str) -> Option<String>) -> Result<Settings, String> {
        let non_empty = |key: &str| get(key).filter(|value| !value.is_empty());
        let environment = non_empty("OPENVIETGIS_ENVIRONMENT")
            .filter(|value| matches!(value.as_str(), "development" | "test" | "production"))
            .ok_or_else(|| {
                "OPENVIETGIS_ENVIRONMENT must be development, test or production".to_owned()
            })?;
        let database_url = non_empty("OPENVIETGIS_DATABASE_URL")
            .ok_or_else(|| "OPENVIETGIS_DATABASE_URL is required".to_owned())?;
        Ok(Settings {
            environment,
            database_url,
            migration_database_url: non_empty("OPENVIETGIS_MIGRATION_DATABASE_URL"),
            runtime_database_url: non_empty("OPENVIETGIS_RUNTIME_DATABASE_URL"),
        })
    }

    pub fn migration_db_url(&self) -> Result<String, String> {
        if self.environment == "production" && self.migration_database_url.is_none() {
            return Err("Production migrations require an explicit owner database URL".to_owned());
        }
        Ok(self
            .migration_database_url
            .clone()
            .unwrap_or_else(|| self.database_url.clone()))
    }

    pub fn runtime_db_url(&self) -> Result<String, String> {
        let runtime = self.runtime_database_url.clone().ok_or_else(|| {
            "An explicit non-privileged runtime database URL is required".to_owned()
        })?;
        let migration = if self.environment == "production" {
            self.migration_database_url.clone()
        } else {
            Some(self.migration_db_url()?)
        };
        if migration.as_deref() == Some(runtime.as_str()) {
            return Err("Runtime and migration database credentials must be distinct".to_owned());
        }
        Ok(runtime)
    }
}

/// Every refusal `reset_dev.main` applied before touching the migration runner.
pub fn assert_safe_reset(
    environment: &str,
    database_url: &str,
    migration_url: &str,
    get: &dyn Fn(&str) -> Option<String>,
) -> Result<(), String> {
    // The runner connects to the migration URL, not necessarily the application URL:
    // validate both and refuse a separate destination even if it looks development-like.
    assert_safe_target(environment, database_url)?;
    assert_safe_target(environment, migration_url)?;
    let application = parse_url(database_url)?;
    let migration = parse_url(migration_url)?;
    if (
        &application.host,
        application.port.unwrap_or(5432),
        &application.database,
    ) != (
        &migration.host,
        migration.port.unwrap_or(5432),
        &migration.database,
    ) {
        return Err(
            "Refusing reset when application and migration database targets differ".to_owned(),
        );
    }
    // libpq may take a host address or service from the environment, and an omitted port
    // from PGPORT; never depend on those for destructive commands.
    let set = |key: &str| get(key).is_some_and(|value| !value.is_empty());
    if ["PGHOSTADDR", "PGSERVICE", "PGSERVICEFILE"]
        .iter()
        .any(|key| set(key))
        || (migration.port.is_none() && set("PGPORT"))
    {
        return Err("Refusing reset with libpq destination overrides".to_owned());
    }
    Ok(())
}

pub fn run(_rest: &[String]) -> i32 {
    let current: BTreeMap<String, String> = std::env::vars().collect();
    let get = |key: &str| current.get(key).cloned();
    let outcome = (|| -> Result<(), String> {
        let settings = Settings::from_env(&get)?;
        let migration = settings.migration_db_url()?;
        assert_safe_reset(
            &settings.environment,
            &settings.database_url,
            &migration,
            &get,
        )?;
        let root = repo_root(None)?;
        migrate_down_base(&current, &root)?;
        migrate_up_core(&current, &root)
    })();
    match outcome {
        Ok(()) => {
            println!("Development foundation data reset and migrations reapplied.");
            0
        }
        Err(error) => {
            eprintln!("RuntimeError: {error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn accepts_only_documented_local_reset_databases() {
        for database in ["openvietgis", "openvietgis_dev", "openvietgis_test"] {
            assert_safe_target(
                "development",
                &format!("postgresql+psycopg://user:pass@localhost:54329/{database}"),
            )
            .unwrap();
        }
    }

    #[test]
    fn rejects_unsafe_targets() {
        for (environment, url) in [
            (
                "production",
                "postgresql+psycopg://user:pass@localhost/openvietgis",
            ),
            (
                "development",
                "postgresql+psycopg://user:pass@db.example.com/openvietgis",
            ),
            (
                "test",
                "postgresql+psycopg://user:pass@localhost/customer_prod",
            ),
            (
                "test",
                "postgresql+psycopg://u:p@localhost/openvietgis_test?dbname=customer_prod",
            ),
            (
                "test",
                "postgresql+psycopg://u:p@localhost/openvietgis_test?host=live.example.com",
            ),
            (
                "test",
                "postgresql+psycopg://u:p@localhost/openvietgis_test?hostaddr=192.0.2.1",
            ),
            (
                "test",
                "postgresql+psycopg://u:p@localhost/openvietgis_test?service=live",
            ),
            ("test", "mysql://u:p@localhost/openvietgis_test"),
            (
                "development",
                "postgresql+psycopg://user:pass@localhost/openvietgis_prod",
            ),
            (
                "test",
                "postgresql+psycopg://user:pass@localhost/openvietgis_customer_live",
            ),
            (
                "development",
                "postgresql+psycopg://user:pass@localhost/openvietgis_dev_live",
            ),
            (
                "test",
                "postgresql+psycopg://user:pass@localhost/openvietgis2",
            ),
        ] {
            let error = assert_safe_target(environment, url).unwrap_err();
            assert!(error.starts_with("Refusing reset"), "{url}: {error}");
        }
    }

    #[test]
    fn rejects_actual_migration_destination_before_the_runner() {
        let application = "postgresql+psycopg://runtime:dummy@localhost:54329/openvietgis";
        for (migration, override_key) in [
            (
                "postgresql+psycopg://owner:dummy@example.test/openvietgis",
                None,
            ),
            (
                "postgresql+psycopg://owner:dummy@localhost:54329/customer_prod",
                None,
            ),
            (
                "postgresql+psycopg://owner:dummy@localhost:54329/openvietgis?hostaddr=192.0.2.1",
                None,
            ),
            (
                "postgresql+psycopg://owner:dummy@localhost:54330/openvietgis",
                None,
            ),
            (
                "postgresql+psycopg://owner:dummy@localhost:54329/openvietgis_test",
                None,
            ),
            (
                "postgresql+psycopg://owner:dummy@localhost:54329/openvietgis",
                Some("PGHOSTADDR"),
            ),
            (
                "postgresql+psycopg://owner:dummy@localhost:54329/openvietgis",
                Some("PGSERVICE"),
            ),
            (
                "postgresql+psycopg://owner:dummy@localhost:54329/openvietgis",
                Some("PGSERVICEFILE"),
            ),
        ] {
            let get = |key: &str| override_key.filter(|k| *k == key).map(|_| "x".to_owned());
            let error = assert_safe_reset("development", application, migration, &get).unwrap_err();
            assert!(error.starts_with("Refusing reset"), "{migration}: {error}");
        }
    }

    #[test]
    fn accepts_distinct_credentials_for_same_local_target() {
        assert_safe_reset(
            "test",
            "postgresql+psycopg://runtime:dummy@localhost:54330/openvietgis_test",
            "postgresql+psycopg://owner:dummy@localhost:54330/openvietgis_test",
            &none,
        )
        .unwrap();
    }

    #[test]
    fn refuses_implicit_port_override() {
        let get = |key: &str| (key == "PGPORT").then(|| "54399".to_owned());
        let error = assert_safe_reset(
            "development",
            "postgresql+psycopg://runtime:dummy@localhost/openvietgis",
            "postgresql+psycopg://owner:dummy@localhost/openvietgis",
            &get,
        )
        .unwrap_err();
        assert!(error.starts_with("Refusing reset"));
    }

    #[test]
    fn settings_require_distinct_runtime_credentials() {
        let settings = Settings {
            environment: "test".to_owned(),
            database_url: "postgresql+psycopg://o:p@localhost/openvietgis_test".to_owned(),
            migration_database_url: None,
            runtime_database_url: Some(
                "postgresql+psycopg://o:p@localhost/openvietgis_test".to_owned(),
            ),
        };
        assert!(settings.runtime_db_url().is_err());
    }
}
