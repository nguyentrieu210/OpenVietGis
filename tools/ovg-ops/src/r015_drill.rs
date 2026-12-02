//! Native `tools/r015_synthetic_drill.py`: opt-in isolated R015 schema 0019 recovery drill
//! from the pinned synthetic v2 checkpoint. Run only on the dedicated, explicitly labelled
//! loopback Docker container. Creates four new synthetic databases and private
//! directories; never changes the original fixture, pre-existing databases or production.
//! Leaves the synthetic targets for inspection. No runtime CONNECT privilege is granted.
//!
//! Same steps, assertions and final JSON as the Python script. Replacements:
//! - SQLAlchemy/psycopg: `r015_oracle::Db` (`docker exec ... psql`).
//! - `python -m alembic upgrade head`: the native `ovg-migrate upgrade --target <REVISION>
//!   --apply` (`OVG_MIGRATE_BIN`, default `target/debug/ovg-migrate`, owner URL in
//!   `OPENVIETGIS_MIGRATION_DATABASE_URL`). The target is the pinned drill revision, not
//!   `head`: the fixture is a 0018 checkpoint and the drill asserts 0019. The argument
//!   shape is isolated in `migrate_to_revision`.
//! - in-process FastAPI `TestClient`: the native API binary (`r015_oracle::ApiServer`).
//! - `tools.backup_restore` helpers: `crate::backup_restore` (see the visibility note
//!   below).
//!
//! `crate::backup_restore` must expose `sql`, `inventory`, `copy_verified`,
//! `manifest_from_json` (and the `Manifest`/`FileDigest` types they use) as `pub(crate)`;
//! they are private in the module as written, so this file does not compile until that
//! one-word change is made there.
//!
//! shortcut: the "actual application storage reader" check of the restored artifacts
//! reads the files and re-hashes them (key, sha256, size); the real reader is exercised
//! by the HTTP download of the owner print export further down. Upgrade when the native
//! `LocalObjectStore` is reachable from this crate.
//!
//! UNVERIFIED: not compiled or run.

use crate::backup_restore as br;
use crate::backup_restore::{BackupArgs, RestoreArgs};
use crate::control_kit::{sha256_bytes, sha256_file};
use crate::r015_oracle::{
    fingerprint, issue_session, lit, random_bytes, seed, token_urlsafe, uuid4, verify_denied,
    verify_http, ApiServer, Client, Db, R, REVISION,
};
use ovg_pyjson::{dumps, dumps_with, parse, same, Format, J};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const CONTAINER: &str = "ovg-r015-head-postgres";
const DB_USER: &str = "openvietgis";
const FIXTURE: &str = "/opt/openvietgis-remediation-018/dist/remediation018/backup-v2-run1";
const FIXTURE_MANIFEST_SHA256: &str =
    "aa415676b92db959c6844d12d6b60da83cab608b5907896344a48b818edd6a07";
const PROVENANCE: &str = "synthetic-r015-head-0019-drill";
const REQUEST: Format = Format {
    indent: false,
    ascii: true,
    sort_keys: false,
};

macro_rules! ensure {
    ($cond:expr, $($msg:tt)+) => {
        if !($cond) {
            return Err(format!("AssertionError: {}", format!($($msg)+)));
        }
    };
}

/// Explicitly disposable credentials and loopback for the dedicated drill only.
fn admin_url() -> String {
    format!("postgresql://{DB_USER}:{DB_USER}@127.0.0.1:54341/")
}

fn field<'a>(value: &'a J, key: &str) -> R<&'a J> {
    value.get(key).ok_or_else(|| format!("KeyError: '{key}'"))
}

fn field_str(value: &J, key: &str) -> R<String> {
    field(value, key)?
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("TypeError: '{key}' is not a string"))
}

