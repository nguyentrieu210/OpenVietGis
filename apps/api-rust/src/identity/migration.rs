//! Operator CLI for the reviewed issuer/subject migration (SPEC 085 Part A §2).
//!
//! `--identity-migration plan <mapping.json>` read-only dry run with counts.
//! `--identity-migration apply <mapping.json> <operator-user-id> <plan-digest>`
//! `--identity-migration rollback <receipt.json> <operator-user-id>`
//! `--identity-migration retire-sessions <receipt.json> <operator-user-id>`
//!   cutover only, after the source issuer left the configuration: revokes
//!   every browser/native session and unused native grant of that issuer.
//! Uses the API's database variable (`OPENVIETGIS_DATABASE_URL`, then
//! `DATABASE_URL`) with the runtime role; prints JSON on stdout.

use std::ffi::OsString;
use std::io::Read;

use ovg_storage::identity_migration::{self as migration, MigrationError};
use ovg_storage::{DbPool, DbPoolConfig};
use serde::de::DeserializeOwned;
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

const MAX_FILE: u64 = 8 * 1024 * 1024;

pub(super) type CliResult<T> = Result<T, Box<dyn std::error::Error>>;

/// Parsed file plus the SHA-256 of its exact bytes (recorded in audit).
pub(super) fn read_json<T: DeserializeOwned>(path: &OsString) -> CliResult<(T, String)> {
    let mut text = String::new();
    std::fs::File::open(path)?
        .take(MAX_FILE + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > MAX_FILE {
        return Err("input file exceeds 8 MiB".into());
    }
    let digest = format!("{:x}", Sha256::digest(text.as_bytes()));
    Ok((serde_json::from_str(&text)?, digest))
}

/// Who ran the tool: the operator user ID alone is self-declared.
pub(super) fn execution(tool: &str, action: &str, input_sha256: Option<&str>) -> serde_json::Value {
    let var = |names: [&str; 2]| names.iter().find_map(|n| std::env::var(n).ok());
    json!({
        "tool": format!("openvietgis-api-rust {tool}"),
        "action": action,
        "input_sha256": input_sha256,
        "os_user": var(["USER", "USERNAME"]),
        "host": var(["HOSTNAME", "COMPUTERNAME"]),
    })
}

pub(super) fn arg_str(value: Option<OsString>, what: &str) -> CliResult<String> {
    value
        .ok_or_else(|| format!("missing {what}"))?
        .into_string()
        .map_err(|_| format!("invalid {what}").into())
}

pub(super) fn print(value: &impl serde::Serialize) -> CliResult<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

fn explain(error: MigrationError) -> Box<dyn std::error::Error> {
    match error {
        MigrationError::Invalid(msg) => msg.into(),
        MigrationError::Blocked(plan) => {
            let _ = print(&*plan);
            "plan has blocking findings; nothing was written".into()
        }
        // Never echo the new digest: it must come from a fresh, reviewed plan.
        MigrationError::DigestMismatch => {
            "database state changed since review; nothing was written; rerun plan and review it"
                .into()
        }
        MigrationError::Concurrent => {
            "a planned target identity changed concurrently; nothing was written".into()
        }
        MigrationError::Storage(error) => format!("storage error: {error:?}").into(),
    }
}

pub fn identity_migration_cli(mut args: impl Iterator<Item = OsString>) -> CliResult<()> {
    let action = arg_str(args.next(), "action (plan|apply|rollback|retire-sessions)")?;
    let file = args.next().ok_or("missing input file")?;
    let operator = match action.as_str() {
        "plan" => None,
        "apply" | "rollback" | "retire-sessions" => {
            Some(arg_str(args.next(), "operator user id")?.parse::<Uuid>()?)
        }
        _ => return Err("action must be plan, apply, rollback or retire-sessions".into()),
    };
    let digest = if action == "apply" {
        Some(arg_str(args.next(), "plan digest")?)
    } else {
        None
    };
    if args.next().is_some() {
        return Err("unexpected argument".into());
    }
    let url = std::env::var("OPENVIETGIS_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .map_err(|_| "OPENVIETGIS_DATABASE_URL or DATABASE_URL is required")?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async move {
        let pool = DbPool::connect_lazy(&url, DbPoolConfig::default())
            .map_err(|e| format!("database pool: {e:?}"))?;
        match (action.as_str(), operator, digest) {
            ("plan", _, _) => {
                let (input, _) = read_json::<migration::MigrationInput>(&file)?;
                print(&migration::dry_run(&pool, &input).await.map_err(explain)?)
            }
            ("apply", Some(operator), Some(digest)) => {
                let (input, sha) = read_json::<migration::MigrationInput>(&file)?;
                let context = execution("--identity-migration", "apply", Some(&sha));
                let receipt = migration::apply(&pool, &input, operator, &digest, &context)
                    .await
                    .map_err(explain)?;
                print(&receipt)
            }
            ("rollback", Some(operator), _) => {
                let (receipt, sha) = read_json::<migration::MigrationReceipt>(&file)?;
                let context = execution("--identity-migration", "rollback", Some(&sha));
                let report = migration::rollback(&pool, &receipt, operator, &context)
                    .await
                    .map_err(explain)?;
                print(&report)?;
                if report.complete() {
                    Ok(())
                } else {
                    Err(
                        "rollback left links in place; see source_link_missing/user_inactive"
                            .into(),
                    )
                }
            }
            ("retire-sessions", Some(operator), _) => {
                let (receipt, sha) = read_json::<migration::MigrationReceipt>(&file)?;
                let context = execution("--identity-migration", "retire-sessions", Some(&sha));
                let report = migration::retire_source_sessions(&pool, &receipt, operator, &context)
                    .await
                    .map_err(explain)?;
                print(&report)
            }
            _ => Err("invalid arguments".into()),
        }
    })
}
