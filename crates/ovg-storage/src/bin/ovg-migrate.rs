//! `ovg-migrate`: SPEC 085 native migration runner CLI (UNVERIFIED: not compiled
//! or run yet). Nothing is written to a database unless `--apply` is given.
//!
//! ovg-migrate status    [--dir D] [--version-table T]
//! ovg-migrate plan      [--dir D] [--version-table T] [--target REV]
//! ovg-migrate upgrade   [--dir D] [--version-table T] [--target REV|head] [--engine native|alembic|auto] [--apply]
//! ovg-migrate downgrade --target REV|base [--dir D] [--version-table T] [--engine native|alembic|auto] [--apply]
//! ovg-migrate lock      [--dir D]                     re-pin SQL checksums
//! ovg-migrate verify    [--dir D] [--alembic-versions DIR]
//!
//! The owner URL comes from `OPENVIETGIS_MIGRATION_DATABASE_URL` (never printed).
//! `--engine alembic` is the compatibility bridge to the historical Python
//! runner; `--engine auto` follows `default_engine` in `revisions.lock.json`.

use std::path::PathBuf;
use std::process::{Command, ExitCode};

use ovg_storage::migrations::{
    alembic_args, database_url_from_env, status, validate_table_name, Direction, Lock,
    RevisionSet, Target, DEFAULT_VERSION_TABLE, LOCK_FILE,
};
use sqlx::{Connection, PgConnection};

struct Args {
    command: String,
    dir: PathBuf,
    version_table: String,
    target: Option<String>,
    apply: bool,
    engine: String,
    alembic_ini: String,
    alembic_bin: String,
    alembic_versions: Option<PathBuf>,
}

fn parse_args() -> Result<Args, String> {
    let mut raw = std::env::args().skip(1);
    let command = raw.next().ok_or("missing command")?;
    let mut args = Args {
        command,
        dir: PathBuf::from("apps/api/migrations/sql"),
        version_table: DEFAULT_VERSION_TABLE.to_owned(),
        target: None,
        apply: false,
        engine: "native".to_owned(),
        alembic_ini: "apps/api/alembic.ini".to_owned(),
        alembic_bin: "alembic".to_owned(),
        alembic_versions: None,
    };
    while let Some(flag) = raw.next() {
        if flag == "--apply" {
            args.apply = true;
            continue;
        }
        let value = raw.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--dir" => args.dir = PathBuf::from(value),
            "--version-table" => args.version_table = value,
            "--target" => args.target = Some(value),
            "--engine" => args.engine = value,
            "--alembic-ini" => args.alembic_ini = value,
            "--alembic-bin" => args.alembic_bin = value,
            "--alembic-versions" => args.alembic_versions = Some(PathBuf::from(value)),
            _ => return Err(format!("unknown option {flag}")),
        }
    }
    if !matches!(args.engine.as_str(), "native" | "alembic" | "auto") {
        return Err("--engine must be native, alembic or auto".into());
    }
    validate_table_name(&args.version_table).map_err(|e| e.to_string())?;
    Ok(args)
}

fn print<T: serde::Serialize>(value: &T) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    println!("{text}");
    Ok(())
}

/// Load the SQL history and require it to match its pinned checksums.
fn load_verified(args: &Args) -> Result<(RevisionSet, Lock), String> {
    let set = RevisionSet::load_dir(&args.dir).map_err(|e| e.to_string())?;
    let lock = Lock::read(&args.dir.join(LOCK_FILE)).map_err(|e| e.to_string())?;
    lock.verify(&set).map_err(|e| e.to_string())?;
    Ok((set, lock))
}

async fn connect() -> Result<PgConnection, String> {
    let url = database_url_from_env(|name| std::env::var(name).ok()).map_err(|e| e.to_string())?;
    PgConnection::connect(&url)
        .await
        .map_err(|e| format!("database connect failed: {e}"))
}

/// Compatibility bridge: the historical Alembic runner, no shell involved.
fn bridge(args: &Args, direction: Direction, target: &str) -> Result<(), String> {
    let argv = alembic_args(&args.alembic_ini, direction, target);
    if !args.apply {
        println!("dry run, would execute: {} {}", args.alembic_bin, argv.join(" "));
        return Ok(());
    }
    let status = Command::new(&args.alembic_bin)
        .args(&argv)
        .status()
        .map_err(|e| format!("cannot start {}: {e}", args.alembic_bin))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("alembic exited with {status}"))
    }
}

async fn run() -> Result<(), String> {
    let args = parse_args()?;
    match args.command.as_str() {
        "lock" => {
            let set = RevisionSet::load_dir(&args.dir).map_err(|e| e.to_string())?;
            let path = args.dir.join(LOCK_FILE);
            let previous = Lock::read(&path).ok();
            let lock = Lock::from_set(&set, previous.as_ref());
            let mut text = serde_json::to_string_pretty(&lock).map_err(|e| e.to_string())?;
            text.push('\n');
            std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
            println!("pinned {} revisions", lock.revisions.len());
            Ok(())
        }
        "verify" => {
            let (_, lock) = load_verified(&args)?;
            if let Some(versions) = &args.alembic_versions {
                lock.verify_python(versions).map_err(|e| e.to_string())?;
            }
            println!("ok: {} revisions match their pinned checksums", lock.revisions.len());
            Ok(())
        }
        "status" | "plan" => {
            let (set, _) = load_verified(&args)?;
            let mut conn = connect().await?;
            let target = Target::parse(args.target.as_deref().unwrap_or("head"));
            let report = if args.command == "status" {
                status(&mut conn, &set, &args.version_table).await
            } else {
                ovg_storage::migrations::run(
                    &mut conn,
                    &set,
                    &args.version_table,
                    Direction::Up,
                    &target,
                    false,
                )
                .await
            };
            print(&report.map_err(|e| e.to_string())?)
        }
        "upgrade" | "downgrade" => {
            let direction = if args.command == "upgrade" {
                Direction::Up
            } else {
                Direction::Down
            };
            let target_text = match (&args.target, direction) {
                (Some(t), _) => t.clone(),
                (None, Direction::Up) => "head".to_owned(),
                (None, Direction::Down) => return Err("downgrade requires --target".into()),
            };
            let (set, lock) = load_verified(&args)?;
            let engine = if args.engine == "auto" {
                lock.default_engine.as_str()
            } else {
                args.engine.as_str()
            };
            if engine == "alembic" {
                return bridge(&args, direction, &target_text);
            }
            let mut conn = connect().await?;
            let report = ovg_storage::migrations::run(
                &mut conn,
                &set,
                &args.version_table,
                direction,
                &Target::parse(&target_text),
                args.apply,
            )
            .await
            .map_err(|e| e.to_string())?;
            print(&report)
        }
        other => Err(format!("unknown command {other}")),
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("ovg-migrate: {message}");
            ExitCode::from(1)
        }
    }
}
