//! SPEC 085 identity provider abstraction. Sign-in, session issue and the
//! issuer+subject mapping are one OIDC path for every provider; only the
//! differences between providers live here. Rauthy is the target (C5); Kanidm
//! and Keycloak stay configurable for rollback.

use serde::Serialize;

use crate::config::{AppConfig, OidcProvider};

/// Derived from the `OPENVIETGIS_OIDC_PROVIDERS` key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProviderKind {
    Rauthy,
    Kanidm,
    Keycloak,
    Oidc,
}

/// Provider-hosted account pages (profile, email, password, passkey, MFA).
#[derive(Debug, Serialize)]
pub(crate) struct IdentityManagement {
    profile_url: String,
    credentials_url: String,
    logout_url: String,
}

impl ProviderKind {
    pub(crate) fn of(id: &str) -> Self {
        match id {
            "rauthy" => Self::Rauthy,
            "kanidm" => Self::Kanidm,
            "keycloak" => Self::Keycloak,
            _ => Self::Oidc,
        }
    }

    /// Extra authorization parameter that opens the provider's password change
    /// inside the OIDC redirect. Others change credentials on their account page.
    pub(crate) fn password_action(self) -> Option<(&'static str, &'static str)> {
        (self == Self::Keycloak).then_some(("kc_action", "UPDATE_PASSWORD"))
    }

    pub(crate) fn management(self, provider: &OidcProvider) -> Option<IdentityManagement> {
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
        match self {
            Self::Rauthy => {
                let path = url.path().trim_end_matches('/');
                path.ends_with("/auth/v1").then(|| IdentityManagement {
                    profile_url: format!("{origin}{path}/account"),
                    credentials_url: format!("{origin}{path}/account"),
                    logout_url: format!("{origin}{path}/oidc/logout"),
                })
            }
            Self::Kanidm => (url.path() == format!("/oauth2/openid/{}", provider.client_id)).then(
                || IdentityManagement {
                    profile_url: format!("{origin}/ui/profile"),
                    credentials_url: format!("{origin}/ui/update_credentials"),
                    logout_url: format!("{origin}/ui/logout"),
                },
            ),
            Self::Keycloak | Self::Oidc => None,
        }
    }
}

fn usable<'a>(config: &'a AppConfig, id: &str) -> Option<(&'a str, &'a OidcProvider)> {
    config
        .oidc_providers
        .get_key_value(id)
        .filter(|(_, provider)| !provider.client_id.trim().is_empty())
        .map(|(id, provider)| (id.as_str(), provider))
}

/// The authority for profile data and the default for provisioning:
/// `OPENVIETGIS_IDENTITY_PROVIDER` (the rollback switch), else the first
/// configured of Rauthy, Kanidm, Keycloak. An explicit unusable value selects
/// nothing rather than silently falling back.
pub(crate) fn canonical(config: &AppConfig) -> Option<(&str, &OidcProvider)> {
    match config.identity_provider.as_deref() {
        Some(id) => usable(config, id),
        None => ["rauthy", "kanidm", "keycloak"]
            .into_iter()
            .find_map(|id| usable(config, id)),
    }
}
