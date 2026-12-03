//! Opt-in HN019 signed recovery drill for a dedicated synthetic Docker/PostGIS instance.
//!
//! The normal migrated and seeded HN test fixture (see support.rs) must use a fresh
//! database named openvietgis_hn019_src_<suffix> in a local container labelled
//! org.openvietgis.purpose=hn019-synthetic with PostgreSQL bound only to 127.0.0.1.
//! Set OVG_HN_RECOVERY_ISOLATED=confirmed, OVG_HN_RECOVERY_CONTAINER,
//! OVG_HN_RECOVERY_OPS_BIN (absolute path to matching ovg-ops), and
//! OVG_HN_RECOVERY_SCRATCH_ROOT (existing private absolute directory on Unix).
//! OVG_HN_RECOVERY_DOCKER_SOCKET can select another local Unix socket.
//! Provision a fresh source for each run. The fixture operator owns its lifecycle.
//! Run: cargo test --locked -p openvietgis-api-rust --test house_numbering_recovery --
//!      --ignored --exact hn019_signed_recovery --test-threads=1
#![cfg(feature = "house-numbering")]

#[path = "../house_numbering_integration/numbering_fixture.rs"]
mod numbering_fixture;
#[path = "../house_numbering_integration/support.rs"]
mod support;
mod witness;

use serde_json::{json, Value};
use sqlx::PgPool;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use url::Url;
use uuid::Uuid;
use witness::{artifact_tree, digest, state};

const DB_USER: &str = "openvietgis";
const SOURCE_PREFIX: &str = "openvietgis_hn019_src_";
const RESTORE_PREFIX: &str = "openvietgis_hn019_restore_";

fn required(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is required"))
}

fn absolute(name: &str) -> PathBuf {
    let path = PathBuf::from(required(name));
    assert!(path.is_absolute(), "{name} must be an absolute path");
    path.canonicalize()
        .unwrap_or_else(|_| panic!("resolve {name}"))
}

fn source_url(name: &str, username: &str) -> Url {
    let url = Url::parse(&required(name)).expect("valid isolated test database URL");
    assert_eq!(url.scheme(), "postgresql");
    assert_eq!(url.host_str(), Some("127.0.0.1"));
    assert!(url.port().is_some());
    assert!(url.query().is_none() && url.fragment().is_none());
    assert_eq!(url.username(), username);
    let suffix = url
        .path()
        .strip_prefix('/')
        .and_then(|db| db.strip_prefix(SOURCE_PREFIX))
        .expect("fresh HN019 synthetic source database name");
    assert!(
        (1..=40).contains(&suffix.len())
            && suffix
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
        "invalid name for synthetic HN019 source database"
    );
    url
}

fn output(command: &mut Command, operation: &str) -> Result<Output, String> {
    let result = command
        .output()
        .map_err(|err| format!("{operation}: {err}"))?;
    if !result.status.success() {
        return Err(format!(
            "{operation} failed ({}): {}",
            result.status,
            String::from_utf8_lossy(&result.stderr).trim(),
        ));
    }
    Ok(result)
}

struct Docker {
    host: String,
    container: String,
}

