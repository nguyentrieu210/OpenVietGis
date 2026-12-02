//! `ovg-migrate`: SPEC 085 native migration runner CLI (UNVERIFIED: not compiled
//! or run yet). Nothing is written to a database unless `--apply` is given.
//!
//! ovg-migrate status    [--dir D] [--version-table T]
//! ovg-migrate plan      [--dir D] [--version-table T] [--target REV]
//! ovg-migrate upgrade   [--dir D] [--version-table T] [--target REV|head] [--engine native|alembic|auto] [--apply]
//! ovg-migrate downgrade --target REV|base [--dir D] [--version-table T] [--engine native|alembic|auto] [--apply]
//! ovg-migrate lock      [--dir D]                     re-pin SQL checksums
//!
//! An applied downgrade, `--target base` included, is refused unless
//! `--allow-destructive <database name>` names the database of the migration URL.
//! The only exception is the local dev compose database (host localhost, 127.0.0.1 or
//! [::1], and the published port of that database: openvietgis and openvietgis_dev on
//! 54329, openvietgis_test on 54330) with OPENVIETGIS_ENVIRONMENT exactly development|test.
//! The environment string alone never relaxes the guard.
//! Only development/test may fall back to OPENVIETGIS_DATABASE_URL / DATABASE_URL, and
//! only when that URL is the local dev compose database; every other case needs
//! OPENVIETGIS_MIGRATION_DATABASE_URL.
//! ovg-migrate verify    [--dir D] [--alembic-versions DIR]
//!
//! ovg-migrate modules status|upgrade|downgrade [--modules-dir D] [--only KEY]
//!                       [--target REV|head|base] [--engine native|alembic|auto] [--apply]
//! ovg-migrate modules lock|verify [--modules-dir D] [--only KEY]
//!
//! The owner URL comes from `OPENVIETGIS_MIGRATION_DATABASE_URL` (never printed).
//! `--engine auto` (the default) follows `default_engine` in `revisions.lock.json`,
//! which is `native`. `--engine alembic` is the rollback/reference bridge to the
//! historical Python runner. `modules` runs every official module's own history
//! after Core (replaces `tools/migrate_official_modules.py`).

use std::path::PathBuf;
use std::process::{Command, ExitCode};

use ovg_storage::migrations::modules::{
    bridge_args as module_bridge_args, discover, run_module, ModuleMigrations,
};
use ovg_storage::migrations::{
    alembic_args, database_url_from_env, load_verified, status, validate_table_name, Direction,
    Lock, Policy, RevisionSet, Target, DEFAULT_VERSION_TABLE, LOCK_FILE,
};
use sqlx::{Connection, PgConnection};

struct Args {
    command: String,
    /// `modules` only: status | upgrade | downgrade | lock | verify.
    action: Option<String>,
    dir: PathBuf,
    modules_dir: PathBuf,
    only: Option<String>,
    version_table: String,
    target: Option<String>,
    apply: bool,
    engine: String,
    alembic_ini: String,
    alembic_bin: String,
    alembic_versions: Option<PathBuf>,
    python_bin: String,
    /// `--allow-destructive <database name>`: confirms a downgrade of anything but the local dev compose database.
    allow_destructive: Option<String>,
}

