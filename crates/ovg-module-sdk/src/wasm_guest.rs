//! Admission for signed third-party Wasm guests (SPEC 085 C3/C5). Admission
//! never executes; the native sandbox accepts only the value returned here.
use crate::declarative::{
    authorize, Action, ActiveGrant, CommandPolicy, Consent, Document, Invocation, Slot,
};
use crate::release_v2::{
    catalog_membership_bytes, verify_bundle, Bundle, CatalogMember, ReleaseTrust,
};
use crate::trust::{fingerprint, VerifiedTrust};
use base64::{engine::general_purpose::STANDARD, Engine};
use chrono::{DateTime, Utc};
use ovg_core::{ActorType, AppError, TenantScope};
use semver::Version;
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_GUEST_BYTES: usize = 64 * 1024;
pub const GUEST_TIMEOUT_MS: u32 = 1_000;

/// Trusted host state for one invocation. Keys, policy, scope, grant, command
/// policies and the confirmation come from the authenticated host and its
/// persistence, never from the plugin or its request body.
pub struct GuestAdmission<'a> {
    pub bundle: &'a Bundle<'a>,
    pub release: &'a ReleaseTrust<'a>,
    pub trust: &'a VerifiedTrust,
    pub catalog_members: &'a [CatalogMember],
    pub platform: &'a str,
    pub api: &'a Version,
    pub scope: &'a TenantScope,
    pub grant: &'a ActiveGrant<'a>,
    pub policies: &'a BTreeMap<String, CommandPolicy>,
    pub command: &'a str,
    pub human_confirmed: bool,
    pub now: DateTime<Utc>,
}

/// One admitted invocation. Private fields and no `Clone`: it can only come from
/// [`admit`], and the executor consumes it, so revocation, grant and consent are
/// rechecked for every run. The host must limit guest input to `scope`.
pub struct AdmittedGuest {
    wasm: Vec<u8>,
    release_digest: String,
    scope: TenantScope,
    command: String,
}
impl AdmittedGuest {
    pub fn wasm(&self) -> &[u8] {
        &self.wasm
    }
    pub fn release_digest(&self) -> &str {
        &self.release_digest
    }
    pub fn scope(&self) -> &TenantScope {
        &self.scope
    }
    pub fn command(&self) -> &str {
        &self.command
    }
}

/// The guest is the signed contribution itself, so both release signatures bind
/// its bytes. Only read commands, confirmed by a human, are admissible.
pub fn admit(a: &GuestAdmission<'_>) -> Result<AdmittedGuest, AppError> {
    let denied = || AppError::forbidden("plugin guest not admitted");
    let unsupported =
        || AppError::validation("INVALID_PLUGIN_RUNTIME", "unsupported guest profile");
    let envelope = a.bundle.envelope;
    let wasm = a.bundle.contribution;
    if wasm.len() > MAX_GUEST_BYTES
        || !wasm.starts_with(b"\0asm")
        || !envelope.assets.is_empty()
        || !envelope.dependencies.is_empty()
    {
        return Err(unsupported());
    }
    let digest = verify_bundle(a.bundle, a.release, a.platform, a.api)?;
    let publisher = fingerprint(a.release.publisher_key.as_bytes());
    let policy = a.trust.policy();
    let fresh = DateTime::parse_from_rfc3339(&policy.expires_at)
        .is_ok_and(|expires| expires.with_timezone(&Utc) > a.now);
    // Licensed releases stay denied: no entitlement check is wired for guests.
    if !fresh
        || a.bundle.epoch != policy.catalog_epoch
        || policy.operator_key_id != fingerprint(a.release.operator_key.as_bytes())
        || publisher == a.trust.root_key_id()
        || !a.trust.permits(&digest, &publisher)
        || policy
            .commercial
            .as_ref()
            .is_some_and(|c| c.requires(&digest))
    {
        return Err(denied());
    }
    let membership = catalog_membership_bytes(a.bundle.epoch, a.catalog_members)?;
    let member = CatalogMember {
        envelope_digest: digest.clone(),
        publisher_signature: STANDARD.encode(a.bundle.publisher_signature.to_bytes()),
        operator_signature: STANDARD.encode(a.bundle.operator_signature.to_bytes()),
    };
    if fingerprint(&membership) != policy.catalog_membership_digest
        || !a.catalog_members.contains(&member)
    {
        return Err(denied());
    }
    let permissions: BTreeSet<String> = envelope.permissions.iter().cloned().collect();
    if *a.grant.release_permissions != permissions
        || !a.human_confirmed
        || a.scope.actor.actor_type != ActorType::Human
    {
        return Err(denied());
    }
    let command = a
        .policies
        .get(a.command)
        .filter(|p| p.consent == Consent::Read)
        .ok_or_else(denied)?;
    // Same scope, grant and permission preflight as declarative contributions.
    let document = Document {
        slot: Slot::Workspace,
        widgets: vec![],
        actions: vec![Action {
            id: a.command.to_owned(),
            command_id: a.command.to_owned(),
            permission: command.permission.clone(),
            consent: command.consent,
            timeout_ms: GUEST_TIMEOUT_MS,
            input: BTreeMap::new(),
        }],
    };
    authorize(
        &document,
        a.scope,
        a.grant,
        &Invocation {
            release_digest: &digest,
            action_id: a.command,
            input: &serde_json::json!({}),
            human_confirmed: a.human_confirmed,
        },
        a.policies,
    )?;
    Ok(AdmittedGuest {
        wasm: wasm.to_vec(),
        release_digest: digest,
        scope: a.scope.clone(),
        command: a.command.to_owned(),
    })
}
