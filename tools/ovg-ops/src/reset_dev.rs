//! Native `tools/reset_dev.py` (`reset-dev`): downgrade the local development/test
//! database to base and re-apply head, after refusing every non-local or ambiguous target.
//! Settings come from the same `OPENVIETGIS_*` variables the Python `Settings` read.
//!
//! shortcut: no `.env` file loading and no validation of the unrelated secret settings
//! pydantic required; add them if reset must run from a `.env` alone.
//!
//! UNVERIFIED: not compiled or run.

use crate::fsutil::repo_root;
use crate::testdb::{
    assert_destructive_allowed, assert_no_libpq_overrides, assert_safe_target, migrate_down_base,
    migrate_up_core, parse_url, pinned_environment,
};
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
    assert_no_libpq_overrides("reset", &migration, get)?;
    // `openvietgis` is also the production default name: only the dev compose port for that
    // database, named exactly in OVG_ALLOW_DESTRUCTIVE_RESET, may be reset.
    assert_destructive_allowed(&migration, get)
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
        // The runner gets the validated owner URL and environment, never the inherited ones.
        let pinned = pinned_environment(
            &current,
            &settings.environment,
            &migration,
            &settings.database_url,
        );
        migrate_down_base(&pinned, &root)?;
        migrate_up_core(&pinned, &root)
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

    fn confirm(value: &'static str) -> impl Fn(&str) -> Option<String> {
        move |key: &str| (key == "OVG_ALLOW_DESTRUCTIVE_RESET").then(|| value.to_owned())
    }

    #[test]
    fn accepts_distinct_credentials_for_same_local_target_with_exact_confirmation() {
        assert_safe_reset(
            "test",
            "postgresql+psycopg://runtime:dummy@localhost:54330/openvietgis_test",
            "postgresql+psycopg://owner:dummy@localhost:54330/openvietgis_test",
            &confirm("openvietgis_test@54330"),
        )
        .unwrap();
        assert_safe_reset(
            "development",
            "postgresql+psycopg://runtime:dummy@127.0.0.1:54329/openvietgis_dev",
            "postgresql+psycopg://owner:dummy@127.0.0.1:54329/openvietgis_dev",
            &confirm("openvietgis_dev@54329"),
        )
        .unwrap();
    }

    #[test]
    fn refuses_reset_without_or_with_the_wrong_confirmation() {
        let url = "postgresql+psycopg://owner:dummy@localhost:54330/openvietgis_test";
        for wrong in [
            "",
            "openvietgis_test",
            "openvietgis_test@54329",
            "openvietgis@54330",
        ] {
            let error = assert_safe_reset("test", url, url, &confirm(wrong)).unwrap_err();
            assert!(error.starts_with("Refusing reset"), "{wrong}: {error}");
        }
        let error = assert_safe_reset("test", url, url, &none).unwrap_err();
        assert!(
            error.contains("OVG_ALLOW_DESTRUCTIVE_RESET=openvietgis_test@54330"),
            "{error}"
        );
    }

    #[test]
    fn refuses_a_tunnel_to_a_real_server_on_localhost() {
        // SSH port-forward of production Postgres: same host, same default database name.
        for url in [
            "postgresql+psycopg://owner:dummy@localhost:5433/openvietgis",
            "postgresql+psycopg://owner:dummy@127.0.0.1:5432/openvietgis",
            "postgresql+psycopg://owner:dummy@localhost/openvietgis",
            // right database name on the other compose port
            "postgresql+psycopg://owner:dummy@localhost:54330/openvietgis",
            "postgresql+psycopg://owner:dummy@localhost:54329/openvietgis_test",
        ] {
            let port = parse_url(url)
                .unwrap()
                .port
                .map_or(String::new(), |p| p.to_string());
            let wrong = format!("{}@{port}", parse_url(url).unwrap().database.unwrap());
            let get =
                move |key: &str| (key == "OVG_ALLOW_DESTRUCTIVE_RESET").then(|| wrong.clone());
            let error = assert_safe_reset("development", url, url, &get).unwrap_err();
            assert!(error.starts_with("Refusing reset"), "{url}: {error}");
        }
    }

    #[test]
    fn rejects_libpq_host_override() {
        let url = "postgresql+psycopg://owner:dummy@localhost:54330/openvietgis_test";
        let get = |key: &str| match key {
            "PGHOST" => Some("live.example.com".to_owned()),
            "OVG_ALLOW_DESTRUCTIVE_RESET" => Some("openvietgis_test@54330".to_owned()),
            _ => None,
        };
        assert!(assert_safe_reset("test", url, url, &get).is_err());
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
