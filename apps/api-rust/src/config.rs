//! Environment-backed runtime configuration for `openvietgis-api-rust`.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::path::PathBuf;

use ovg_storage::DbPoolConfig;
use serde::Deserialize;
use uuid::Uuid;

/// Configuration for one `OPENVIETGIS_OIDC_PROVIDERS` entry.
#[derive(Clone, Debug, Deserialize)]
pub struct OidcProvider {
    pub issuer: String,
    pub display_name: String,
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: Option<String>,
    /// SPEC 085 issuer migration: refuse sign-in for an issuer/subject that is
    /// not already linked instead of creating a new internal user. Enable for
    /// a replacement issuer until its reviewed subject migration is applied.
    #[serde(default)]
    pub require_existing_link: bool,
    /// Optional PEM trust anchor for this issuer in a loopback development API.
    #[serde(default)]
    pub development_loopback_ca_file: Option<PathBuf>,
}

#[derive(Clone)]
pub struct AppConfig {
    pub bind_addr: SocketAddr,
    pub database_url: Option<String>,
    pub db_pool: DbPoolConfig,
    pub log_json: bool,
    pub cors_origins: Vec<String>,
    pub session_cookie_name: String,
    pub session_cookie_secure: bool,
    pub session_secret: Option<String>,
    pub session_ttl_seconds: i64,
    pub web_base_url: String,
    pub api_public_base_url: String,
    pub oidc_providers: BTreeMap<String, OidcProvider>,
    pub csrf_secret: Option<String>,
    pub bootstrap_secret: Option<String>,
    pub artifact_store_dir: PathBuf,
    pub marketplace_catalog_path: Option<String>,
    pub marketplace_v2_catalog_path: Option<String>,
    pub marketplace_trust_policy_path: Option<String>,
    pub marketplace_trust_root_public_key: Option<String>,
    pub plugin_license_public_key: Option<String>,
    pub marketplace_v2_epoch: Option<u64>,
    pub marketplace_v2_runtime_enabled: bool,
    pub plugin_sandbox_payment_public_key: Option<String>,
    pub plugin_sandbox_offer_public_key: Option<String>,
    pub plugin_sandbox_offer_audience: Option<String>,
    pub marketplace_operator_public_key: Option<String>,
    pub marketplace_reviewer_user_ids: BTreeSet<Uuid>,
    pub service_version: String,
    /// Peers whose forwarded-proxy headers are honoured (`OPENVIETGIS_TRUSTED_PROXIES`); default loopback.
    pub trusted_proxies: crate::forwarded::TrustedProxies,
    /// Read-only cloud upload candidate routes (`OPENVIETGIS_CLOUD_UPLOADS_CANDIDATE=1`); off by default.
    pub cloud_uploads_candidate: bool,
    /// Multipart WRITE candidate routes: QA only, see [`cloud_write_candidate_enabled`].
    pub cloud_uploads_write_candidate: bool,
    /// House Numbering completion commands for the QA candidate.
    pub house_numbering_completion_candidate: bool,
}

/// Write candidate routes need `OPENVIETGIS_CLOUD_UPLOADS_WRITE_CANDIDATE=1` AND an
/// `OPENVIETGIS_ENVIRONMENT` of exactly development, test or qa; anything else stays off.
#[must_use]
pub fn cloud_write_candidate_enabled(flag: Option<&str>, environment: Option<&str>) -> bool {
    flag == Some("1") && matches!(environment, Some("development" | "test" | "qa"))
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            bind_addr: SocketAddr::from(([0, 0, 0, 0], 8080)),
            database_url: None,
            db_pool: DbPoolConfig::default(),
            log_json: false,
            cors_origins: vec![
                "http://127.0.0.1:5173".to_string(),
                "http://localhost:5173".to_string(),
                "http://127.0.0.1:5178".to_string(),
            ],
            session_cookie_name: "ovg_session".to_string(),
            session_cookie_secure: false,
            session_secret: None,
            session_ttl_seconds: 28_800,
            web_base_url: "http://127.0.0.1:5173".to_string(),
            api_public_base_url: "http://127.0.0.1:8000".to_string(),
            oidc_providers: BTreeMap::new(),
            csrf_secret: None,
            bootstrap_secret: None,
            artifact_store_dir: PathBuf::from("/tmp/openvietgis-artifacts"),
            marketplace_catalog_path: None,
            marketplace_v2_catalog_path: None,
            marketplace_trust_policy_path: None,
            marketplace_trust_root_public_key: None,
            plugin_license_public_key: None,
            marketplace_v2_epoch: None,
            marketplace_v2_runtime_enabled: false,
            plugin_sandbox_payment_public_key: None,
            plugin_sandbox_offer_public_key: None,
            plugin_sandbox_offer_audience: None,
            marketplace_operator_public_key: None,
            marketplace_reviewer_user_ids: BTreeSet::new(),
            service_version: env!("CARGO_PKG_VERSION").to_string(),
            trusted_proxies: crate::forwarded::TrustedProxies::loopback(),
            cloud_uploads_candidate: false,
            cloud_uploads_write_candidate: false,
            house_numbering_completion_candidate: false,
        }
    }
}

