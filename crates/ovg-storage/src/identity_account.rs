//! SPEC 085 Part A §1 account operations for a server operator: suspension,
//! restore and provisioning. No schema change; the runtime role is enough. As
//! with the migration tool, the operator ID is self-declared and the audit also
//! records the execution context.

use ovg_core::AppError;
use ovg_core::Timestamp;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::identity::{lock_external_identity, lock_verified_email, ExternalIdentityClaims};
use crate::DbPool;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProvisionInput {
    /// Provider key; the canonical provider when absent.
    #[serde(default)]
    pub provider: Option<String>,
    pub subject: String,
    pub display_name: String,
    #[serde(default)]
    pub email: Option<String>,
}

fn db_error(error: sqlx::Error) -> AppError {
    AppError::internal(format!("identity account operation failed: {error}"))
}

async fn begin_as_operator(
    pool: &DbPool,
    operator: Uuid,
) -> Result<(Transaction<'static, Postgres>, String), AppError> {
    let mut tx = pool.inner().begin().await.map_err(db_error)?;
    sqlx::query(crate::rls::BIND_TENANT_GUCS_SQL)
        .bind("")
        .bind(operator.to_string())
        .bind("")
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    // FOR SHARE: the operator cannot be suspended while this operation commits.
    let display: Option<String> = sqlx::query_scalar(
        "SELECT display_name FROM identity.users WHERE id = $1 AND status = 'active' FOR SHARE",
    )
    .bind(operator)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db_error)?;
    let display =
        display.ok_or_else(|| AppError::bad_request("operator must be an active user"))?;
    Ok((tx, display))
}

async fn audit(
    tx: &mut Transaction<'_, Postgres>,
    operator: Uuid,
    display: &str,
    action: &str,
    user_id: Uuid,
    metadata: Value,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO audit.audit_events (
             id, organization_id, actor_type, actor_id, actor_display_snapshot,
             action, resource_type, resource_id, outcome, metadata, created_at
         ) VALUES ($1, NULL, 'human', $2, $3, $4, 'user', $5, 'success', $6, now())",
    )
    .bind(Uuid::new_v4())
    .bind(operator)
    .bind(display)
    .bind(action)
    .bind(user_id)
    .bind(metadata)
    .execute(&mut **tx)
    .await
    .map_err(db_error)?;
    Ok(())
}

/// Suspend (`active = false`) or restore an account. Both revoke every browser
/// session (native sessions hang off them), so a restored user signs in again,
/// including past any session issued by a login that raced the suspension.
/// Identity links, memberships, ownership and data are untouched. Service
/// principals and connector credentials are separate identities.
pub async fn set_account_active(
    pool: &DbPool,
    user_id: Uuid,
    active: bool,
    operator: Uuid,
    context: &Value,
) -> Result<Value, AppError> {
    if user_id == operator {
        return Err(AppError::bad_request(
            "operator cannot change their own account status",
        ));
    }
    let (mut tx, display) = begin_as_operator(pool, operator).await?;
    let previous: String =
        sqlx::query_scalar("SELECT status FROM identity.users WHERE id = $1 FOR NO KEY UPDATE")
            .bind(user_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_error)?
            .ok_or_else(|| AppError::not_found("user not found"))?;
    let status = if active { "active" } else { "disabled" };
    sqlx::query(
        "UPDATE identity.users SET status = $2, updated_at = now()
         WHERE id = $1 AND status <> $2",
    )
    .bind(user_id)
    .bind(status)
    .execute(&mut *tx)
    .await
    .map_err(db_error)?;
    let revoked = sqlx::query(
        "UPDATE identity.web_sessions SET revoked_at = now()
         WHERE user_id = $1 AND revoked_at IS NULL",
    )
    .bind(user_id)
    .execute(&mut *tx)
    .await
    .map_err(db_error)?
    .rows_affected();
    let receipt = json!({
        "user_id": user_id,
        "previous_status": previous,
        "status": status,
        "revoked_browser_sessions": revoked,
    });
    let action = if active {
        "identity.account_restored"
    } else {
        "identity.account_suspended"
    };
    audit(
        &mut tx,
        operator,
        &display,
        action,
        user_id,
        json!({ "result": receipt, "execution": context }),
    )
    .await?;
    tx.commit().await.map_err(db_error)?;
    Ok(receipt)
}

