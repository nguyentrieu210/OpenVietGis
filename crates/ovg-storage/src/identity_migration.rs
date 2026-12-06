//! SPEC 085 Part A §2: reviewed, reversible issuer/subject migration that keeps
//! the canonical internal user ID. Only adds identity links for an explicit
//! operator-supplied subject mapping; never matches accounts by email, never
//! creates users and never touches the source issuer's links.

use std::collections::{BTreeMap, HashMap, HashSet};

use ovg_core::AppError;
use ovg_core::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Row, Transaction};
use uuid::Uuid;

use crate::DbPool;

pub const MAX_MAPPINGS: usize = 10_000;
const MAX_ISSUER: usize = 2048;
const MAX_SUBJECT: usize = 255;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MigrationInput {
    pub source_issuer: String,
    pub target_issuer: String,
    pub mappings: Vec<SubjectMapping>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct SubjectMapping {
    pub source_subject: String,
    pub target_subject: String,
}

/// One existing link row joined with its user's status.
#[derive(Clone, Debug)]
pub struct LinkRow {
    pub link_id: Uuid,
    pub user_id: Uuid,
    pub issuer: String,
    pub subject: String,
    pub user_status: String,
    /// Review evidence only; never used to decide or authorize a link.
    pub display_name_snapshot: Option<String>,
    pub email_snapshot: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct PlannedLink {
    pub user_id: Uuid,
    pub source_subject: String,
    pub target_subject: String,
    /// Source link snapshots so a reviewer can spot a shifted mapping row.
    pub source_display_name: Option<String>,
    pub source_email: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    pub kind: &'static str,
    pub blocking: bool,
    pub source_subject: Option<String>,
    pub target_subject: Option<String>,
    pub user_id: Option<Uuid>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Unmapped {
    pub user_id: Uuid,
    pub source_subject: String,
}

#[derive(Debug, Serialize, Default)]
pub struct Counts {
    pub source_links: usize,
    pub mappings: usize,
    pub to_link: usize,
    pub already_linked: usize,
    pub inactive_users: usize,
    pub unmapped_source_links: usize,
    pub blocking_findings: usize,
}

#[derive(Debug, Serialize)]
pub struct MigrationPlan {
    pub plan_digest: String,
    pub ready: bool,
    pub source_issuer: String,
    pub target_issuer: String,
    pub counts: Counts,
    pub to_link: Vec<PlannedLink>,
    pub already_linked: Vec<PlannedLink>,
    pub findings: Vec<Finding>,
    pub unmapped: Vec<Unmapped>,
}

#[derive(Debug)]
pub enum MigrationError {
    Invalid(&'static str),
    Blocked(Box<MigrationPlan>),
    /// The reviewed plan no longer matches the database; rerun the dry run.
    DigestMismatch,
    /// A concurrent sign-in or link claimed a planned target subject.
    Concurrent,
    Storage(AppError),
}

impl From<sqlx::Error> for MigrationError {
    fn from(error: sqlx::Error) -> Self {
        MigrationError::Storage(AppError::internal(format!("database error: {error}")))
    }
}

fn valid_issuer(issuer: &str) -> bool {
    issuer.len() <= MAX_ISSUER
        && issuer.starts_with("https://")
        && issuer.len() > "https://".len()
        && !issuer.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn valid_subject(subject: &str) -> bool {
    !subject.is_empty() && subject.len() <= MAX_SUBJECT && !subject.chars().any(char::is_control)
}

fn finding(
    kind: &'static str,
    blocking: bool,
    mapping: Option<&SubjectMapping>,
    user_id: Option<Uuid>,
) -> Finding {
    Finding {
        kind,
        blocking,
        source_subject: mapping.map(|m| m.source_subject.clone()),
        target_subject: mapping.map(|m| m.target_subject.clone()),
        user_id,
    }
}

/// Pure planner over the existing links of both issuers. Deterministic: the
/// digest binds the reviewed decision to the database state it was made on.
pub fn plan(
    input: &MigrationInput,
    source_links: &[LinkRow],
    target_links: &[LinkRow],
) -> Result<MigrationPlan, MigrationError> {
    if !valid_issuer(&input.source_issuer) || !valid_issuer(&input.target_issuer) {
        return Err(MigrationError::Invalid("issuers must be https URLs"));
    }
    if input.source_issuer == input.target_issuer {
        return Err(MigrationError::Invalid(
            "source and target issuer must differ",
        ));
    }
    if !(1..=MAX_MAPPINGS).contains(&input.mappings.len()) {
        return Err(MigrationError::Invalid(
            "mappings must contain 1..=10000 entries",
        ));
    }
    if input
        .mappings
        .iter()
        .any(|m| !valid_subject(&m.source_subject) || !valid_subject(&m.target_subject))
    {
        return Err(MigrationError::Invalid(
            "subjects must be 1..=255 bytes without control characters",
        ));
    }
    if source_links.iter().any(|l| l.issuer != input.source_issuer)
        || target_links.iter().any(|l| l.issuer != input.target_issuer)
    {
        return Err(MigrationError::Invalid(
            "link rows do not match the requested issuers",
        ));
    }

    let source: HashMap<&str, &LinkRow> = source_links
        .iter()
        .map(|l| (l.subject.as_str(), l))
        .collect();
    let target: HashMap<&str, &LinkRow> = target_links
        .iter()
        .map(|l| (l.subject.as_str(), l))
        .collect();
    let mut target_by_user: HashMap<Uuid, Vec<&str>> = HashMap::new();
    for link in target_links {
        target_by_user
            .entry(link.user_id)
            .or_default()
            .push(&link.subject);
    }
    let mut source_count: HashMap<&str, usize> = HashMap::new();
    let mut target_count: HashMap<&str, usize> = HashMap::new();
    for m in &input.mappings {
        *source_count.entry(&m.source_subject).or_default() += 1;
        *target_count.entry(&m.target_subject).or_default() += 1;
    }

    let mut findings = Vec::new();
    let mut to_link = Vec::new();
    let mut already_linked = Vec::new();
    let mut inactive = HashSet::new();
    let mut planned_for_user: BTreeMap<Uuid, &str> = BTreeMap::new();
    for m in &input.mappings {
        if source_count[m.source_subject.as_str()] > 1 {
            findings.push(finding("duplicate_source_subject", true, Some(m), None));
            continue;
        }
        if target_count[m.target_subject.as_str()] > 1 {
            findings.push(finding("duplicate_target_subject", true, Some(m), None));
            continue;
        }
        let Some(link) = source.get(m.source_subject.as_str()) else {
            findings.push(finding("source_subject_not_found", true, Some(m), None));
            continue;
        };
        let user = link.user_id;
        let planned = PlannedLink {
            user_id: user,
            source_subject: m.source_subject.clone(),
            target_subject: m.target_subject.clone(),
            source_display_name: link.display_name_snapshot.clone(),
            source_email: link.email_snapshot.clone(),
        };
        let existing = target.get(m.target_subject.as_str());
        if existing.is_some_and(|link| link.user_id != user) {
            // Linking would merge two internal accounts; never decide silently.
            findings.push(finding(
                "target_subject_linked_to_other_user",
                true,
                Some(m),
                Some(user),
            ));
            continue;
        }
        if target_by_user.get(&user).is_some_and(|subjects| {
            subjects
                .iter()
                .any(|&subject| subject != m.target_subject.as_str())
        }) {
            findings.push(finding(
                "user_has_other_target_link",
                true,
                Some(m),
                Some(user),
            ));
            continue;
        }
        if existing.is_some() {
            already_linked.push(planned);
            continue;
        }
        if let Some(previous) = planned_for_user.insert(user, &m.target_subject) {
            if previous != m.target_subject {
                findings.push(finding(
                    "user_mapped_to_multiple_targets",
                    true,
                    Some(m),
                    Some(user),
                ));
                continue;
            }
        }
        if link.user_status != "active" {
            // Blocking: the existing unlink function cannot roll back a link of
            // an inactive user, so migrate disabled accounts separately.
            inactive.insert(user);
            findings.push(finding("user_not_active", true, Some(m), Some(user)));
            continue;
        }
        to_link.push(planned);
    }
    // A user mapped twice keeps only blocking evidence; drop the first planned link.
    let doubled: HashSet<Uuid> = findings
        .iter()
        .filter(|f| f.kind == "user_mapped_to_multiple_targets")
        .filter_map(|f| f.user_id)
        .collect();
    to_link.retain(|p| !doubled.contains(&p.user_id));

    let mapped: HashSet<&str> = input
        .mappings
        .iter()
        .map(|m| m.source_subject.as_str())
        .collect();
    let mut unmapped: Vec<Unmapped> = source_links
        .iter()
        .filter(|l| !mapped.contains(l.subject.as_str()))
        .map(|l| Unmapped {
            user_id: l.user_id,
            source_subject: l.subject.clone(),
        })
        .collect();
    to_link.sort();
    already_linked.sort();
    findings.sort();
    unmapped.sort();

    let blocking = findings.iter().filter(|f| f.blocking).count();
    let digest_body = json!({
        "v": 1,
        "source_issuer": input.source_issuer,
        "target_issuer": input.target_issuer,
        "to_link": to_link,
        "already_linked": already_linked,
        "findings": findings,
        "unmapped": unmapped,
    });
    let plan_digest = format!("{:x}", Sha256::digest(digest_body.to_string().as_bytes()));
    Ok(MigrationPlan {
        plan_digest,
        ready: blocking == 0,
        source_issuer: input.source_issuer.clone(),
        target_issuer: input.target_issuer.clone(),
        counts: Counts {
            source_links: source_links.len(),
            mappings: input.mappings.len(),
            to_link: to_link.len(),
            already_linked: already_linked.len(),
            inactive_users: inactive.len(),
            unmapped_source_links: unmapped.len(),
            blocking_findings: blocking,
        },
        to_link,
        already_linked,
        findings,
        unmapped,
    })
}

async fn load_links(
    tx: &mut Transaction<'_, Postgres>,
    issuer: &str,
    lock: bool,
) -> Result<Vec<LinkRow>, MigrationError> {
    // When applying, FOR SHARE stops a concurrent unlink from changing the
    // reviewed rows. A read-only dry run cannot take row locks.
    let sql = if lock {
        "SELECT l.id, l.user_id, l.issuer, l.subject, u.status,
                l.display_name_snapshot, l.email_snapshot
         FROM identity.identity_links l JOIN identity.users u ON u.id = l.user_id
         WHERE l.issuer = $1 FOR SHARE OF l"
    } else {
        "SELECT l.id, l.user_id, l.issuer, l.subject, u.status,
                l.display_name_snapshot, l.email_snapshot
         FROM identity.identity_links l JOIN identity.users u ON u.id = l.user_id
         WHERE l.issuer = $1"
    };
    let rows = sqlx::query(sql).bind(issuer).fetch_all(&mut **tx).await?;
    rows.into_iter()
        .map(|r| {
            Ok(LinkRow {
                link_id: r.try_get("id")?,
                user_id: r.try_get("user_id")?,
                issuer: r.try_get("issuer")?,
                subject: r.try_get("subject")?,
                user_status: r.try_get("status")?,
                display_name_snapshot: r.try_get("display_name_snapshot")?,
                email_snapshot: r.try_get("email_snapshot")?,
            })
        })
        .collect()
}

async fn plan_in(
    tx: &mut Transaction<'_, Postgres>,
    input: &MigrationInput,
    lock: bool,
) -> Result<MigrationPlan, MigrationError> {
    let source = load_links(tx, &input.source_issuer, lock).await?;
    let target = load_links(tx, &input.target_issuer, lock).await?;
    plan(input, &source, &target)
}

/// Dry run: read-only transaction, no writes.
pub async fn dry_run(
    pool: &DbPool,
    input: &MigrationInput,
) -> Result<MigrationPlan, MigrationError> {
    let mut tx = pool.inner().begin().await?;
    sqlx::query("SET TRANSACTION READ ONLY")
        .execute(&mut *tx)
        .await?;
    let result = plan_in(&mut tx, input, false).await;
    tx.rollback().await?;
    result
}

async fn act_as(tx: &mut Transaction<'_, Postgres>, user: Uuid) -> Result<(), MigrationError> {
    sqlx::query("SELECT set_config('openvietgis.actor_user_id', $1, true)")
        .bind(user.to_string())
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn begin_as_operator(
    pool: &DbPool,
    operator: Uuid,
) -> Result<(Transaction<'static, Postgres>, String), MigrationError> {
    let mut tx = pool.inner().begin().await?;
    let display: Option<String> = sqlx::query_scalar(
        "SELECT display_name FROM identity.users WHERE id = $1 AND status = 'active'",
    )
    .bind(operator)
    .fetch_optional(&mut *tx)
    .await?;
    let display = display.ok_or(MigrationError::Invalid("operator must be an active user"))?;
    act_as(&mut tx, operator).await?;
    Ok((tx, display))
}

async fn audit(
    tx: &mut Transaction<'_, Postgres>,
    operator: Uuid,
    display: &str,
    action: &str,
    resource: (&str, Uuid),
    metadata: serde_json::Value,
) -> Result<(), MigrationError> {
    // Existing policy: platform-level events are attributed to a human actor.
    sqlx::query(
        "INSERT INTO audit.audit_events (
             id, organization_id, actor_type, actor_id, actor_display_snapshot,
             action, resource_type, resource_id, outcome, metadata, created_at
         ) VALUES ($1, NULL, 'human', $2, $3, $4, $5, $6, 'success', $7, $8)",
    )
    .bind(Uuid::new_v4())
    .bind(operator)
    .bind(display)
    .bind(action)
    .bind(resource.0)
    .bind(resource.1)
    .bind(metadata)
    .bind(Timestamp::now())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ReceiptLink {
    pub identity_link_id: Uuid,
    pub user_id: Uuid,
    pub target_subject: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MigrationReceipt {
    pub batch_id: Uuid,
    pub plan_digest: String,
    pub source_issuer: String,
    pub target_issuer: String,
    pub linked: Vec<ReceiptLink>,
    pub already_linked: usize,
}

/// Apply only the exact plan the operator reviewed. One transaction: either
/// every planned link and its audit event commit, or nothing does.
/// `context` records how the CLI was run (input digest, OS user, host) in
/// every audit row, because the operator user ID alone is self-declared.
pub async fn apply(
    pool: &DbPool,
    input: &MigrationInput,
    operator: Uuid,
    expected_digest: &str,
    context: &serde_json::Value,
) -> Result<MigrationReceipt, MigrationError> {
    let (mut tx, display) = begin_as_operator(pool, operator).await?;
    let plan = plan_in(&mut tx, input, true).await?;
    if !plan.ready {
        return Err(MigrationError::Blocked(Box::new(plan)));
    }
    if plan.plan_digest != expected_digest {
        return Err(MigrationError::DigestMismatch);
    }
    let batch_id = Uuid::new_v4();
    let now = Timestamp::now();
    let mut linked = Vec::with_capacity(plan.to_link.len());
    for p in &plan.to_link {
        // Snapshots stay empty until the user's first real sign-in fills them.
        let id: Option<Uuid> = sqlx::query_scalar(
            "INSERT INTO identity.identity_links (
                 id, user_id, issuer, subject, email_snapshot, email_verified,
                 display_name_snapshot, created_at, last_login_at
             ) VALUES ($1, $2, $3, $4, NULL, false, NULL, $5, NULL)
             ON CONFLICT (issuer, subject) DO NOTHING RETURNING id",
        )
        .bind(Uuid::new_v4())
        .bind(p.user_id)
        .bind(&plan.target_issuer)
        .bind(&p.target_subject)
        .bind(now)
        .fetch_optional(&mut *tx)
        .await?;
        let id = id.ok_or(MigrationError::Concurrent)?;
        audit(
            &mut tx,
            operator,
            &display,
            "identity.migration_link",
            ("identity_link", id),
            json!({
                "batch_id": batch_id, "plan_digest": plan.plan_digest, "user_id": p.user_id,
                "source_issuer": plan.source_issuer, "source_subject": p.source_subject,
                "target_issuer": plan.target_issuer, "target_subject": p.target_subject,
                "execution": context,
            }),
        )
        .await?;
        linked.push(ReceiptLink {
            identity_link_id: id,
            user_id: p.user_id,
            target_subject: p.target_subject.clone(),
        });
    }
    if !linked.is_empty() {
        // A self-service link committed after planning could leave a user with
        // two target-issuer accounts; abort rather than create that ambiguity.
        let users: Vec<Uuid> = linked.iter().map(|l| l.user_id).collect();
        let doubled: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM identity.identity_links
             WHERE issuer = $1 AND user_id = ANY($2)
             GROUP BY user_id HAVING count(*) > 1)",
        )
        .bind(&plan.target_issuer)
        .bind(&users)
        .fetch_one(&mut *tx)
        .await?;
        if doubled {
            return Err(MigrationError::Concurrent);
        }
        audit(
            &mut tx,
            operator,
            &display,
            "identity.migration_batch",
            ("identity_migration_batch", batch_id),
            json!({
                "plan_digest": plan.plan_digest, "source_issuer": plan.source_issuer,
                "target_issuer": plan.target_issuer, "counts": plan.counts,
                "execution": context,
            }),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(MigrationReceipt {
        batch_id,
        plan_digest: plan.plan_digest,
        source_issuer: plan.source_issuer,
        target_issuer: plan.target_issuer,
        linked,
        already_linked: plan.already_linked.len(),
    })
}

#[derive(Debug, Serialize, Default)]
pub struct RollbackReport {
    pub batch_id: Uuid,
    pub unlinked: usize,
    /// Link with the receipt's exact identity no longer present.
    pub not_found: Vec<Uuid>,
    /// User no longer holds a source-issuer link: removing the target link
    /// would not restore the pre-migration state. Nothing removed.
    pub source_link_missing: Vec<Uuid>,
    /// User is not active; the unlink function refuses. Link remains.
    pub user_inactive: Vec<Uuid>,
}

impl RollbackReport {
    /// Every receipt link that still exists was removed.
    pub fn complete(&self) -> bool {
        self.source_link_missing.is_empty() && self.user_inactive.is_empty()
    }
}

/// Remove exactly the links a receipt created, through the existing narrow
/// unlink function (keeps its last-identity guard; FK cascade ends sessions).
pub async fn rollback(
    pool: &DbPool,
    receipt: &MigrationReceipt,
    operator: Uuid,
    context: &serde_json::Value,
) -> Result<RollbackReport, MigrationError> {
    if !valid_issuer(&receipt.target_issuer)
        || !valid_issuer(&receipt.source_issuer)
        || receipt.source_issuer == receipt.target_issuer
        || receipt.linked.len() > MAX_MAPPINGS
    {
        return Err(MigrationError::Invalid("invalid migration receipt"));
    }
    let (mut tx, display) = begin_as_operator(pool, operator).await?;
    let mut report = RollbackReport {
        batch_id: receipt.batch_id,
        ..Default::default()
    };
    for link in &receipt.linked {
        // Use the same user-row lock as identity.unlink_identity before
        // checking for the surviving source link. A concurrent self-unlink
        // may have removed it while this transaction was waiting.
        let locked_user: Option<Uuid> = sqlx::query_scalar(
            "SELECT u.id FROM identity.users AS u
             WHERE u.id = $2 AND EXISTS (
                 SELECT 1 FROM identity.identity_links
                 WHERE id = $1 AND user_id = u.id AND issuer = $3 AND subject = $4
             )
             FOR NO KEY UPDATE OF u",
        )
        .bind(link.identity_link_id)
        .bind(link.user_id)
        .bind(&receipt.target_issuer)
        .bind(&link.target_subject)
        .fetch_optional(&mut *tx)
        .await?;
        if locked_user.is_none() {
            report.not_found.push(link.identity_link_id);
            continue;
        }
        // Only a link that still has the receipt's exact identity is eligible,
        // and only while the user keeps a source-issuer link to fall back on.
        let (matches, has_source): (bool, bool) = sqlx::query_as(
            "SELECT
                 EXISTS (SELECT 1 FROM identity.identity_links
                         WHERE id = $1 AND user_id = $2 AND issuer = $3 AND subject = $4),
                 EXISTS (SELECT 1 FROM identity.identity_links
                         WHERE user_id = $2 AND issuer = $5)",
        )
        .bind(link.identity_link_id)
        .bind(link.user_id)
        .bind(&receipt.target_issuer)
        .bind(&link.target_subject)
        .bind(&receipt.source_issuer)
        .fetch_one(&mut *tx)
        .await?;
        if !matches {
            report.not_found.push(link.identity_link_id);
            continue;
        }
        if !has_source {
            report.source_link_missing.push(link.identity_link_id);
            continue;
        }
        act_as(&mut tx, link.user_id).await?;
        let outcome: String = sqlx::query_scalar("SELECT identity.unlink_identity($1, $2)")
            .bind(link.user_id)
            .bind(link.identity_link_id)
            .fetch_one(&mut *tx)
            .await?;
        act_as(&mut tx, operator).await?;
        match outcome.as_str() {
            "unlinked" => {
                report.unlinked += 1;
                audit(
                    &mut tx,
                    operator,
                    &display,
                    "identity.migration_unlink",
                    ("identity_link", link.identity_link_id),
                    json!({"batch_id": receipt.batch_id, "user_id": link.user_id,
                           "target_issuer": receipt.target_issuer, "execution": context}),
                )
                .await?;
            }
            // The source link exists (checked above), so this cannot be the
            // last identity; the remaining refusal is an inactive user.
            _ => report.user_inactive.push(link.identity_link_id),
        }
    }
    tx.commit().await?;
    Ok(report)
}

#[derive(Debug, Serialize)]
pub struct SessionRetirement {
    pub batch_id: Uuid,
    pub source_issuer: String,
    pub web_sessions: u64,
    pub native_sessions: u64,
    pub native_grants: u64,
    /// False for a preview: the same statements ran and were rolled back.
    pub applied: bool,
}

/// Cutover step after `apply`, once the source issuer is removed from the
/// server configuration: end every browser session signed in through the
/// receipt's source issuer, every Desktop/Mobile session minted from one and
/// every unused native grant, so no old-issuer token outlives the switch even
/// if the issuer were configured again. Links and internal user IDs are kept,
/// so `rollback` still works; users sign in again through the target issuer.
/// Revocation itself is not reversible. With `apply == false` the same
/// statements run and are rolled back: a preview of the counts, no audit row.
pub async fn retire_source_sessions(
    pool: &DbPool,
    receipt: &MigrationReceipt,
    operator: Uuid,
    context: &serde_json::Value,
    apply: bool,
) -> Result<SessionRetirement, MigrationError> {
    if !valid_issuer(&receipt.target_issuer)
        || !valid_issuer(&receipt.source_issuer)
        || receipt.source_issuer == receipt.target_issuer
    {
        return Err(MigrationError::Invalid("invalid migration receipt"));
    }
    let (mut tx, display) = begin_as_operator(pool, operator).await?;
    let source = &receipt.source_issuer;
    // Native rows first: they are found through their parent browser session.
    let native_sessions = sqlx::query(
        "UPDATE identity.mobile_sessions AS m SET revoked_at = clock_timestamp()
         FROM identity.web_sessions AS s
         JOIN identity.identity_links AS l ON l.id = s.identity_link_id
         WHERE m.web_session_id = s.id AND l.issuer = $1 AND m.revoked_at IS NULL",
    )
    .bind(source)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    let native_grants = sqlx::query(
        "UPDATE identity.mobile_grants AS g SET used_at = clock_timestamp()
         FROM identity.web_sessions AS s
         JOIN identity.identity_links AS l ON l.id = s.identity_link_id
         WHERE g.web_session_id = s.id AND l.issuer = $1 AND g.used_at IS NULL",
    )
    .bind(source)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    let web_sessions = sqlx::query(
        "UPDATE identity.web_sessions AS s SET revoked_at = clock_timestamp()
         FROM identity.identity_links AS l
         WHERE l.id = s.identity_link_id AND l.issuer = $1 AND s.revoked_at IS NULL",
    )
    .bind(source)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if !apply {
        tx.rollback().await?;
        return Ok(SessionRetirement {
            batch_id: receipt.batch_id,
            source_issuer: source.clone(),
            web_sessions,
            native_sessions,
            native_grants,
            applied: false,
        });
    }
    audit(
        &mut tx,
        operator,
        &display,
        "identity.migration_sessions_retired",
        ("identity_migration_batch", receipt.batch_id),
        json!({
            "source_issuer": source, "target_issuer": receipt.target_issuer,
            "web_sessions": web_sessions, "native_sessions": native_sessions,
            "native_grants": native_grants, "execution": context,
        }),
    )
    .await?;
    tx.commit().await?;
    Ok(SessionRetirement {
        batch_id: receipt.batch_id,
        source_issuer: source.clone(),
        web_sessions,
        native_sessions,
        native_grants,
        applied: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "https://keycloak.example/realms/ovg";
    const DST: &str = "https://idm.example/oauth2/openid/ovg";

    fn row(issuer: &str, subject: &str, user: Uuid, status: &str) -> LinkRow {
        LinkRow {
            link_id: Uuid::new_v4(),
            user_id: user,
            issuer: issuer.into(),
            subject: subject.into(),
            user_status: status.into(),
            display_name_snapshot: Some(format!("Name {subject}")),
            email_snapshot: None,
        }
    }

    fn input(pairs: &[(&str, &str)]) -> MigrationInput {
        MigrationInput {
            source_issuer: SRC.into(),
            target_issuer: DST.into(),
            mappings: pairs
                .iter()
                .map(|(s, t)| SubjectMapping {
                    source_subject: (*s).into(),
                    target_subject: (*t).into(),
                })
                .collect(),
        }
    }

    fn kinds(plan: &MigrationPlan) -> Vec<&'static str> {
        plan.findings.iter().map(|f| f.kind).collect()
    }

    #[test]
    fn plans_links_to_existing_users_and_counts_unmapped() {
        let (a, b, c) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let source = vec![
            row(SRC, "kc-a", a, "active"),
            row(SRC, "kc-b", b, "disabled"),
            row(SRC, "kc-c", c, "active"),
        ];
        let plan = plan(&input(&[("kc-a", "kd-a")]), &source, &[]).unwrap();
        assert!(plan.ready);
        assert_eq!(plan.counts.to_link, 1);
        assert_eq!(plan.counts.unmapped_source_links, 2);
        assert!(plan.unmapped.iter().any(|u| u.user_id == c));
        let planned = &plan.to_link[0];
        assert_eq!(
            (planned.user_id, planned.target_subject.as_str()),
            (a, "kd-a")
        );
        // Review evidence from the source link, never a linking criterion.
        assert_eq!(planned.source_display_name.as_deref(), Some("Name kc-a"));
        assert!(plan.findings.is_empty());
    }

    #[test]
    fn inactive_user_blocks_because_rollback_could_not_remove_it() {
        let b = Uuid::new_v4();
        let source = vec![row(SRC, "kc-b", b, "disabled")];
        let plan = plan(&input(&[("kc-b", "kd-b")]), &source, &[]).unwrap();
        assert!(!plan.ready);
        assert!(plan.to_link.is_empty());
        assert_eq!(plan.counts.inactive_users, 1);
        assert_eq!(kinds(&plan), vec!["user_not_active"]);
    }

    #[test]
    fn already_linked_is_idempotent_and_digest_tracks_state() {
        let a = Uuid::new_v4();
        let source = vec![row(SRC, "kc-a", a, "active")];
        let request = input(&[("kc-a", "kd-a")]);
        let before = plan(&request, &source, &[]).unwrap();
        let again = plan(&request, &source, &[]).unwrap();
        assert_eq!(before.plan_digest, again.plan_digest);
        let after = plan(&request, &source, &[row(DST, "kd-a", a, "active")]).unwrap();
        assert!(after.ready);
        assert_eq!((after.counts.to_link, after.counts.already_linked), (0, 1));
        assert_ne!(before.plan_digest, after.plan_digest);
    }

    #[test]
    fn already_linked_target_must_be_the_users_only_subject_at_that_issuer() {
        let (user, unrelated) = (Uuid::new_v4(), Uuid::new_v4());
        let source = [row(SRC, "kc-a", user, "active")];
        let request = input(&[("kc-a", "kd-a")]);
        let mut target = vec![
            row(DST, "kd-a", user, "active"),
            row(DST, "kd-other-1", unrelated, "active"),
            row(DST, "kd-other-2", unrelated, "active"),
        ];

        let ready = plan(&request, &source, &target).unwrap();
        assert!(ready.ready);
        assert_eq!((ready.counts.to_link, ready.counts.already_linked), (0, 1));

        target.push(row(DST, "kd-a-extra", user, "active"));
        let blocked = plan(&request, &source, &target).unwrap();
        assert!(!blocked.ready);
        assert_eq!(
            (blocked.counts.to_link, blocked.counts.already_linked),
            (0, 0)
        );
        assert_eq!(blocked.counts.blocking_findings, 1);
        assert_eq!(kinds(&blocked), vec!["user_has_other_target_link"]);
        assert_ne!(ready.plan_digest, blocked.plan_digest);
    }

    #[test]
    fn collisions_and_ambiguity_block_without_partial_plan() {
        let (a, b, other) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let source = vec![
            row(SRC, "kc-a", a, "active"),
            row(SRC, "kc-a2", a, "active"),
            row(SRC, "kc-b", b, "active"),
        ];
        // Target already taken by a different internal user (e.g. auto-provisioned).
        let taken = vec![row(DST, "kd-b", other, "active")];
        let p = plan(&input(&[("kc-b", "kd-b")]), &source, &taken).unwrap();
        assert!(!p.ready);
        assert_eq!(kinds(&p), vec!["target_subject_linked_to_other_user"]);
        // User already has a different target account.
        let p = plan(
            &input(&[("kc-a", "kd-new")]),
            &source,
            &[row(DST, "kd-old", a, "active")],
        )
        .unwrap();
        assert_eq!(kinds(&p), vec!["user_has_other_target_link"]);
        // Two source identities of one user mapped to two target accounts.
        let p = plan(&input(&[("kc-a", "kd-1"), ("kc-a2", "kd-2")]), &source, &[]).unwrap();
        assert!(!p.ready);
        assert!(p.to_link.is_empty());
        // Duplicates and unknown subjects.
        let p = plan(
            &input(&[
                ("kc-a", "kd-1"),
                ("kc-a", "kd-2"),
                ("kc-b", "kd-1"),
                ("nope", "kd-9"),
            ]),
            &source,
            &[],
        )
        .unwrap();
        let k = kinds(&p);
        assert!(k.contains(&"duplicate_source_subject"));
        assert!(k.contains(&"duplicate_target_subject"));
        assert!(k.contains(&"source_subject_not_found"));
        assert!(!p.ready);
    }

    #[test]
    fn rejects_invalid_input() {
        let ok = |i: MigrationInput| plan(&i, &[], &[]);
        let mut same = input(&[("a", "b")]);
        same.target_issuer = SRC.into();
        assert!(matches!(ok(same), Err(MigrationError::Invalid(_))));
        let mut http = input(&[("a", "b")]);
        http.source_issuer = "http://keycloak.example".into();
        assert!(matches!(ok(http), Err(MigrationError::Invalid(_))));
        assert!(matches!(ok(input(&[])), Err(MigrationError::Invalid(_))));
        assert!(matches!(
            ok(input(&[("a", "")])),
            Err(MigrationError::Invalid(_))
        ));
        assert!(matches!(
            ok(input(&[("a\n", "b")])),
            Err(MigrationError::Invalid(_))
        ));
        let wrong = vec![row(DST, "a", Uuid::new_v4(), "active")];
        assert!(matches!(
            plan(&input(&[("a", "b")]), &wrong, &[]),
            Err(MigrationError::Invalid(_))
        ));
    }
}
