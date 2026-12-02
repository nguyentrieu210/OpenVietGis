//! SPEC 085 official-module schema initialisation on the native runner (UNVERIFIED:
//! not compiled or run yet). Replaces `tools/migrate_official_modules.py` and each
//! module's `migrate.py`.
//!
//! A module takes part when it has a `manifest.json` and a `migrations/sql` history.
//! It runs as its own transaction on its own version table `public.alembic_version_<key>`
//! (the table Alembic's module `env.py` used, so an existing database continues
//! where it is), after the Core extension-lifecycle contract it builds on exists.

use std::path::{Path, PathBuf};

use sqlx::PgConnection;

use super::{
    load_verified, run_with_version_table, validate_table_name, Direction, MigrationError, Policy,
    Report, Result, Target, VersionTable,
};

pub const SQL_SUBDIR: &str = "migrations/sql";
const VERSION_TABLE_PREFIX: &str = "alembic_version_";

/// The promoted R014 extension lifecycle contract (the Python `_require_core_contract`).
const CORE_CONTRACT_SQL: &str = "SELECT to_regclass('extensions.project_activations') IS NOT NULL \
     AND EXISTS (SELECT 1 FROM information_schema.columns \
       WHERE table_schema='extensions' AND table_name='project_activations' \
         AND column_name='revision')";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleMigrations {
    pub key: String,
    /// Directory holding the module's `*.up.sql` / `*.down.sql` pairs and lock.
    pub dir: PathBuf,
    pub version_table: String,
}

pub fn version_table(key: &str) -> String {
    format!("{VERSION_TABLE_PREFIX}{key}")
}

/// Resolve symlinks and `..`, and require the result to stay inside `root` (already
/// canonical). A module may not reach outside the modules directory, nor its own
/// directory for its manifest and SQL history.
fn confined(root: &Path, path: &Path) -> Result<PathBuf> {
    let real = path
        .canonicalize()
        .map_err(|e| MigrationError::new(format!("{}: {e}", path.display())))?;
    if real.starts_with(root) {
        Ok(real)
    } else {
        Err(MigrationError::new(format!(
            "{} resolves outside {}; refusing",
            path.display(),
            root.display()
        )))
    }
}

/// Modules under `modules_dir`, sorted by directory name. A directory without a
/// manifest or without a SQL history is not a migrating module and is skipped; a
/// manifest whose `extension_key` is not the directory name is refused, and so is any
/// module (or its manifest / SQL directory) that resolves outside `modules_dir`.
pub fn discover(modules_dir: &Path) -> Result<Vec<ModuleMigrations>> {
    let io = |e: std::io::Error| MigrationError::new(format!("{}: {e}", modules_dir.display()));
    let root = modules_dir.canonicalize().map_err(io)?;
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&root).map_err(io)? {
        let path = entry.map_err(io)?.path();
        if !path.is_dir()
            || !path.join("manifest.json").is_file()
            || !path.join(SQL_SUBDIR).is_dir()
        {
            continue;
        }
        let module_dir = confined(&root, &path)?;
        let manifest = confined(&module_dir, &path.join("manifest.json"))?;
        let dir = confined(&module_dir, &path.join(SQL_SUBDIR))?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let text = std::fs::read_to_string(&manifest)
            .map_err(|e| MigrationError::new(format!("{}: {e}", manifest.display())))?;
        let value: serde_json::Value = serde_json::from_str(&text)
            .map_err(|e| MigrationError::new(format!("{}: {e}", manifest.display())))?;
        let key = value
            .get("extension_key")
            .and_then(serde_json::Value::as_str);
        if key != Some(name.as_str()) {
            return Err(MigrationError::new(format!(
                "module directory {name:?} does not match manifest extension_key {key:?}"
            )));
        }
        let table = version_table(&name);
        validate_table_name(&table)?;
        found.push(ModuleMigrations {
            key: name,
            dir,
            version_table: table,
        });
    }
    found.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(found)
}

pub async fn require_core_contract(conn: &mut PgConnection) -> Result<()> {
    let ready: bool = sqlx::query_scalar(CORE_CONTRACT_SQL)
        .fetch_one(&mut *conn)
        .await?;
    if ready {
        Ok(())
    } else {
        Err(MigrationError::new(
            "House Numbering requires the promoted R014 extension lifecycle contract \
             (extensions.project_activations with a revision column); run the Core migration first",
        ))
    }
}

/// One module: verified against its lock, Core contract checked before an upgrade,
/// then one transaction on its own version table. Same `apply` rules as `run`.
pub async fn run_module(
    conn: &mut PgConnection,
    module: &ModuleMigrations,
    direction: Direction,
    target: &Target,
    apply: bool,
    policy: &Policy,
) -> Result<Report> {
    let (set, _) = load_verified(&module.dir)?;
    if direction == Direction::Up {
        require_core_contract(conn).await?;
    }
    run_with_version_table(
        conn,
        &set,
        VersionTable {
            name: &module.version_table,
            schema: Some("public"),
        },
        direction,
        target,
        apply,
        policy,
    )
    .await
}