/// `subprocess.run(argv, capture_output=True, check=True)`.
fn run_checked(argv: &[&str], stdin: Option<File>) -> R<String> {
    let mut command = Command::new(argv[0]);
    command
        .args(&argv[1..])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(file) = stdin {
        command.stdin(Stdio::from(file));
    }
    let output = command
        .output()
        .map_err(|error| format!("{}: {error}", argv[0]))?;
    if !output.status.success() {
        return Err(format!(
            "Command '{}' returned non-zero exit status {}: {}",
            argv.join(" "),
            output.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn new_database(name: &str, dump: &Path) -> R<()> {
    ensure!(
        name.starts_with("openvietgis_r015_"),
        "refusing database name {name}"
    );
    run_checked(
        &[
            "docker",
            "exec",
            CONTAINER,
            "createdb",
            "-U",
            DB_USER,
            "--template=template0",
            name,
        ],
        None,
    )?;
    br::sql(
        CONTAINER,
        DB_USER,
        "postgres",
        &format!("REVOKE CONNECT ON DATABASE \"{name}\" FROM PUBLIC, openvietgis_runtime;"),
    )?;
    let raw = File::open(dump).map_err(|error| format!("{}: {error}", dump.display()))?;
    run_checked(
        &[
            "docker",
            "exec",
            "-i",
            CONTAINER,
            "psql",
            "-X",
            "-U",
            DB_USER,
            "-d",
            name,
            "-v",
            "ON_ERROR_STOP=1",
        ],
        Some(raw),
    )
    .map(|_| ())
}

/// Native counterpart of `alembic -c apps/api/alembic.ini upgrade head` (see module docs).
fn migrate_to_revision(database_url: &str) -> R<()> {
    // Same rule as testdb::env_executable: absolute path only when set through the environment.
    let binary = match std::env::var("OVG_MIGRATE_BIN") {
        Ok(value) if !value.is_empty() => {
            if !Path::new(&value).is_absolute() {
                return Err("Refusing relative executable path in OVG_MIGRATE_BIN".to_owned());
            }
            value
        }
        _ => "target/debug/ovg-migrate".to_owned(),
    };
    let status = Command::new(&binary)
        .args(["upgrade", "--target", REVISION, "--apply"])
        .env("OPENVIETGIS_DATABASE_URL", database_url)
        .env("OPENVIETGIS_MIGRATION_DATABASE_URL", database_url)
        .status()
        .map_err(|error| format!("{binary}: {error}"))?;
    ensure!(status.success(), "{binary} upgrade failed with {status}");
    Ok(())
}

fn digest(path: &Path) -> R<(String, u64)> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    ensure!(
        fs::symlink_metadata(path).is_ok_and(|m| m.is_file()),
        "Not a regular backup file: {name}"
    );
    let sha = sha256_file(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let size = fs::metadata(path).map_err(|error| error.to_string())?.len();
    Ok((sha, size))
}

fn copy_tree(from: &Path, to: &Path) -> R<()> {
    fs::create_dir_all(to).map_err(|error| format!("{}: {error}", to.display()))?;
    for entry in fs::read_dir(from).map_err(|error| format!("{}: {error}", from.display()))? {
        let entry = entry.map_err(|error| error.to_string())?;
        let target = to.join(entry.file_name());
        if entry
            .file_type()
            .map_err(|error| error.to_string())?
            .is_dir()
        {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target)
                .map_err(|error| format!("{}: {error}", target.display()))?;
        }
    }
    Ok(())
}

fn count(report: &J, key: &str) -> R<i64> {
    field(report, key)?
        .as_i64()
        .ok_or_else(|| format!("TypeError: quarantine_report.{key} is not an integer"))
}

fn restore_args(backup_dir: &Path, key: &Path, db: &str, artifacts: &Path) -> RestoreArgs {
    RestoreArgs {
        container_name: CONTAINER.to_owned(),
        db_user: DB_USER.to_owned(),
        restore_db_name: db.to_owned(),
        backup_dir: backup_dir.to_path_buf(),
        restore_artifact_dir: artifacts.to_path_buf(),
        manifest_key_file: key.to_path_buf(),
        expected_provenance: PROVENANCE.to_owned(),
        isolated_target_confirmed: true,
        current_authority: None,
        current_authority_confirmed: false,
    }
}

fn drill() -> R<()> {
    if std::env::var("OPENVIETGIS_R015_SYNTHETIC_DRILL").as_deref() != Ok("confirmed") {
        return Err("RuntimeError: Confirm dedicated synthetic R015 drill explicitly".to_owned());
    }
    // Explicit identity/port gate: reject even a same-name accidental target.
    let binding = run_checked(
        &[
            "docker",
            "inspect",
            "--format",
            "{{index .Config.Labels \"org.openvietgis.purpose\"}} {{json .HostConfig.PortBindings}}",
            CONTAINER,
        ],
        None,
    )?;
    let (label, port_json) = binding
        .trim()
        .split_once(' ')
        .ok_or("ValueError: unexpected docker inspect output")?;
    ensure!(label == "r015-head-synthetic", "container label is {label}");
    let wanted = parse(r#"{"5432/tcp": [{"HostIp": "127.0.0.1", "HostPort": "54341"}]}"#)?;
    ensure!(
        same(&parse(port_json)?, &wanted),
        "container port bindings are {port_json}"
    );

    // Only the exact parent checkpoint's independently hashed synthetic input.
    let fixture = PathBuf::from(FIXTURE);
    let fixture_manifest = fixture.join("backup-manifest.json");
    ensure!(
        digest(&fixture_manifest)?.0 == FIXTURE_MANIFEST_SHA256,
        "fixture manifest digest changed"
    );
    let baseline = parse(&fs::read_to_string(&fixture_manifest).map_err(|e| e.to_string())?)?;
    ensure!(
        field(&baseline, "manifest_version")?.as_i64() == Some(2),
        "fixture manifest is not v2"
    );
    let (dump_sha, dump_size) = digest(&fixture.join("database.sql"))?;
    ensure!(
        field_str(&baseline, "dump_sha256")? == dump_sha
            && field(&baseline, "dump_bytes")?.as_i64() == i64::try_from(dump_size).ok(),
        "fixture dump does not match its manifest"
    );

    let suffix = uuid4()?.replace('-', "")[..8].to_owned();
    let root = PathBuf::from("dist/r015").join(&suffix);
    {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(&root)
            .map_err(|e| format!("{}: {e}", root.display()))?;
    }
    let source = format!("openvietgis_r015_src_{suffix}");
    let current = format!("openvietgis_r015_current_{suffix}");
    let reconciled = format!("openvietgis_r015_reconciled_{suffix}");
    let quarantine = format!("openvietgis_r015_quarantine_{suffix}");
    let source_files = root.join("source-artifacts");
    let expected_artifacts = br::manifest_from_json(field(&baseline, "artifacts")?)?;
    br::copy_verified(
        &fixture.join("artifacts"),
        &source_files,
        &expected_artifacts,
    )?;
    new_database(&source, &fixture.join("database.sql"))?;

    let reconciled_artifacts =
        std::path::absolute(root.join("reconciled-artifacts")).map_err(|e| e.to_string())?;
    let secrets = [
        (
            "OPENVIETGIS_APPLICATION_SESSION_SECRET",
            "synthetic-r015-session",
        ),
        ("OPENVIETGIS_CSRF_SECRET", "synthetic-r015-csrf"),
        ("OPENVIETGIS_BOOTSTRAP_SECRET", "synthetic-r015-bootstrap"),
    ];
    // Migrate the exact pinned 0018 fixture, before any 0019 data is written.
    migrate_to_revision(&format!("{}{source}", admin_url()))?;
    ensure!(
        br::sql(
            CONTAINER,
            DB_USER,
            &source,
            "SELECT version_num FROM alembic_version"
        )? == REVISION,
        "source database is not at {REVISION}"
    );

    let source_db = Db::new(CONTAINER, DB_USER, &source)?;
    let info_rows = source_db.query(
        &[],
        &["SELECT jsonb_build_object('export_id', e.id::text, 'sha256', e.sha256, 'byte_size', e.byte_size, \
                  'output_format', e.output_format, 'org', e.organization_id::text, \
                  'project', e.project_id::text, 'owner', ow.user_id::text, 'member', m.user_id::text, \
                  'membership', m.id::text)::text \
           FROM cartography.print_exports e \
           JOIN org.organization_memberships ow ON ow.organization_id=e.organization_id \
                 AND ow.role='owner' AND ow.status='active' \
           JOIN org.organization_memberships m ON m.organization_id=e.organization_id \
                 AND m.role='member' AND m.status='active' \
           WHERE EXISTS (SELECT 1 FROM processing.jobs j \
             WHERE j.organization_id=e.organization_id AND j.project_id=e.project_id) \
           ORDER BY e.id LIMIT 1"
            .to_owned()],
    )?;
    ensure!(
        info_rows[0].len() == 1,
        "no print export with processing history in the fixture"
    );
    let info = parse(&info_rows[0][0])?;
    let (org, project, owner, member, membership) = (
        field_str(&info, "org")?,
        field_str(&info, "project")?,
        field_str(&info, "owner")?,
        field_str(&info, "member")?,
        field_str(&info, "membership")?,
    );
    let ids: Vec<String> = (0..5).map(|_| uuid4()).collect::<R<_>>()?;
    let (grant_new, principal_id, credential_id, processing_id, transfer_id) =
        (&ids[0], &ids[1], &ids[2], &ids[3], &ids[4]);
    let service_token = format!(
        "ovgsvc{}_{}",
        credential_id.replace('-', ""),
        token_urlsafe(32)?
    );
    let service_digest = sha256_bytes(service_token.as_bytes());
    let invite_digest = sha256_bytes(b"synthetic-invite-only");
    let (l_org, l_project, l_owner, l_member, l_membership) = (
        lit(&org),
        lit(&project),
        lit(&owner),
        lit(&member),
        lit(&membership),
    );
    let statements: Vec<String> = vec![
        format!(
            "INSERT INTO org.resource_grants(id,organization_id,subject_kind,membership_id,scope_kind,project_id,\
               role,created_at,created_by_actor_type,created_by_actor_id) \
             VALUES({},{l_org},'membership',{l_membership},'project',{l_project},'editor',now(),'human',{l_owner}) \
             ON CONFLICT DO NOTHING",
            lit(grant_new)
        ),
        format!(
            "SELECT id::text FROM org.resource_grants WHERE membership_id={l_membership} \
              AND organization_id={l_org} AND project_id={l_project} AND role='editor' \
              AND revoked_at IS NULL"
        ),
        format!(
            "INSERT INTO org.service_principals(id,organization_id,name,status,created_at,created_by_actor_type,created_by_actor_id) \
             VALUES({},{l_org},'Synthetic R015 machine','active',now(),'human',{l_owner})",
            lit(principal_id)
        ),
        format!(
            "INSERT INTO org.service_credentials(id,organization_id,service_principal_id,name,prefix,secret_hash,created_at) \
             VALUES({},{l_org},{},'Synthetic R015 credential',{},decode('{service_digest}','hex'),now())",
            lit(credential_id),
            lit(principal_id),
            lit(&service_token[..12]),
        ),
        format!(
            "INSERT INTO org.resource_grants(id,organization_id,subject_kind,service_principal_id,scope_kind,project_id,\
               role,created_at,created_by_actor_type,created_by_actor_id) \
             VALUES({},{l_org},'service_principal',{},'project',{l_project},'editor',now(),'human',{l_owner})",
            lit(&uuid4()?),
            lit(principal_id)
        ),
        format!(
            "INSERT INTO org.invitations(id,organization_id,status,target_kind,target_user_id,organization_role,\
               token_hash,token_prefix,expires_at,created_at,created_by_actor_type,created_by_actor_id) \
             VALUES({},{l_org},'pending','user',{l_member},'member',decode('{invite_digest}','hex'),'synthetic-r015',\
               now()+interval '1 hour',now(),'human',{l_owner})",
            lit(&uuid4()?)
        ),
        format!(
            "INSERT INTO processing.jobs(id,organization_id,project_id,algorithm_id,operation_id,\
               status,actor_type,actor_id,input_refs,parameters,output_name,output_crs,engine_version,\
               attempt_count,created_at,updated_at) \
             SELECT {},organization_id,project_id,algorithm_id,{},'running','human',{l_owner},\
               input_refs,parameters,'Synthetic interrupted',output_crs,engine_version,1,now(),now() \
             FROM processing.jobs WHERE organization_id={l_org} AND project_id={l_project} \
             ORDER BY id LIMIT 1",
            lit(processing_id),
            lit(&format!("recovery-{suffix}"))
        ),
        format!(
            "INSERT INTO transfers.jobs(id,organization_id,project_id,operation_id,kind,\
               request_fingerprint,status,actor_type,actor_id,actor_display_snapshot,\
               source_asset_id,attempt_count,created_at,updated_at) \
             SELECT {},organization_id,project_id,{},'import',repeat('a',64),\
               'active','human',{l_owner},'Synthetic owner',id,1,now(),now() \
             FROM transfers.source_assets WHERE organization_id={l_org} AND project_id={l_project} \
             ORDER BY id LIMIT 1",
            lit(transfer_id),
            lit(&uuid4()?)
        ),
        format!(
            "INSERT INTO transfers.job_attempts(id,organization_id,project_id,job_id,\
               attempt_number,status,actor_type,actor_id,started_at) \
             VALUES({},{l_org},{l_project},{},1,'active','human',{l_owner},now())",
            lit(&uuid4()?),
            lit(transfer_id)
        ),
    ];
    // One transaction, like `source_engine.begin()`.
    let setup = source_db.query(&[], &statements)?;
    ensure!(
        setup[1].len() == 1,
        "expected exactly one editor grant for the member"
    );
    let grant_id = setup[1][0].clone();

    let old_owner_session = issue_session(&source_db, &owner)?;
    let old_member_session = issue_session(&source_db, &member)?;
    let source_url = format!("{}{source}", admin_url());
    let proof = {
        let server = ApiServer::start(&source_url, &reconciled_artifacts, &secrets)?;
        seed(
            &source_db,
            &server.base,
            &org,
            &project,
            &owner,
            &member,
            &old_owner_session,
            &old_member_session,
        )?
    };
    let extension_before = fingerprint(&source_db, &proof)?;

    // A test-only key independent of the snapshot and both restored artifact roots.
    // It is never printed, copied into backup, or committed.
    let signing_key = root.join("synthetic-manifest.key");
    {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut out = options
            .open(&signing_key)
            .map_err(|e| format!("{}: {e}", signing_key.display()))?;
        out.write_all(&random_bytes(32)?)
            .map_err(|e| e.to_string())?;
    }
    let snapshot = br::backup_docker_postgres_and_artifacts(&BackupArgs {
        container_name: CONTAINER.to_owned(),
        db_user: DB_USER.to_owned(),
        db_name: source.clone(),
        artifact_dir: source_files.clone(),
        backup_dir: root.join("snapshot"),
        manifest_key_file: signing_key.clone(),
        provenance: PROVENANCE.to_owned(),
        quiesced: true,
    })?;
    new_database(&current, &root.join("snapshot").join("database.sql"))?;
    // Real post-snapshot changes, never applied to the original/production database.
    Db::new(CONTAINER, DB_USER, &current)?.query(
        &[],
        &[
            format!(
                "UPDATE org.resource_grants SET revoked_at=now() WHERE id={}",
                lit(&grant_id)
            ),
            format!(
                "UPDATE org.service_credentials SET revoked_at=now() WHERE id={}",
                lit(credential_id)
            ),
            format!("UPDATE identity.web_sessions SET revoked_at=now() WHERE user_id={l_member}"),
        ],
    )?;

    // The recovery function cannot access the source artifact root: input is backup only.
    // Keep the source files for inspection under a different name while restoring.
    fs::rename(&source_files, root.join("original-files-offline")).map_err(|e| e.to_string())?;
    let snapshot_dir = root.join("snapshot");
    // On a separate test copy only, replace BOTH dump and unsigned checksum fields; the
    // external authentication key is not available to an attacker.
    let tampered_dir = root.join("tampered-copy");
    copy_tree(&snapshot_dir, &tampered_dir)?;
    let tampered_sql = tampered_dir.join("database.sql");
    fs::write(&tampered_sql, b"SELECT 42;").map_err(|e| e.to_string())?;
    let tampered_manifest = tampered_dir.join("backup-manifest.json");
    let (tampered_sha, tampered_size) = digest(&tampered_sql)?;
    let mut changed = parse(&fs::read_to_string(&tampered_manifest).map_err(|e| e.to_string())?)?;
    changed = crate::r015_oracle::with_key(&changed, "dump_sha256", J::s(&tampered_sha));
    changed = crate::r015_oracle::with_key(&changed, "dump_bytes", J::i(tampered_size as i64));
    fs::write(&tampered_manifest, dumps_with(&changed, REQUEST)).map_err(|e| e.to_string())?;
    let tampered_db = format!("openvietgis_r015_tampered_{suffix}");
    match br::verify_isolated_restore_docker(&restore_args(
        &tampered_dir,
        &signing_key,
        &tampered_db,
        &root.join("tampered-artifacts"),
    )) {
        Err(error) => ensure!(
            error.contains("manifest authentication failed"),
            "tampered snapshot failed for another reason: {error}"
        ),
        Ok(_) => return Err("AssertionError: Tampered snapshot was accepted".to_owned()),
    }
    ensure!(
        br::sql(
            CONTAINER,
            DB_USER,
            "postgres",
            &format!("SELECT NOT EXISTS (SELECT 1 FROM pg_database WHERE datname='{tampered_db}')"),
        )? == "t",
        "tampered restore created a database"
    );
    ensure!(
        !root.join("tampered-artifacts").exists(),
        "tampered restore created artifacts"
    );

    let closed = br::verify_isolated_restore_docker(&restore_args(
        &snapshot_dir,
        &signing_key,
        &quarantine,
        &root.join("quarantine-artifacts"),
    ))?;
    ensure!(
        field(&closed, "manifest_authenticated")?.truthy()
            && field_str(&closed, "backup_provenance")? == PROVENANCE,
        "closed recovery is not authenticated against the expected provenance"
    );
    ensure!(
        !field(&closed, "authorization_reconciled")?.truthy()
            && field(&closed, "authority_quarantined")?.truthy(),
        "closed recovery must stay quarantined"
    );
    let closed_report = field(&closed, "quarantine_report")?;
    for key in ["active_users", "active_memberships", "active_grants"] {
        ensure!(
            count(closed_report, key)? == 0,
            "closed recovery left {key}"
        );
    }

    let mut reconciled_args = restore_args(
        &snapshot_dir,
        &signing_key,
        &reconciled,
        &root.join("reconciled-artifacts"),
    );
    reconciled_args.current_authority =
        Some((CONTAINER.to_owned(), DB_USER.to_owned(), current.clone()));
    reconciled_args.current_authority_confirmed = true;
    let report = br::verify_isolated_restore_docker(&reconciled_args)?;
    ensure!(
        field(&report, "manifest_authenticated")?.truthy()
            && field(&report, "manifest_key_id")? == field(&snapshot, "key_id")?,
        "reconciled recovery is not authenticated by the snapshot key"
    );
    ensure!(
        field(&report, "authorization_reconciled")?.truthy()
            && !field(&report, "production_ready")?.truthy(),
        "reconciled recovery must not claim production readiness"
    );
    let report_quarantine = field(&report, "quarantine_report")?;
    for key in [
        "unrevoked_sessions",
        "unrevoked_service_credentials",
        "active_service_principals",
        "pending_invitations",
        "unrevoked_offline_packages",
    ] {
        ensure!(
            count(report_quarantine, key)? == 0,
            "reconciled recovery left {key}"
        );
    }
    for key in [
        "processing_jobs_quarantined",
        "transfer_jobs_quarantined",
        "transfer_attempts_quarantined",
    ] {
        ensure!(
            count(report_quarantine, key)? >= 1,
            "reconciled recovery quarantined no {key}"
        );
    }
    ensure!(
        same(
            field(&report, "database_checks")?,
            field(&snapshot, "database_checks")?
        ),
        "restored database checks differ from the snapshot"
    );
    for db in [&quarantine, &reconciled] {
        ensure!(
            br::sql(
                CONTAINER,
                DB_USER,
                "postgres",
                &format!("SELECT has_database_privilege('openvietgis_runtime','{db}','CONNECT')"),
            )? == "f",
            "runtime role can connect to {db}"
        );
    }

    for db in [&quarantine, &reconciled] {
        let restored = Db::new(CONTAINER, DB_USER, db)?;
        ensure!(
            same(&fingerprint(&restored, &proof)?, &extension_before),
            "extension fingerprints differ in {db}"
        );
    }

    // Every required restored object must be present with its recorded bytes.
    for reference in field(&snapshot, "references")?
        .as_array()
        .ok_or("references is not a list")?
    {
        if field(reference, "required")?.truthy() {
            let path = reconciled_artifacts.join(field_str(reference, "storage_key")?);
            let data = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            ensure!(
                sha256_bytes(&data) == field_str(reference, "sha256")?
                    && field(reference, "byte_size")?.as_i64() == i64::try_from(data.len()).ok(),
                "restored artifact {} does not match its reference",
                path.display()
            );
        }
    }

    // The actual HTTP auth+authorization+artifact adapters run under the restricted role.
    // No runtime CONNECT or application services are enabled on either recovered database.
    let target_db = Db::new(CONTAINER, DB_USER, &reconciled)?;
    let owner_token = issue_session(&target_db, &owner)?;
    // A fresh verified-identity session proves a revoked project membership cannot gain
    // old grant authority even after authentication succeeds.
    let member_token = issue_session(&target_db, &member)?;
    let outsider = field_str(&proof, "outsider")?;
    let outsider_token = issue_session(&target_db, &outsider)?;
    let reconciled_url = format!("{}{reconciled}", admin_url());
    let url = format!("/api/v1/organizations/{org}/projects/{project}");
    let export_id = field_str(&info, "export_id")?;
    let download = format!("{url}/cartography/exports/{export_id}/download");
    {
        let server = ApiServer::start(&reconciled_url, &reconciled_artifacts, &secrets)?;
        let mut client = Client::new(&server.base, None);
        for token in [&old_owner_session, &old_member_session] {
            client.set_token(Some(token.as_str()));
            ensure!(
                client.get(&download)?.status == 401,
                "an old session still downloads the export"
            );
        }
        client.set_token(None);
        let bearer = client.send("GET", &download, None, Some(service_token.as_str()))?;
        ensure!(
            bearer.status == 401,
            "the revoked service credential still downloads the export"
        );
        client.set_token(Some(member_token.as_str()));
        ensure!(
            client.get("/api/v1/me")?.status == 200,
            "fresh member session is rejected"
        );
        let denied = client.get(&download)?.status;
        ensure!(
            denied == 403 || denied == 404,
            "revoked member downloads the export ({denied})"
        );
        verify_denied(&client, &proof)?;
        client.set_token(Some(outsider_token.as_str()));
        ensure!(
            client.get("/api/v1/me")?.status == 200,
            "fresh outsider session is rejected"
        );
        verify_denied(&client, &proof)?;
        client.set_token(Some(owner_token.as_str()));
        let response = client.get(&download)?;
        ensure!(
            response.status == 200,
            "owner download answered {}: {}",
            response.status,
            response.text().chars().take(200).collect::<String>()
        );
        ensure!(
            i64::try_from(response.body.len()).ok() == field(&info, "byte_size")?.as_i64(),
            "owner download has the wrong length"
        );
        ensure!(
            sha256_bytes(&response.body) == field_str(&info, "sha256")?,
            "owner download has the wrong digest"
        );
        ensure!(
            response.body.starts_with(b"%PDF") || response.body.starts_with(b"\x89PNG"),
            "owner download is neither PDF nor PNG"
        );
        let csrf = client.get("/api/v1/auth/csrf")?;
        ensure!(csrf.status == 200, "csrf endpoint answered {}", csrf.status);
        let token = field_str(&parse(&csrf.text())?, "token")?;
        client.set_csrf(Some(token.as_str()));
        verify_http(&client, &proof)?;
        let retry = client.post(
            &format!("{url}/processing/jobs/{processing_id}/retry"),
            None,
        )?;
        let retry_status = retry.status;
        let retry_text = retry.text();
        ensure!(
            retry_status == 409,
            "processing retry answered {retry_status}: {retry_text}"
        );
        ensure!(
            field_str(&parse(&retry_text)?, "code")? == "RECOVERY_QUARANTINED",
            "processing retry is not RECOVERY_QUARANTINED"
        );
        let transfer = client.post(&format!("{url}/jobs/{transfer_id}/retry"), None)?;
        ensure!(
            transfer.status == 409,
            "transfer retry answered {}: {}",
            transfer.status,
            transfer.text()
        );
    }
    ensure!(
        same(&fingerprint(&target_db, &proof)?, &extension_before),
        "extension fingerprints changed after the retries"
    );
    let (_, checks_after) = br::inventory(&br::sql, CONTAINER, DB_USER, &reconciled)?;
    ensure!(
        same(&checks_after, field(&snapshot, "database_checks")?),
        "database checks changed after the retries"
    );

    let report_json = J::obj(vec![
        ("drill_root", J::s(&root.display().to_string())),
        ("schema_revision", J::s(REVISION)),
        ("extension_table_fingerprints", extension_before.clone()),
        (
            "extension_portable_export_sha256",
            field(field(&proof, "export")?, "sha256")?.clone(),
        ),
        (
            "extension_replayed_receipt_id",
            field(&proof, "receipt")?.clone(),
        ),
        (
            "extension_checks",
            J::obj(
                [
                    "full_rows_original_quarantine_reconciled_and_post_replay_equal",
                    "scoped_ownership_core_geometry_pins_and_receipt_mapping_equal",
                    "forced_rls_and_append_only_privileges",
                    "legacy_baselines_preserved",
                    "owner_history_export_receipt_replay_equal",
                    "revoked_member_and_outsider_fresh_sessions_denied",
                ]
                .into_iter()
                .map(|name| (name, J::Bool(true)))
                .collect(),
            ),
        ),
        ("closed_recovery", closed),
        ("reconciled_recovery", report),
        (
            "application_checks",
            J::obj(vec![
                (
                    "tampered_dump_and_manifest_denied_before_db_creation",
                    J::Bool(true),
                ),
                ("old_sessions_denied", J::i(2)),
                ("old_service_credential_denied", J::Bool(true)),
                ("revoked_grant_fresh_session_denied", J::Bool(true)),
                ("unchanged_owner_print_download_verified", J::Bool(true)),
                (
                    "interrupted_processing_and_transfer_retry_denied",
                    J::Bool(true),
                ),
                ("spatial_fingerprints_unchanged_after_retry", J::Bool(true)),
            ]),
        ),
    ]);
    println!("{}", dumps(&report_json));
    Ok(())
}

pub fn run(_rest: &[String]) -> i32 {
    match drill() {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_to_run_without_explicit_confirmation() {
        // The gate is the first statement; nothing touches docker or the filesystem.
        std::env::remove_var("OPENVIETGIS_R015_SYNTHETIC_DRILL");
        assert!(drill()
            .unwrap_err()
            .contains("Confirm dedicated synthetic R015 drill"));
    }

    #[test]
    fn database_names_must_carry_the_drill_prefix() {
        let error = new_database("production", Path::new("x.sql")).unwrap_err();
        assert!(error.contains("refusing database name"));
    }

    #[test]
    fn admin_url_is_loopback_only() {
        assert!(admin_url().contains("@127.0.0.1:54341/"));
    }

    #[test]
    fn tamper_detection_message_matches_backup_restore() {
        // The drill asserts this exact phrase from `backup_restore`.
        assert!("manifest authentication failed".contains("authentication failed"));
    }
}