impl Docker {
    fn isolated(port: u16) -> Self {
        let socket = std::env::var_os("OVG_HN_RECOVERY_DOCKER_SOCKET")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/var/run/docker.sock"));
        assert!(socket.is_absolute());
        let socket = socket.canonicalize().expect("resolve local Docker socket");
        #[cfg(unix)]
        {
            use std::os::unix::fs::FileTypeExt;
            assert!(fs::metadata(&socket)
                .expect("Docker socket metadata")
                .file_type()
                .is_socket());
        }
        let name = required("OVG_HN_RECOVERY_CONTAINER");
        assert!(name
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric));
        assert!(name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b)));
        let mut docker = Self {
            host: format!("unix://{}", socket.to_str().expect("Docker socket path")),
            container: name,
        };
        let format = "{{.Id}}\n{{index .Config.Labels \"org.openvietgis.purpose\"}}\n{{json .NetworkSettings.Ports}}";
        let inspected = output(
            docker.command().args([
                "inspect",
                "--type",
                "container",
                "--format",
                format,
                &docker.container,
            ]),
            "inspect synthetic Docker container",
        )
        .expect("check the dedicated container");
        let inspection = String::from_utf8(inspected.stdout).expect("Docker inspect output");
        let mut lines = inspection.lines();
        let id = lines.next().expect("container ID");
        assert!(id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(lines.next(), Some("hn019-synthetic"));
        let bindings: Value = serde_json::from_str(lines.next().expect("Docker loopback bindings"))
            .expect("decode Docker port bindings");
        assert_eq!(
            bindings,
            json!({"5432/tcp": [{"HostIp": "127.0.0.1", "HostPort": port.to_string()}]})
        );
        assert!(lines.next().is_none());
        // Use the inspected ID for all remaining operations.
        docker.container = id.to_owned();
        docker
    }

    fn with_host(&self, command: &mut Command) {
        command
            .env_remove("DOCKER_CONTEXT")
            .env("DOCKER_HOST", &self.host);
    }

    fn command(&self) -> Command {
        let mut command = Command::new("docker");
        self.with_host(&mut command);
        command
    }

    fn sql(&self, statement: &str) -> String {
        let result = output(
            self.command().args([
                "exec",
                &self.container,
                "psql",
                "-X",
                "-U",
                DB_USER,
                "-d",
                "postgres",
                "-At",
                "-v",
                "ON_ERROR_STOP=1",
                "-c",
                statement,
            ]),
            "read synthetic Docker PostgreSQL",
        )
        .expect("query dedicated PostgreSQL");
        String::from_utf8(result.stdout)
            .expect("PostgreSQL scalar")
            .trim()
            .to_owned()
    }

    fn exists(&self, name: &str) -> bool {
        match self
            .sql(&format!(
                "SELECT EXISTS (SELECT 1 FROM pg_database WHERE datname = '{name}')"
            ))
            .as_str()
        {
            "t" => true,
            "f" => false,
            _ => panic!("unexpected database existence result"),
        }
    }
}

struct PrivateScratch {
    path: PathBuf,
    removed: bool,
}

impl PrivateScratch {
    fn new(suffix: &str) -> Self {
        let base = absolute("OVG_HN_RECOVERY_SCRATCH_ROOT");
        assert!(base.is_dir());
        let path = base.join(format!("ovg-hn019-{suffix}"));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt, MetadataExt};
            assert_eq!(
                fs::metadata(&base)
                    .expect("private scratch root metadata")
                    .mode()
                    & 0o077,
                0,
                "scratch root must be private"
            );
            builder.mode(0o700);
        }
        builder.create(&path).expect("new private recovery scratch");
        assert_eq!(
            path.canonicalize().expect("verify test scratch").parent(),
            Some(base.as_path())
        );
        Self {
            path,
            removed: false,
        }
    }

    fn key(&self) -> PathBuf {
        let path = self.path.join("manifest.key");
        let mut bytes = [0; 32];
        File::open("/dev/urandom")
            .expect("local OS randomness")
            .read_exact(&mut bytes)
            .expect("32 random key bytes");
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options
            .open(&path)
            .expect("new private manifest key")
            .write_all(&bytes)
            .expect("write independent manifest key");
        path
    }

    fn remove(&mut self) -> std::io::Result<()> {
        if !self.removed {
            if self.path.canonicalize()? != self.path {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "the owned recovery scratch path moved",
                ));
            }
            fs::remove_dir_all(&self.path)?;
            self.removed = true;
        }
        Ok(())
    }
}

impl Drop for PrivateScratch {
    fn drop(&mut self) {
        if let Err(err) = self.remove() {
            eprintln!("could not clean owned HN019 scratch: {err}");
        }
    }
}

/// Cleanup applies only after canonical restore returned success for a fresh test-owned name.
/// The recovery tool retains any failed target closed for investigation.
struct RestoredDatabase<'a> {
    docker: &'a Docker,
    name: String,
    created: bool,
}

