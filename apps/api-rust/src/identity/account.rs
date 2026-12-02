//! Operator CLI for account operations (SPEC 085 Part A §1).
//!
//! `--identity-account suspend <user-id> <operator-user-id>`
//! `--identity-account restore <user-id> <operator-user-id>`
//! `--identity-account provision <account.json> <operator-user-id>`
//! Same database variables and JSON-on-stdout convention as the migration tool.

use std::ffi::OsString;

use ovg_storage::identity_account::{self as account, ProvisionInput};
use ovg_storage::{DbPool, DbPoolConfig};
use uuid::Uuid;

use super::migration::{arg_str, execution, print, read_json, CliResult};
use super::provider;
use crate::AppConfig;

pub fn identity_account_cli(mut args: impl Iterator<Item = OsString>) -> CliResult<()> {
    let action = arg_str(args.next(), "action (suspend|restore|provision)")?;
    if !matches!(action.as_str(), "suspend" | "restore" | "provision") {
        return Err("action must be suspend, restore or provision".into());
    }
    let target = args.next().ok_or("missing user id or input file")?;
    let operator = arg_str(args.next(), "operator user id")?.parse::<Uuid>()?;
    if args.next().is_some() {
        return Err("unexpected argument".into());
    }
    let config = AppConfig::from_env();
    let url = config
        .database_url
        .as_deref()
        .ok_or("OPENVIETGIS_DATABASE_URL or DATABASE_URL is required")?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let pool = DbPool::connect_lazy(url, DbPoolConfig::default())
            .map_err(|e| format!("database pool: {e:?}"))?;
        let result = if action == "provision" {
            let (input, sha) = read_json::<ProvisionInput>(&target)?;
            let selected = match input.provider.as_deref() {
                Some(id) => config.oidc_providers.get(id),
                None => provider::canonical(&config).map(|(_, p)| p),
            }
            .ok_or("identity provider is not configured")?;
            let context = execution("--identity-account", &action, Some(&sha));
            account::provision_account(&pool, &selected.issuer, &input, operator, &context).await
        } else {
            let user = arg_str(Some(target), "user id")?.parse::<Uuid>()?;
            let context = execution("--identity-account", &action, None);
            account::set_account_active(&pool, user, action == "restore", operator, &context).await
        };
        print(&result.map_err(|error| format!("{error:?}"))?)
    })
}