/// Argument vector for the historical per-module Python entry point (the Alembic
/// rollback/reference bridge; no shell involved). Its `downgrade` goes to base.
pub fn bridge_args(modules_dir: &Path, key: &str, direction: Direction) -> Vec<String> {
    let verb = match direction {
        Direction::Up => "upgrade",
        Direction::Down => "downgrade",
    };
    vec![
        modules_dir
            .join(key)
            .join("migrate.py")
            .to_string_lossy()
            .into_owned(),
        verb.into(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    /// A scratch modules directory under the OS temp dir, removed on drop.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "ovg-modules-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn module(&self, dir: &str, manifest: Option<&str>, sql: bool) {
            let root = self.0.join(dir);
            std::fs::create_dir_all(&root).unwrap();
            if let Some(text) = manifest {
                std::fs::write(root.join("manifest.json"), text).unwrap();
            }
            if sql {
                std::fs::create_dir_all(root.join(SQL_SUBDIR)).unwrap();
            }
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn discovers_only_modules_with_manifest_and_sql_history_sorted_by_name() {
        let scratch = Scratch::new();
        scratch.module("zeta", Some(r#"{"extension_key":"zeta"}"#), true);
        scratch.module(
            "house_numbering",
            Some(r#"{"extension_key":"house_numbering"}"#),
            true,
        );
        scratch.module(
            "land_asset",
            Some(r#"{"extension_key":"land_asset"}"#),
            false,
        );
        scratch.module("no_manifest", None, true);
        let found = discover(&scratch.0).unwrap();
        let keys: Vec<&str> = found.iter().map(|m| m.key.as_str()).collect();
        assert_eq!(keys, ["house_numbering", "zeta"]);
        assert_eq!(found[0].version_table, "alembic_version_house_numbering");
        assert!(found[0].dir.ends_with(SQL_SUBDIR));
    }

    #[test]
    fn refuses_a_manifest_that_names_another_module() {
        let scratch = Scratch::new();
        scratch.module("alpha", Some(r#"{"extension_key":"beta"}"#), true);
        assert!(discover(&scratch.0).is_err());
        let scratch = Scratch::new();
        scratch.module("alpha", Some("{}"), true);
        assert!(discover(&scratch.0).is_err());
        let scratch = Scratch::new();
        scratch.module("alpha", Some("not json"), true);
        assert!(discover(&scratch.0).is_err());
    }

    #[test]
    fn confinement_refuses_paths_that_leave_the_root() {
        let scratch = Scratch::new();
        let root = scratch.0.join("modules");
        let outside = scratch.0.join("outside");
        std::fs::create_dir_all(root.join("inside")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let root = root.canonicalize().unwrap();
        assert!(confined(&root, &root.join("inside")).is_ok());
        // A `..` hop out of the root resolves outside it.
        assert!(confined(&root, &root.join("inside/../../outside")).is_err());
        assert!(confined(&root, &root.join("missing")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_module_symlinked_outside_the_modules_dir_is_refused() {
        use std::os::unix::fs::symlink;
        let scratch = Scratch::new();
        let modules = scratch.0.join("modules");
        std::fs::create_dir_all(&modules).unwrap();
        // The whole module directory is a link to somewhere else.
        let elsewhere = scratch.0.join("elsewhere/evil");
        std::fs::create_dir_all(elsewhere.join(SQL_SUBDIR)).unwrap();
        std::fs::write(
            elsewhere.join("manifest.json"),
            r#"{"extension_key":"evil"}"#,
        )
        .unwrap();
        symlink(&elsewhere, modules.join("evil")).unwrap();
        assert!(discover(&modules).is_err());
        // Only the SQL history is a link out of an otherwise ordinary module.
        let scratch = Scratch::new();
        let modules = scratch.0.join("modules");
        let sneaky = modules.join("sneaky");
        std::fs::create_dir_all(sneaky.join("migrations")).unwrap();
        std::fs::write(
            sneaky.join("manifest.json"),
            r#"{"extension_key":"sneaky"}"#,
        )
        .unwrap();
        let outside = scratch.0.join("outside-sql");
        std::fs::create_dir_all(&outside).unwrap();
        symlink(&outside, sneaky.join(SQL_SUBDIR)).unwrap();
        assert!(discover(&modules).is_err());
        // A link that stays inside the module is fine.
        let scratch = Scratch::new();
        let modules = scratch.0.join("modules");
        let fine = modules.join("fine");
        std::fs::create_dir_all(fine.join("real-sql")).unwrap();
        std::fs::create_dir_all(fine.join("migrations")).unwrap();
        std::fs::write(fine.join("manifest.json"), r#"{"extension_key":"fine"}"#).unwrap();
        symlink(fine.join("real-sql"), fine.join(SQL_SUBDIR)).unwrap();
        assert_eq!(discover(&modules).unwrap().len(), 1);
    }

    #[test]
    fn refuses_a_key_that_cannot_be_a_version_table() {
        let scratch = Scratch::new();
        scratch.module("Bad-Key", Some(r#"{"extension_key":"Bad-Key"}"#), true);
        assert!(discover(&scratch.0).is_err());
    }

    #[test]
    fn version_table_matches_the_alembic_module_env() {
        assert_eq!(
            version_table("house_numbering"),
            "alembic_version_house_numbering"
        );
    }

    #[test]
    fn bridge_arguments_are_a_plain_vector() {
        let args = bridge_args(Path::new("modules"), "house_numbering", Direction::Down);
        assert_eq!(args.len(), 2);
        assert!(args[0].ends_with("migrate.py"));
        assert_eq!(args[1], "downgrade");
    }
}