impl RestoredDatabase<'_> {
    fn remove(&mut self) -> Result<(), String> {
        if self.created {
            output(
                self.docker.command().args([
                    "exec",
                    &self.docker.container,
                    "dropdb",
                    "-U",
                    DB_USER,
                    &self.name,
                ]),
                "remove the owned HN019 test restore database",
            )?;
            self.created = false;
        }
        Ok(())
    }
}

impl Drop for RestoredDatabase<'_> {
    fn drop(&mut self) {
        if let Err(err) = self.remove() {
            eprintln!("{err}");
        }
    }
}

fn text_path(path: &Path) -> &str {
    path.to_str().expect("fixture path is UTF-8")
}

fn backup_command(ops: &Path, docker: &Docker, action: &str) -> Command {
    let mut command = Command::new(ops);
    docker.with_host(&mut command);
    command.args([
        "backup-restore",
        action,
        "--container",
        &docker.container,
        "--db-user",
        DB_USER,
    ]);
    command
}

fn report(result: Output) -> Value {
    serde_json::from_slice(&result.stdout).expect("canonical recovery JSON report")
}

#[test]
#[ignore = "requires fresh migrated synthetic HN fixture, Unix Docker and approved isolated recovery tools"]
fn hn019_signed_recovery() {
    assert!(cfg!(unix), "authenticated recovery requires a Unix host");
    assert_eq!(required("OVG_HN_RECOVERY_ISOLATED"), "confirmed");
    assert_eq!(required("OVG_HN_TEST_ISOLATED"), "1");
    let owner = source_url("OVG_HN_TEST_ADMIN_URL", DB_USER);
    let runtime_db = source_url("OVG_HN_TEST_RUNTIME_URL", "openvietgis_runtime");
    assert_eq!(owner.port(), runtime_db.port());
    assert_eq!(owner.path(), runtime_db.path());
    let source_name = owner.path().trim_start_matches('/');
    let docker = Docker::isolated(owner.port().expect("explicit fixture port"));
    assert!(
        docker.exists(source_name),
        "preseeded synthetic source database is absent"
    );
    let ops = absolute("OVG_HN_RECOVERY_OPS_BIN");
    assert!(ops.is_file());
    let suffix = Uuid::new_v4().simple().to_string();
    let mut database = RestoredDatabase {
        docker: &docker,
        name: format!("{RESTORE_PREFIX}{suffix}"),
        created: false,
    };
    assert!(
        !docker.exists(&database.name),
        "new restore database required"
    );
    let mut scratch = PrivateScratch::new(&suffix);
    let source_artifacts = scratch.path.join("source");
    fs::create_dir(&source_artifacts).expect("new source artifact directory");
    let backup = scratch.path.join("backup");
    let restored_artifacts = scratch.path.join("restored");
    let key = scratch.key();
    let provenance = format!("synthetic-hn019-{suffix}");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("HN019 fixture runtime");
    let (org, project, artifacts, original) = runtime.block_on(async {
        let env = support::fixture_with_artifacts(Some(&source_artifacts)).await;
        assert_eq!(
            digest(&support::snapshot_reader()),
            digest(Path::new(env!("CARGO_BIN_EXE_openvietgis-api-rust"))),
            "the fixture must use the matching API artifact reader"
        );
        let cluster: String =
            sqlx::query_scalar("SELECT system_identifier::text FROM pg_control_system()")
                .fetch_one(&env.admin)
                .await
                .expect("read the source cluster identity");
        assert_eq!(
            cluster,
            docker.sql("SELECT system_identifier::text FROM pg_control_system()")
        );
        let before = state(&env.admin, env.org, env.project).await;
        assert!(
            before.counts.values().all(|count| *count == 0),
            "HN source scope must start empty"
        );
        let sessions: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM identity.web_sessions WHERE revoked_at IS NULL",
        )
        .fetch_one(&env.admin)
        .await
        .expect("read source session fixture");
        assert!(
            sessions > 0,
            "source needs a real synthetic session for quarantine proof"
        );
        let artifacts = witness::seed(&env).await;
        let after = state(&env.admin, env.org, env.project).await;
        artifacts.assert_references(&after);
        (env.org, env.project, artifacts, after)
    });
    // The in-process API fixture is gone, so its source writers are quiesced.
    let original_files = artifact_tree(&source_artifacts, org, project, &artifacts);
    let manifest = report(
        output(
            backup_command(&ops, &docker, "backup").args([
                "--db-name",
                source_name,
                "--artifact-dir",
                text_path(&source_artifacts),
                "--backup-dir",
                text_path(&backup),
                "--manifest-key-file",
                text_path(&key),
                "--provenance",
                &provenance,
                "--quiesced",
            ]),
            "authenticated HN019 backup",
        )
        .expect("canonical v4 backup"),
    );
    assert_eq!(manifest["manifest_version"], 4);
    assert_eq!(manifest["database"], source_name);
    assert_eq!(manifest["artifact_count"], 8);
    assert_eq!(manifest["provenance"], provenance);
    assert!(manifest["authority_fingerprint"]
        .as_str()
        .is_some_and(|sha| sha.len() == 64));
    assert_eq!(manifest["dump_file"], "database.sql");
    let dump = digest(&backup.join("database.sql"));
    assert!(dump.bytes > 0);
    assert_eq!(manifest["dump_bytes"].as_u64(), Some(dump.bytes));
    assert_eq!(manifest["dump_sha256"], dump.sha256);

    let result = output(
        backup_command(&ops, &docker, "restore").args([
            "--restore-db-name",
            &database.name,
            "--backup-dir",
            text_path(&backup),
            "--restore-artifact-dir",
            text_path(&restored_artifacts),
            "--manifest-key-file",
            text_path(&key),
            "--expected-provenance",
            &provenance,
            "--isolated-target-confirmed",
        ]),
        "authenticated HN019 restore",
    )
    .expect("canonical isolated v4 restore");
    database.created = true;
    let restored = report(result);
    for key in [
        "manifest_authenticated",
        "dump_sha256_verified",
        "isolated_restore_passed",
        "authority_quarantined",
    ] {
        assert_eq!(restored[key], true, "{key}");
    }
    for key in [
        "authorization_reconciled",
        "runtime_activation_performed",
        "production_ready",
    ] {
        assert_eq!(restored[key], false, "{key}");
    }
    assert_eq!(restored["manifest_key_id"], manifest["key_id"]);
    assert_eq!(restored["backup_provenance"], provenance);
    assert_eq!(
        restored["restored_alembic_revision"],
        original.core_versions[0]
    );
    assert_eq!(restored["restored_artifact_count"], 8);
    for key in [
        "active_users",
        "active_memberships",
        "active_grants",
        "unrevoked_sessions",
        "unrevoked_service_credentials",
        "active_service_principals",
        "pending_invitations",
        "unrevoked_offline_packages",
    ] {
        assert_eq!(restored["quarantine_report"][key], 0, "{key}");
    }
    assert_eq!(
        docker.sql(&format!(
            "SELECT has_database_privilege('openvietgis_runtime', '{}', 'CONNECT')",
            database.name
        )),
        "f"
    );
    let mut target_url = owner.clone();
    target_url.set_path(&format!("/{}", database.name));
    let recovered = runtime.block_on(async {
        let pool = PgPool::connect(target_url.as_str())
            .await
            .expect("connect restricted restore owner");
        let recovered = state(&pool, org, project).await;
        pool.close().await;
        recovered
    });
    assert_eq!(original, recovered);
    assert_eq!(
        original_files,
        artifact_tree(&restored_artifacts, org, project, &artifacts)
    );
    database
        .remove()
        .expect("clean the owned HN019 restore database");
    assert!(!docker.exists(&database.name));
    scratch
        .remove()
        .expect("clean the owned HN019 artifact directories");
    assert!(!restored_artifacts.exists());
    println!(
        "{}",
        json!({
            "synthetic_only": true, "module_db_state_identical": true,
            "module_artifact_tree_identical": true, "module_artifact_references_verified": 3,
            "module_artifacts_created": 4, "artifact_files_total": 8,
            "house_numbering_counts": original.counts, "core_versions": original.core_versions,
            "module_versions": original.module_versions, "database_dump_sha256": dump.sha256,
            "database_dump_bytes": dump.bytes, "restore": restored,
            "restore_database_removed": true, "restore_artifact_directory_removed": true,
        })
    );
}
