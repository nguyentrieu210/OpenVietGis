//! Native first-enrollment entry point: consumes the authenticated parent
//! grant using fixed HTTPS and an independently build-pinned server signer.
//! No API response, runtime environment or renderer message may provision a
//! trust key or widen the requested project/layers.
#[cfg(any(windows, test))]
use crate::{auth::Exchange, Error, R};
#[cfg(any(windows, test))]
use ovg_desktop_managed_bridge::enrollment::{EnrollmentProfile, PipeGrant};

#[cfg(any(windows, test))]
pub(crate) fn exchange_from_pipe(grant: PipeGrant, profile: &EnrollmentProfile) -> R<Exchange> {
    grant.validate(profile).map_err(|_| Error::Locked)?;
    let origin = crate::auth::checked_origin(&profile.origin).map_err(|_| Error::Invalid)?;
    let (code, verifier, device) = grant.into_secrets();
    Ok(Exchange {
        code,
        verifier,
        origin,
        device,
    })
}

#[cfg(windows)]
pub fn enroll_registered(
    grant: PipeGrant,
    profile: &EnrollmentProfile,
) -> R<crate::session::vault::Workspace> {
    use crate::{
        platform::OsClock,
        session::{vault, NativeSession, ServerTrust},
    };
    // Verify independently provisioned trust and never rotate or overwrite an
    // existing workspace on a new identity grant. Existing pending outbox data
    // requires a separate account-bound migration/recovery workflow.
    let trust = ServerTrust::new(&profile.origin, &profile.key_id, profile.public_key)?;
    vault::first_enrollment_available()?;
    let exchange = exchange_from_pipe(grant, profile)?;
    let mut session = NativeSession::exchange(exchange)?;
    let clock = OsClock::new()?;
    let scope = session.scope(profile.organization, profile.project)?;
    let package = match session.bootstrap(
        profile.organization,
        profile.project,
        &profile.layers,
        profile.request_edit,
        &trust,
        &clock,
    ) {
        Ok(package) => package,
        Err(error) => {
            let _ = session.revoke();
            return Err(error);
        }
    };
    vault::install_first_registered(scope, &profile.layers, trust, session, package)
}

#[cfg(windows)]
pub fn recover_registered(
    grant: PipeGrant,
    profile: &EnrollmentProfile,
) -> R<crate::session::vault::Workspace> {
    use crate::{
        platform::OsClock,
        session::{vault::Vault, NativeSession, ServerTrust},
    };
    let trust = ServerTrust::new(&profile.origin, &profile.key_id, profile.public_key)?;
    let exchange = exchange_from_pipe(grant, profile)?;
    let mut session = NativeSession::exchange(exchange)?;
    let scope = session.scope(profile.organization, profile.project)?;
    let package = match session.bootstrap(
        profile.organization,
        profile.project,
        &profile.layers,
        profile.request_edit,
        &trust,
        &OsClock::new()?,
    ) {
        Ok(package) => package,
        Err(error) => {
            let _ = session.revoke();
            return Err(error);
        }
    };
    // recover_login compares the authenticated fresh principal against
    // the sealed old owner before opening or mutating any old database.
    Vault::registered(profile.slot(), scope, &profile.layers, trust)?
        .recover_login(session, package)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use ovg_desktop_managed_bridge::{auth::AuthorizationGate, enrollment::read_grant};
    use uuid::Uuid;
    #[test]
    fn actual_native_pipe_grant_becomes_exact_pkce_exchange_without_trust_from_browser() {
        let profile = EnrollmentProfile::parse(
            "https://gis.example.invalid",
            "candidate-key",
            &"a1".repeat(32),
            &Uuid::from_u128(1).to_string(),
            &Uuid::from_u128(2).to_string(),
            &Uuid::from_u128(3).to_string(),
            "1",
        )
        .unwrap();
        let gate = AuthorizationGate::default();
        let device = Uuid::new_v4();
        let url = gate.begin(&profile.origin, device).unwrap();
        let params = url
            .query_pairs()
            .into_owned()
            .collect::<std::collections::HashMap<_, _>>();
        let code = format!("ovg_mc_{}", URL_SAFE_NO_PAD.encode([89; 32]));
        let mut callback = url::Url::parse("openvietgis-desktop://auth/callback").unwrap();
        callback.set_fragment(Some(
            &url::form_urlencoded::Serializer::new(String::new())
                .append_pair("code", &code)
                .append_pair("state", &params["state"])
                .append_pair("iss", &profile.origin)
                .finish(),
        ));
        gate.accept_callback(callback.as_str()).unwrap();
        let mut bytes = Vec::new();
        gate.take_native_grant()
            .unwrap()
            .write_to(&mut bytes, &profile)
            .unwrap();
        assert!(gate.take_native_grant().is_err());
        let wire = read_grant(&mut bytes.as_slice(), &profile).unwrap();
        let exchange = exchange_from_pipe(wire, &profile).unwrap();
        assert_eq!(*exchange.code, code);
        assert_eq!(
            exchange.origin.origin().ascii_serialization(),
            profile.origin
        );
        assert_eq!(exchange.device, device);
        use sha2::{Digest, Sha256};
        assert_eq!(
            URL_SAFE_NO_PAD.encode(Sha256::digest(exchange.verifier.as_bytes())),
            params["code_challenge"]
        );
    }
}