impl AppConfig {
    #[must_use]
    pub fn from_env() -> Self {
        let mut cfg = Self::default();
        if let Ok(addr) =
            std::env::var("OPENVIETGIS_BIND_ADDR").or_else(|_| std::env::var("OVG_BIND_ADDR"))
        {
            if let Ok(parsed) = addr.parse() {
                cfg.bind_addr = parsed;
            }
        }
        if let Ok(url) =
            std::env::var("OPENVIETGIS_DATABASE_URL").or_else(|_| std::env::var("DATABASE_URL"))
        {
            let trimmed = url.trim();
            if !trimmed.is_empty() {
                cfg.database_url = Some(trimmed.to_string());
            }
        }
        if let Ok(max_conn) = std::env::var("OPENVIETGIS_DB_MAX_CONNECTIONS")
            .or_else(|_| std::env::var("OVG_DB_MAX_CONNECTIONS"))
        {
            if let Ok(n) = max_conn.parse::<u32>() {
                cfg.db_pool.max_connections = n.clamp(1, 128);
            }
        }
        if let Ok(name) = std::env::var("OPENVIETGIS_SESSION_COOKIE_NAME") {
            cfg.session_cookie_name = name;
        }
        if let Ok(secure) = std::env::var("OPENVIETGIS_SESSION_COOKIE_SECURE") {
            cfg.session_cookie_secure = matches!(
                secure.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            );
        }
        cfg.session_secret = std::env::var("OPENVIETGIS_APPLICATION_SESSION_SECRET")
            .ok()
            .filter(|secret| !secret.is_empty());
        if let Ok(ttl) = std::env::var("OPENVIETGIS_SESSION_TTL_SECONDS") {
            if let Ok(seconds) = ttl.trim().parse::<i64>() {
                cfg.session_ttl_seconds = seconds.clamp(300, 604_800);
            }
        }
        if let Ok(url) = std::env::var("OPENVIETGIS_WEB_BASE_URL") {
            cfg.web_base_url = url;
        }
        if let Ok(list) = std::env::var("OPENVIETGIS_TRUSTED_PROXIES") {
            cfg.trusted_proxies = crate::forwarded::TrustedProxies::parse(&list);
        }
        if let Ok(url) = std::env::var("OPENVIETGIS_API_PUBLIC_BASE_URL") {
            cfg.api_public_base_url = url;
        }
        if let Ok(providers) = std::env::var("OPENVIETGIS_OIDC_PROVIDERS") {
            match serde_json::from_str(&providers) {
                Ok(parsed) => cfg.oidc_providers = parsed,
                Err(error) => {
                    tracing::error!(%error, "ignoring invalid OPENVIETGIS_OIDC_PROVIDERS")
                }
            }
        }
        if !cfg.bind_addr.ip().is_loopback()
            || !matches!(
                std::env::var("OPENVIETGIS_ENVIRONMENT").as_deref(),
                Ok("development" | "test")
            )
        {
            for provider in cfg.oidc_providers.values_mut() {
                if provider.development_loopback_ca_file.take().is_some() {
                    tracing::warn!("ignoring development OIDC CA on a non-local development API");
                }
            }
        }
        cfg.csrf_secret = std::env::var("OPENVIETGIS_CSRF_SECRET")
            .ok()
            .filter(|secret| !secret.is_empty());
        cfg.bootstrap_secret = std::env::var("OPENVIETGIS_BOOTSTRAP_SECRET")
            .ok()
            .filter(|secret| !secret.is_empty());
        cfg.cloud_uploads_candidate =
            std::env::var("OPENVIETGIS_CLOUD_UPLOADS_CANDIDATE").as_deref() == Ok("1");
        cfg.cloud_uploads_write_candidate = cloud_write_candidate_enabled(
            std::env::var("OPENVIETGIS_CLOUD_UPLOADS_WRITE_CANDIDATE")
                .ok()
                .as_deref(),
            std::env::var("OPENVIETGIS_ENVIRONMENT").ok().as_deref(),
        );
        if let Some(dir) = std::env::var_os("OPENVIETGIS_ARTIFACT_STORE_DIR") {
            cfg.artifact_store_dir = PathBuf::from(dir);
        }
        cfg.marketplace_catalog_path = std::env::var("OPENVIETGIS_MARKETPLACE_CATALOG_PATH")
            .ok()
            .filter(|v| !v.is_empty());
        cfg.marketplace_v2_catalog_path = std::env::var("OPENVIETGIS_MARKETPLACE_V2_CATALOG_PATH")
            .ok()
            .filter(|v| !v.is_empty());
        cfg.marketplace_trust_policy_path =
            std::env::var("OPENVIETGIS_MARKETPLACE_TRUST_POLICY_PATH")
                .ok()
                .filter(|v| !v.is_empty());
        cfg.marketplace_trust_root_public_key =
            std::env::var("OPENVIETGIS_MARKETPLACE_TRUST_ROOT_PUBLIC_KEY")
                .ok()
                .filter(|v| !v.is_empty());
        cfg.plugin_license_public_key = std::env::var("OPENVIETGIS_PLUGIN_LICENSE_PUBLIC_KEY")
            .ok()
            .filter(|v| !v.is_empty());
        cfg.marketplace_v2_epoch = std::env::var("OPENVIETGIS_MARKETPLACE_V2_EPOCH")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|v| *v > 0 && *v <= 9_007_199_254_740_991);
        cfg.house_numbering_completion_candidate =
            std::env::var("OPENVIETGIS_HOUSE_NUMBERING_COMPLETION_CANDIDATE").as_deref() == Ok("1")
                && matches!(
                    std::env::var("OPENVIETGIS_ENVIRONMENT").as_deref(),
                    Ok("development" | "test" | "qa")
                );
        cfg.marketplace_v2_runtime_enabled =
            std::env::var("OPENVIETGIS_MARKETPLACE_V2_RUNTIME_ENABLED").as_deref() == Ok("true");
        cfg.plugin_sandbox_offer_public_key =
            std::env::var("OPENVIETGIS_PLUGIN_SANDBOX_OFFER_PUBLIC_KEY")
                .ok()
                .filter(|v| !v.is_empty());
        cfg.plugin_sandbox_offer_audience =
            std::env::var("OPENVIETGIS_PLUGIN_SANDBOX_OFFER_AUDIENCE")
                .ok()
                .filter(|v| !v.is_empty());
        cfg.plugin_sandbox_payment_public_key =
            std::env::var("OPENVIETGIS_PLUGIN_SANDBOX_PAYMENT_PUBLIC_KEY")
                .ok()
                .filter(|v| !v.is_empty());
        cfg.marketplace_operator_public_key =
            std::env::var("OPENVIETGIS_MARKETPLACE_OPERATOR_PUBLIC_KEY")
                .ok()
                .filter(|v| !v.is_empty());
        if let Ok(raw) = std::env::var("OPENVIETGIS_MARKETPLACE_REVIEWER_USER_IDS") {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                if let Ok(ids) = serde_json::from_str::<Vec<Uuid>>(trimmed) {
                    cfg.marketplace_reviewer_user_ids = ids.into_iter().collect();
                } else {
                    let ids: BTreeSet<Uuid> = trimmed
                        .split(',')
                        .filter_map(|s| Uuid::parse_str(s.trim()).ok())
                        .collect();
                    if !ids.is_empty() {
                        cfg.marketplace_reviewer_user_ids = ids;
                    }
                }
            }
        }
        if let Ok(fmt) = std::env::var("OVG_LOG_FORMAT") {
            cfg.log_json = fmt.eq_ignore_ascii_case("json");
        }
        if let Ok(origins) = std::env::var("OVG_CORS_ORIGINS") {
            let parsed: Vec<String> = origins
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .collect();
            if !parsed.is_empty() {
                cfg.cors_origins = parsed;
            }
        }
        cfg
    }
}
