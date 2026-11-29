//! Job-scoped delegation policy, independent of credential authentication.
//!
//! This module does not create a TransferScope, authenticate a principal,
//! issue grants, or execute work. Callers must obtain every authority fact
//! from trusted storage under the same locks used to claim/publish an attempt.
use super::Job;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const MAX_ATTEMPTS: i32 = 5;
pub const STALE_ATTEMPT_MINUTES: i64 = 15;

fn date(v: &serde_json::Value) -> Option<DateTime<Utc>> {
    v.as_str()?.parse().ok()
}

/// Shared due/recovery decision for human and future delegated dispatch.
pub fn import_dispatchable(job: &Job, now: DateTime<Utc>) -> bool {
    if job.kind != "import" || !(0..MAX_ATTEMPTS).contains(&job.attempt_count) {
        return false;
    }
    match job.status.as_str() {
        "queued" => {
            job.attempt_count == 0 && date(&job.options["scheduled_at"]).is_some_and(|d| d <= now)
        }
        "recoverable_failed" => job.attempt_count >= 1,
        "active" => {
            job.attempt_count >= 1
                && date(&job.wire["updated_at"])
                    .is_some_and(|d| d <= now - Duration::minutes(STALE_ATTEMPT_MINUTES))
        }
        _ => false,
    }
}

/// Exact immutable reviewed import. These are identifiers and pins, not a
/// bearer token. A caller-supplied instance has no authorization value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportDelegation {
    pub grant_id: Uuid,
    pub organization_id: Uuid,
    pub project_id: Uuid,
    pub job_id: Uuid,
    pub operation_id: Uuid,
    pub source_asset_id: Uuid,
    pub source_sha256: String,
    pub request_fingerprint: String,
    pub inspection_fingerprint: String,
    pub grantor_user_id: Uuid,
    pub principal_id: Uuid,
    pub credential_id: Uuid,
    pub issued_at: DateTime<Utc>,
    pub not_before: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub max_attempt: i32,
}
impl ImportDelegation {
    pub fn valid(&self) -> bool {
        let ids = [
            self.grant_id,
            self.organization_id,
            self.project_id,
            self.job_id,
            self.operation_id,
            self.source_asset_id,
            self.grantor_user_id,
            self.principal_id,
            self.credential_id,
        ];
        ids.iter().all(|id| !id.is_nil())
            && [
                &self.source_sha256,
                &self.request_fingerprint,
                &self.inspection_fingerprint,
            ]
            .iter()
            .all(|s| ovg_module_sdk::entitlement::valid_hash(s))
            && self.issued_at <= self.not_before
            && self.not_before < self.expires_at
            && self.not_before.signed_duration_since(self.issued_at) <= Duration::days(30)
            && self.expires_at.signed_duration_since(self.not_before) <= Duration::hours(24)
            && (1..=MAX_ATTEMPTS).contains(&self.max_attempt)
    }
}

/// Live authority observations; not deserializable and not proof of
/// authorization. Future adapter must populate from locked authoritative rows.
pub struct AuthoritySnapshot<'a> {
    pub grant_id: Uuid,
    pub organization_id: Uuid,
    pub project_id: Uuid,
    pub grantor_user_id: Uuid,
    pub principal_id: Uuid,
    pub credential_id: Uuid,
    pub grant_active: bool,
    pub grantor_can_delegate: bool,
    pub principal_can_edit: bool,
    pub credential_active: bool,
    pub project_writable: bool,
    pub source_sha256: &'a str,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Denial {
    InvalidGrant,
    OutsideWindow,
    AuthorityChanged,
    JobChanged,
    NotDispatchable,
    AttemptLimit,
}

fn check_binding(
    g: &ImportDelegation,
    a: &AuthoritySnapshot<'_>,
    job: &Job,
    now: DateTime<Utc>,
) -> Result<(), Denial> {
    if !g.valid() {
        return Err(Denial::InvalidGrant);
    }
    if now < g.not_before || now >= g.expires_at {
        return Err(Denial::OutsideWindow);
    }
    if a.grant_id != g.grant_id
        || !a.grant_active
        || !a.grantor_can_delegate
        || !a.principal_can_edit
        || !a.credential_active
        || !a.project_writable
        || (
            a.organization_id,
            a.project_id,
            a.grantor_user_id,
            a.principal_id,
            a.credential_id,
        ) != (
            g.organization_id,
            g.project_id,
            g.grantor_user_id,
            g.principal_id,
            g.credential_id,
        )
    {
        return Err(Denial::AuthorityChanged);
    }
    let id = |key: &str| job.wire[key].as_str().and_then(|s| Uuid::parse_str(s).ok());
    if job.kind != "import"
        || job.id != g.job_id
        || job.source_asset_id != Some(g.source_asset_id)
        || id("organization_id") != Some(g.organization_id)
        || id("project_id") != Some(g.project_id)
        || id("operation_id") != Some(g.operation_id)
        || job.request_fingerprint != g.request_fingerprint
        || a.source_sha256 != g.source_sha256
        || job.wire["inspection_report"]["inspection_fingerprint"].as_str()
            != Some(&g.inspection_fingerprint)
        || date(&job.options["scheduled_at"]) != Some(g.not_before)
    {
        return Err(Denial::JobChanged);
    }
    Ok(())
}

