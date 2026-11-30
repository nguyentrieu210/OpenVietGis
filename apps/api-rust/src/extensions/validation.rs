//! Load operator-signed v1 catalogs from the configured local file.
use crate::config::AppConfig;
use ovg_core::AppError;
pub use ovg_module_sdk::marketplace_v1::{
    decode_ed25519_public_key, marketplace_canonical, validate_catalog, verify_ed25519,
    CatalogRelease, MARKETPLACE_SCHEMA,
};
use serde_json::Value;
use std::{fs::File, io::Read};

pub fn load_catalog(config: &AppConfig) -> Result<Vec<CatalogRelease>, AppError> {
    match (
        config.marketplace_catalog_path.as_deref(),
        config.marketplace_operator_public_key.as_deref(),
    ) {
        (None, None) => Ok(Vec::new()),
        (Some(_), None) | (None, Some(_)) => Err(AppError::validation(
            "VALIDATION_ERROR",
            "marketplace trust configuration incomplete",
        )),
        (Some(path), Some(operator_public)) => {
            let invalid = || {
                AppError::validation(
                    "VALIDATION_ERROR",
                    "marketplace signature or catalog invalid",
                )
            };
            let file = File::open(path).map_err(|_| invalid())?;
            let mut data = Vec::new();
            file.take(ovg_module_sdk::marketplace_v1::CATALOG_BYTES + 1)
                .read_to_end(&mut data)
                .map_err(|_| invalid())?;
            if data.len() as u64 > ovg_module_sdk::marketplace_v1::CATALOG_BYTES {
                return Err(invalid());
            }
            let envelope: Value = serde_json::from_slice(&data).map_err(|_| invalid())?;
            let env_obj = envelope.as_object().ok_or_else(invalid)?;
            if env_obj.len() != 2
                || !env_obj.contains_key("payload")
                || !env_obj.contains_key("signature")
            {
                return Err(invalid());
            }
            let sig = env_obj["signature"].as_str().ok_or_else(invalid)?;
            verify_ed25519(operator_public, &env_obj["payload"], sig).map_err(|()| invalid())?;
            validate_catalog(&env_obj["payload"]).map_err(|_| invalid())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ovg_storage::extensions::validation::validate_generic;
    use ovg_storage::extensions::ManifestContractRow;
    use serde_json::json;
    use uuid::Uuid;

    fn manifest(key: &str, version: &str) -> ManifestContractRow {
        ManifestContractRow {
            id: Uuid::new_v4(),
            extension_key: key.to_owned(),
            version: version.to_owned(),
            api_compatibility: "1.x".to_owned(),
            display_name: "Demo".to_owned(),
            description: String::new(),
            permissions: json!(["ext.demo.read"]),
            commands: json!([]),
            capabilities: json!([]),
            entity_schemas: json!({"thing":{"fields":{"name":{"type":"text"}}}}),
            ui_contributions: json!([]),
            enabled: true,
        }
    }

    #[test]
    fn spec073_marketplace_v1_unicode_golden_signature_is_unchanged() {
        // Public RFC 8032 test key; signature generated independently with Python
        // using the existing developer CLI canonicalization. No production key.
        let public = "11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo=";
        let signature = "UHI02kNJlIHgIL/EnbUTKpbzZG+xOB8eQqf6Y3tYOzXrVtrQ9lhkwHggr5oRq1kfH42pOpNa5jVPk+NhjsWyCw==";
        let canonical = r#"{"manifest":{"api_compatibility":"1.x","capabilities":[],"commands":[],"description":"","display_name":"Số nhà Việt Nam","entity_schemas":{},"extension_key":"partner_demo_tool","permissions":[],"ui_contributions":[],"version":"1.0.0"},"publisher_id":"demo"}"#;
        let mut payload: Value = serde_json::from_str(canonical).unwrap();
        assert_eq!(
            marketplace_canonical(&payload).unwrap(),
            canonical.as_bytes()
        );
        assert!(verify_ed25519(public, &payload, signature).is_ok());
        payload["manifest"]["display_name"] = json!("Changed");
        assert!(verify_ed25519(public, &payload, signature).is_err());
        payload["manifest"]["display_name"] = json!("Số nhà Việt Nam");
        payload["manifest"]["mobile"] = json!({"schema_version": 2});
        assert!(verify_ed25519(public, &payload, signature).is_err());
    }

    #[test]
    fn generic_manifest_and_partner_contract_isolated() {
        let current = manifest("demo", "1.0.0");
        assert!(validate_generic(&current));

        let mut partner = manifest("partner_demo", "1.0.0");
        partner.permissions = json!([]);
        partner.entity_schemas = json!({});
        partner.capabilities = json!(["host_context", "map_view"]);
        partner.ui_contributions = json!([{
            "id":"partner_panel",
            "slot":"project_panel",
            "label":"Partner",
            "route_suffix":"/partner",
            "runtime":"sandboxed_iframe",
            "url":"https://partner.example.com/app",
            "sdk_version":"1.0"
        }]);
        assert!(validate_generic(&partner));
        partner.ui_contributions[0]["url"] = json!("https://openvietgis.cloud/app");
        assert!(!validate_generic(&partner));
    }
}
