//! The identity provider. Sign-in, session issue and the issuer+subject mapping
//! are one generic OIDC path; Rauthy is the only identity authority.

use serde::Serialize;

use crate::config::{AppConfig, OidcProvider};

/// `OPENVIETGIS_OIDC_PROVIDERS` key of the identity authority.
pub(crate) const RAUTHY: &str = "rauthy";

/// Provider-hosted account pages (profile, email, password, passkey, MFA).
#[derive(Debug, Serialize)]
pub(crate) struct IdentityManagement {
    profile_url: String,
    credentials_url: String,
    logout_url: String,
}

pub(crate) fn management(provider: &OidcProvider) -> Option<IdentityManagement> {
    let url = url::Url::parse(&provider.issuer).ok()?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || provider.client_id.is_empty()
    {
        return None;
    }
    let origin = url.origin().ascii_serialization();
    let path = url.path().trim_end_matches('/');
    path.ends_with("/auth/v1").then(|| IdentityManagement {
        profile_url: format!("{origin}{path}/account"),
        credentials_url: format!("{origin}{path}/account"),
        logout_url: format!("{origin}{path}/oidc/logout"),
    })
}

/// The authority for profile data and the default for provisioning.
pub(crate) fn canonical(config: &AppConfig) -> Option<&OidcProvider> {
    config
        .oidc_providers
        .get(RAUTHY)
        .filter(|provider| !provider.client_id.trim().is_empty())
}