/// Pre-create an internal user bound to one issuer/subject, so a link-only
/// provider can admit a new person. Never merges: a linked subject or a known
/// email is refused. No session is issued and no membership is granted.
pub async fn provision_account(
    pool: &DbPool,
    issuer: &str,
    input: &ProvisionInput,
    operator: Uuid,
    context: &Value,
) -> Result<Value, AppError> {
    let subject = input.subject.as_str();
    let name = input.display_name.trim();
    let email = input.email.as_deref().map(str::trim);
    if subject.is_empty()
        || subject.chars().count() > 255
        || subject.chars().any(char::is_control)
        || name.is_empty()
        || name.chars().count() > 200
        || email.is_some_and(|e| {
            !(3..=320).contains(&e.chars().count())
                || !e.contains('@')
                || e.chars().any(char::is_whitespace)
        })
    {
        return Err(AppError::bad_request("invalid provisioning input"));
    }
    let (mut tx, display) = begin_as_operator(pool, operator).await?;
    // Same lock order as sign-in.
    lock_external_identity(&mut tx, issuer, subject).await?;
    let claims = ExternalIdentityClaims {
        issuer: issuer.to_owned(),
        subject: subject.to_owned(),
        display_name: name.to_owned(),
        email: email.map(str::to_owned),
        // Only used to take the email lock; stored as unverified below.
        email_verified: true,
    };
    let canonical_email = lock_verified_email(&mut tx, &claims).await?;
    let linked: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM identity.identity_links WHERE issuer = $1 AND subject = $2)",
    )
    .bind(issuer)
    .bind(subject)
    .fetch_one(&mut *tx)
    .await
    .map_err(db_error)?;
    if linked {
        return Err(AppError::bad_request(
            "external identity is already linked to an account",
        ));
    }
    if let Some(canonical_email) = canonical_email {
        let known: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM identity.users WHERE lower(btrim(email_snapshot)) = $1)
                 OR EXISTS (SELECT 1 FROM identity.identity_links
                            WHERE email_verified AND lower(btrim(email_snapshot)) = $1)",
        )
        .bind(canonical_email)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_error)?;
        if known {
            return Err(AppError::bad_request(
                "email already belongs to an account; link the identity to that account",
            ));
        }
    }
    let user_id = Uuid::new_v4();
    let link_id = Uuid::new_v4();
    let now = Timestamp::now();
    sqlx::query(
        "INSERT INTO identity.users (id, display_name, email_snapshot, status, created_at, updated_at)
         VALUES ($1, $2, $3, 'active', $4, $4)",
    )
    .bind(user_id)
    .bind(name)
    .bind(email)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(db_error)?;
    sqlx::query(
        "INSERT INTO identity.identity_links (
             id, user_id, issuer, subject, email_snapshot, email_verified,
             display_name_snapshot, created_at, last_login_at
         ) VALUES ($1, $2, $3, $4, $5, false, $6, $7, NULL)",
    )
    .bind(link_id)
    .bind(user_id)
    .bind(issuer)
    .bind(subject)
    .bind(email)
    .bind(name)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(db_error)?;
    let receipt = json!({
        "user_id": user_id,
        "identity_link_id": link_id,
        "issuer": issuer,
        "subject": subject,
    });
    audit(
        &mut tx,
        operator,
        &display,
        "identity.account_provisioned",
        user_id,
        json!({ "result": receipt, "execution": context }),
    )
    .await?;
    tx.commit().await.map_err(db_error)?;
    Ok(receipt)
}