fn parse_args() -> Result<Args, String> {
    let mut raw = std::env::args().skip(1).peekable();
    let command = raw.next().ok_or("missing command")?;
    let action = if command == "modules" {
        if !raw.peek().is_some_and(|next| !next.starts_with("--")) {
            return Err("modules needs status, upgrade, downgrade, lock or verify".into());
        }
        raw.next()
    } else {
        None
    };
    let mut args = Args {
        command,
        action,
        dir: PathBuf::from("apps/api/migrations/sql"),
        modules_dir: PathBuf::from("modules"),
        only: None,
        version_table: DEFAULT_VERSION_TABLE.to_owned(),
        target: None,
        apply: false,
        engine: "auto".to_owned(),
        alembic_ini: "apps/api/alembic.ini".to_owned(),
        alembic_bin: "alembic".to_owned(),
        alembic_versions: None,
        python_bin: "python3".to_owned(),
        allow_destructive: None,
    };
    while let Some(flag) = raw.next() {
        if flag == "--apply" {
            args.apply = true;
            continue;
        }
        let value = raw.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--dir" => args.dir = PathBuf::from(value),
            "--modules-dir" => args.modules_dir = PathBuf::from(value),
            "--only" => args.only = Some(value),
            "--version-table" => args.version_table = value,
            "--target" => args.target = Some(value),
            "--engine" => args.engine = value,
            "--alembic-ini" => args.alembic_ini = value,
            "--alembic-bin" => args.alembic_bin = value,
            "--alembic-versions" => args.alembic_versions = Some(PathBuf::from(value)),
            "--python-bin" => args.python_bin = value,
            "--allow-destructive" => args.allow_destructive = Some(value),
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

fn load_dir_verified(args: &Args) -> Result<(RevisionSet, Lock), String> {
    load_verified(&args.dir).map_err(|e| e.to_string())
}

/// What this run may destroy, from the environment and the migration URL's database name.
fn policy_from_env(args: &Args) -> Result<Policy, String> {
    let url = database_url_from_env(|name| std::env::var(name).ok()).map_err(|e| e.to_string())?;
    Policy::new(
        std::env::var("OPENVIETGIS_ENVIRONMENT").ok(),
        &url,
        args.allow_destructive.clone(),
    )
    .map_err(|e| e.to_string())
}

async fn connect(args: &Args) -> Result<(PgConnection, Policy), String> {
    let url = database_url_from_env(|name| std::env::var(name).ok()).map_err(|e| e.to_string())?;
    let policy = policy_from_env(args)?;
    let conn = PgConnection::connect(&url)
        .await
        .map_err(|e| format!("database connect failed: {e}"))?;
    Ok((conn, policy))
}

/// Authorize an applied bridge downgrade and return the database it was authorized for, in
/// SQLAlchemy spelling. The bridge cannot plan, so any applied downgrade counts as destructive.
fn authorize_bridge(args: &Args, direction: Direction) -> Result<Option<String>, String> {
    if !args.apply || direction != Direction::Down {
        return Ok(None);
    }
    policy_from_env(args)?
        .authorize_destructive()
        .map_err(|e| e.to_string())?;
    let url = database_url_from_env(|name| std::env::var(name).ok()).map_err(|e| e.to_string())?;
    let pinned = match url.split_once("://") {
        Some(("postgres" | "postgresql", rest)) => format!("postgresql+psycopg://{rest}"),
        _ => url.clone(),
    };
    Ok(Some(pinned))
}

/// Run an external bridge command (no shell involved); a dry run only prints it.
/// `database_url` pins the child (environment only, never printed): the Python settings also
/// read `.env`, so without it a downgrade could reach another database than the authorized one.
fn bridge_command(
    apply: bool,
    program: &str,
    argv: &[String],
    database_url: Option<&str>,
) -> Result<(), String> {
    if !apply {
        println!("dry run, would execute: {program} {}", argv.join(" "));
        return Ok(());
    }
    let mut command = Command::new(program);
    command.args(argv);
    if let Some(url) = database_url {
        command.env("OPENVIETGIS_MIGRATION_DATABASE_URL", url);
    }
    let status = command
        .status()
        .map_err(|e| format!("cannot start {program}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} exited with {status}"))
    }
}

/// Compatibility bridge: the historical Alembic runner for Core.
fn bridge(args: &Args, direction: Direction, target: &str) -> Result<(), String> {
    let url = authorize_bridge(args, direction)?;
    let argv = alembic_args(&args.alembic_ini, direction, target);
    bridge_command(args.apply, &args.alembic_bin, &argv, url.as_deref())
}

fn parse_direction(command: &str) -> Direction {
    if command == "upgrade" {
        Direction::Up
    } else {
        Direction::Down
    }
}

fn selected_modules(args: &Args) -> Result<Vec<ModuleMigrations>, String> {
    let mut modules = discover(&args.modules_dir).map_err(|e| e.to_string())?;
    if let Some(only) = &args.only {
        modules.retain(|m| &m.key == only);
        if modules.is_empty() {
            return Err(format!("no migrating module named {only}"));
        }
    }
    Ok(modules)
}

async fn run_modules(args: &Args, action: &str) -> Result<(), String> {
    let modules = selected_modules(args)?;
    if modules.is_empty() {
        println!("No official module migrations to apply.");
        return Ok(());
    }
    match action {
        "lock" => {
            for module in &modules {
                let set = RevisionSet::load_dir(&module.dir).map_err(|e| e.to_string())?;
                let path = module.dir.join(LOCK_FILE);
                let previous = Lock::read(&path).ok();
                let lock = Lock::from_set(&set, previous.as_ref());
                let mut text = serde_json::to_string_pretty(&lock).map_err(|e| e.to_string())?;
                text.push('\n');
                std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
                println!("{}: pinned {} revisions", module.key, lock.revisions.len());
            }
            Ok(())
        }
        "verify" => {
            for module in &modules {
                let (_, lock) = load_verified(&module.dir).map_err(|e| e.to_string())?;
                if let Some(versions) = &args.alembic_versions {
                    lock.verify_python(versions).map_err(|e| e.to_string())?;
                }
                println!("{}: ok, {} revisions", module.key, lock.revisions.len());
            }
            Ok(())
        }
        "status" | "upgrade" | "downgrade" => {
            let direction = if action == "downgrade" {
                Direction::Down
            } else {
                Direction::Up
            };
            let default_target = if direction == Direction::Up {
                "head"
            } else {
                "base"
            };
            let target_text = args.target.as_deref().unwrap_or(default_target);
            let apply = args.apply && action != "status";
            let mut conn = None;
            let mut reports = Vec::new();
            let mut names: Vec<&str> = Vec::new();
            for module in &modules {
                // Each module follows its own lock's engine unless one was forced.
                let (_, lock) = load_verified(&module.dir).map_err(|e| e.to_string())?;
                let engine = if args.engine == "auto" {
                    lock.default_engine.as_str()
                } else {
                    args.engine.as_str()
                };
                if engine == "alembic" && action != "status" {
                    // migrate.py takes no revision: never run further than was asked.
                    let supported = match direction {
                        Direction::Up => matches!(target_text, "head" | "heads"),
                        Direction::Down => target_text == "base",
                    };
                    if !supported {
                        return Err(
                            "the Alembic module bridge only upgrades to head or downgrades to base"
                                .into(),
                        );
                    }
                    let url = authorize_bridge(args, direction)?;
                    let argv = module_bridge_args(&args.modules_dir, &module.key, direction);
                    bridge_command(args.apply, &args.python_bin, &argv, url.as_deref())?;
                    continue;
                }
                if conn.is_none() {
                    conn = Some(connect(args).await?);
                }
                let Some((conn, policy)) = conn.as_mut() else {
                    return Err("database connection unavailable".into());
                };
                let report = run_module(
                    conn,
                    module,
                    direction,
                    &Target::parse(target_text),
                    apply,
                    policy,
                )
                .await
                .map_err(|e| format!("module {}: {e}", module.key))?;
                if report.applied {
                    names.push(module.key.as_str());
                }
                reports.push(serde_json::json!({ "module": module.key, "report": report }));
            }
            print(&reports)?;
            if !names.is_empty() {
                println!("Official module migrations applied: {}", names.join(", "));
            }
            Ok(())
        }
        other => Err(format!("unknown modules action {other}")),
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
            let (_, lock) = load_dir_verified(&args)?;
            if let Some(versions) = &args.alembic_versions {
                lock.verify_python(versions).map_err(|e| e.to_string())?;
            }
            println!(
                "ok: {} revisions match their pinned checksums",
                lock.revisions.len()
            );
            Ok(())
        }
        "status" | "plan" => {
            let (set, _) = load_dir_verified(&args)?;
            let (mut conn, _) = connect(&args).await?;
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
                    &Policy::default(),
                )
                .await
            };
            print(&report.map_err(|e| e.to_string())?)
        }
        "upgrade" | "downgrade" => {
            let direction = parse_direction(&args.command);
            let target_text = match (&args.target, direction) {
                (Some(t), _) => t.clone(),
                (None, Direction::Up) => "head".to_owned(),
                (None, Direction::Down) => return Err("downgrade requires --target".into()),
            };
            let (set, lock) = load_dir_verified(&args)?;
            let engine = if args.engine == "auto" {
                lock.default_engine.as_str()
            } else {
                args.engine.as_str()
            };
            if engine == "alembic" {
                return bridge(&args, direction, &target_text);
            }
            let (mut conn, policy) = connect(&args).await?;
            let report = ovg_storage::migrations::run(
                &mut conn,
                &set,
                &args.version_table,
                direction,
                &Target::parse(&target_text),
                args.apply,
                &policy,
            )
            .await
            .map_err(|e| e.to_string())?;
            print(&report)
        }
        "modules" => {
            let action = args.action.clone().unwrap_or_default();
            run_modules(&args, &action).await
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrade_and_downgrade_map_to_directions() {
        assert_eq!(parse_direction("upgrade"), Direction::Up);
        assert_eq!(parse_direction("downgrade"), Direction::Down);
    }
}