/// Decide whether the next attempt is eligible, not whether it is claimed.
pub fn claim_eligible(
    g: &ImportDelegation,
    a: &AuthoritySnapshot<'_>,
    job: &Job,
    now: DateTime<Utc>,
) -> Result<i32, Denial> {
    check_binding(g, a, job, now)?;
    if job.attempt_count >= g.max_attempt {
        return Err(Denial::AttemptLimit);
    }
    if !import_dispatchable(job, now) {
        return Err(Denial::NotDispatchable);
    }
    Ok(job.attempt_count + 1)
}

/// Identity of the recorded attempt, loaded from durable storage, never
/// inferred from caller input or the original human job creator.
pub struct ClaimedAttempt {
    pub grant_id: Uuid,
    pub job_id: Uuid,
    pub number: i32,
    pub principal_id: Uuid,
    pub credential_id: Uuid,
}
/// Revalidate binding, live authority and the exact claimed active attempt
/// before publication. Does not substitute for the transactional attempt fence.
pub fn publication_eligible(
    g: &ImportDelegation,
    a: &AuthoritySnapshot<'_>,
    job: &Job,
    attempt: &ClaimedAttempt,
    now: DateTime<Utc>,
) -> Result<(), Denial> {
    check_binding(g, a, job, now)?;
    if !(1..=g.max_attempt).contains(&attempt.number) {
        return Err(Denial::AttemptLimit);
    }
    if attempt.grant_id != g.grant_id
        || attempt.job_id != g.job_id
        || attempt.principal_id != g.principal_id
        || attempt.credential_id != g.credential_id
    {
        return Err(Denial::AuthorityChanged);
    }
    if job.status != "active" || job.attempt_count != attempt.number {
        return Err(Denial::NotDispatchable);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn fixture() -> (ImportDelegation, Job, DateTime<Utc>) {
        let now = "2026-11-29T12:00:00Z".parse::<DateTime<Utc>>().unwrap();
        let g = ImportDelegation {
            grant_id: Uuid::new_v4(),
            organization_id: Uuid::new_v4(),
            project_id: Uuid::new_v4(),
            job_id: Uuid::new_v4(),
            operation_id: Uuid::new_v4(),
            source_asset_id: Uuid::new_v4(),
            grantor_user_id: Uuid::new_v4(),
            principal_id: Uuid::new_v4(),
            credential_id: Uuid::new_v4(),
            source_sha256: "a".repeat(64),
            request_fingerprint: "b".repeat(64),
            inspection_fingerprint: "c".repeat(64),
            issued_at: now - Duration::days(1),
            not_before: now,
            expires_at: now + Duration::hours(2),
            max_attempt: 2,
        };
        let j = Job {
            id: g.job_id,
            kind: "import".into(),
            status: "queued".into(),
            request_fingerprint: g.request_fingerprint.clone(),
            attempt_count: 0,
            source_asset_id: Some(g.source_asset_id),
            options: json!({"scheduled_at":now}),
            wire: json!({"organization_id":g.organization_id,"project_id":g.project_id,"operation_id":g.operation_id,"updated_at":now,"inspection_report":{"inspection_fingerprint":g.inspection_fingerprint}}),
        };
        (g, j, now)
    }
    fn authority(g: &ImportDelegation) -> AuthoritySnapshot<'_> {
        AuthoritySnapshot {
            grant_id: g.grant_id,
            organization_id: g.organization_id,
            project_id: g.project_id,
            grantor_user_id: g.grantor_user_id,
            principal_id: g.principal_id,
            credential_id: g.credential_id,
            grant_active: true,
            grantor_can_delegate: true,
            principal_can_edit: true,
            credential_active: true,
            project_writable: true,
            source_sha256: &g.source_sha256,
        }
    }
    fn attempt(g: &ImportDelegation, number: i32) -> ClaimedAttempt {
        ClaimedAttempt {
            grant_id: g.grant_id,
            job_id: g.job_id,
            number,
            principal_id: g.principal_id,
            credential_id: g.credential_id,
        }
    }
    #[test]
    fn exact_scope_window_attempt_and_publication() {
        let (g, mut j, n) = fixture();
        let a = authority(&g);
        assert_eq!(claim_eligible(&g, &a, &j, n), Ok(1));
        assert_eq!(
            claim_eligible(&g, &a, &j, n - Duration::seconds(1)),
            Err(Denial::OutsideWindow)
        );
        assert_eq!(
            claim_eligible(&g, &a, &j, g.expires_at),
            Err(Denial::OutsideWindow)
        );
        j.status = "active".into();
        j.attempt_count = 1;
        assert_eq!(publication_eligible(&g, &a, &j, &attempt(&g, 1), n), Ok(()));
        assert_eq!(claim_eligible(&g, &a, &j, n), Err(Denial::NotDispatchable));
        assert_eq!(claim_eligible(&g, &a, &j, n + Duration::minutes(15)), Ok(2));
        j.attempt_count = 2;
        assert_eq!(
            publication_eligible(&g, &a, &j, &attempt(&g, 1), n),
            Err(Denial::NotDispatchable)
        );
        assert_eq!(
            claim_eligible(&g, &a, &j, n + Duration::minutes(15)),
            Err(Denial::AttemptLimit)
        );
        j.status = "cancelled".into();
        assert!(publication_eligible(&g, &a, &j, &attempt(&g, 2), n).is_err());
    }
    #[test]
    fn live_authority_and_binding_changes_deny() {
        let (g, mut j, n) = fixture();
        for i in 0..8 {
            let mut a = authority(&g);
            match i {
                0 => a.grant_active = false,
                1 => a.grantor_can_delegate = false,
                2 => a.principal_can_edit = false,
                3 => a.credential_active = false,
                4 => a.project_writable = false,
                5 => a.credential_id = Uuid::new_v4(),
                6 => a.project_id = Uuid::new_v4(),
                _ => a.grant_id = Uuid::new_v4(),
            }
            assert_eq!(claim_eligible(&g, &a, &j, n), Err(Denial::AuthorityChanged));
        }
        let mut a = authority(&g);
        a.source_sha256 = "different";
        assert_eq!(claim_eligible(&g, &a, &j, n), Err(Denial::JobChanged));
        let a = authority(&g);
        j.wire["inspection_report"]["inspection_fingerprint"] = json!("different");
        assert_eq!(claim_eligible(&g, &a, &j, n), Err(Denial::JobChanged));
        j.wire["inspection_report"]["inspection_fingerprint"] = json!(g.inspection_fingerprint);
        j.options["scheduled_at"] = json!(n + Duration::seconds(1));
        assert_eq!(claim_eligible(&g, &a, &j, n), Err(Denial::JobChanged));
    }
    #[test]
    fn publication_rejects_other_worker_and_grant() {
        let (g, mut j, n) = fixture();
        let a = authority(&g);
        j.status = "active".into();
        j.attempt_count = 1;
        let mut p = attempt(&g, 1);
        p.principal_id = Uuid::new_v4();
        assert_eq!(
            publication_eligible(&g, &a, &j, &p, n),
            Err(Denial::AuthorityChanged)
        );
        p = attempt(&g, 1);
        p.credential_id = Uuid::new_v4();
        assert_eq!(
            publication_eligible(&g, &a, &j, &p, n),
            Err(Denial::AuthorityChanged)
        );
        p = attempt(&g, 1);
        p.grant_id = Uuid::new_v4();
        assert_eq!(
            publication_eligible(&g, &a, &j, &p, n),
            Err(Denial::AuthorityChanged)
        );
        assert_eq!(
            publication_eligible(&g, &a, &j, &attempt(&g, 1), g.expires_at),
            Err(Denial::OutsideWindow)
        );
    }
    #[test]
    fn malformed_grants_and_revoked_publication_deny() {
        let (g, mut j, n) = fixture();
        let mut bad = g.clone();
        bad.expires_at = n + Duration::hours(25);
        assert_eq!(
            claim_eligible(&bad, &authority(&bad), &j, n),
            Err(Denial::InvalidGrant)
        );
        bad = g.clone();
        bad.max_attempt = 6;
        assert!(!bad.valid());
        bad = g.clone();
        bad.grantor_user_id = Uuid::nil();
        assert!(!bad.valid());
        let mut wire = serde_json::to_value(&g).unwrap();
        wire["extra"] = json!(true);
        assert!(serde_json::from_value::<ImportDelegation>(wire).is_err());
        let mut a = authority(&g);
        a.grant_active = false;
        j.status = "active".into();
        j.attempt_count = 1;
        assert_eq!(
            publication_eligible(&g, &a, &j, &attempt(&g, 1), n),
            Err(Denial::AuthorityChanged)
        );
    }
}
