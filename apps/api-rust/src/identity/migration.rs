//! Operator CLI for the reviewed issuer/subject migration (SPEC 085 Part A §2).
//!
//! `--identity-migration plan <mapping.json>` read-only dry run with counts.
//! `--identity-migration apply <mapping.json> <operator-user-id> <plan-digest>`
//! `--identity-migration rollback <receipt.json> <operator-user-id>`
//! Uses `DATABASE_URL` (the runtime role); prints JSON on stdout.

use std::ffi::OsString;
use std::io::Read;

use ovg_storage::identity_migration::{self as migration, MigrationError};
use ovg_storage::{DbPool, DbPoolConfig};
use serde::de::DeserializeOwned;
use uuid::Uuid;

const MAX_FILE: u64 = 8 * 1024 * 1024;

fn read_json<T: DeserializeOwned>(path: &OsString) -> Result<T, Box<dyn std::error::Error>> {
    let mut text = String::new();
    std::fs::File::open(path)?
        .take(MAX_FILE + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > MAX_FILE {
        return Err("input file exceeds 8 MiB".into());
    }
    Ok(serde_json::from_str(&text)?)
}

fn arg_str(value: Option<OsString>, what: &str) -> Result<String, Box<dyn std::error::Error>> {
    value
        .ok_or_else(|| format!("missing {what}"))?
        .into_string()
        .map_err(|_| format!("invalid {what}").into())
}

fn print(value: &impl serde::Serialize) -> Result<(), Box<dyn std::error::Error>> {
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
        MigrationError::DigestMismatch { expected, actual } => format!(
            "database state changed since review (expected digest {expected}, now {actual}); rerun plan"
        )
        .into(),
        MigrationError::Concurrent => {
            "a planned target subject was linked concurrently; nothing was written".into()
        }
        MigrationError::Storage(error) => format!("storage error: {error:?}").into(),
    }
}

pub fn identity_migration_cli(
    mut args: impl Iterator<Item = OsString>,
) -> Result<(), Box<dyn std::error::Error>> {
    let action = arg_str(args.next(), "action (plan|apply|rollback)")?;
    let file = args.next().ok_or("missing input file")?;
    let operator = match action.as_str() {
        "plan" => None,
        "apply" | "rollback" => Some(arg_str(args.next(), "operator user id")?.parse::<Uuid>()?),
        _ => return Err("action must be plan, apply or rollback".into()),
    };
    let digest = if action == "apply" {
        Some(arg_str(args.next(), "plan digest")?)
    } else {
        None
    };
    if args.next().is_some() {
        return Err("unexpected argument".into());
    }
    let url = std::env::var("DATABASE_URL").map_err(|_| "DATABASE_URL is required")?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async move {
        let pool = DbPool::connect_lazy(&url, DbPoolConfig::default())
            .map_err(|e| format!("database pool: {e:?}"))?;
        match (action.as_str(), operator, digest) {
            ("plan", _, _) => {
                let input: migration::MigrationInput = read_json(&file)?;
                print(&migration::dry_run(&pool, &input).await.map_err(explain)?)
            }
            ("apply", Some(operator), Some(digest)) => {
                let input: migration::MigrationInput = read_json(&file)?;
                print(
                    &migration::apply(&pool, &input, operator, &digest)
                        .await
                        .map_err(explain)?,
                )
            }
            ("rollback", Some(operator), _) => {
                let receipt: migration::MigrationReceipt = read_json(&file)?;
                print(
                    &migration::rollback(&pool, &receipt, operator)
                        .await
                        .map_err(explain)?,
                )
            }
            _ => Err("invalid arguments".into()),
        }
    })
}
