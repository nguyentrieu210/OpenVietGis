//! Isolated `land_asset` reference module (ADR-008): the second, independent vertical module
//! that proves the Core extension model is not house-numbering specific.
//!
//! Lifecycle is deliberately *manifest-only*: the module is registered through the generic
//! `/extensions/manifests` route and is NOT added to the official runtime registry (that would
//! turn the generic registration into `OFFICIAL_MANIFEST_REQUIRED`, which the retained
//! contract forbids for this key). Depends only on `ovg-module-sdk` and `ovg-core`.

use ovg_core::AppError;
use ovg_module_sdk::{
    ModuleCommandRequest, ModuleCommandResult, ModuleExecutionContext, ModuleManifest, OvgModule,
};
use serde::Deserialize;
use serde_json::{json, Value};

const MANIFEST: &str = include_str!("../../manifest.json");

/// Shipped manifest as raw JSON, byte-identical to what generic registration posts.
#[must_use]
pub fn manifest_json() -> Value {
    serde_json::from_str(MANIFEST).expect("shipped land-asset manifest is valid JSON")
}

/// `asset_inspection` entity (manifest `entity_schemas`); unknown fields are rejected.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct AssetInspection {
    asset_code: String,
    land_use_code: String,
    area_m2: f64,
    condition_score: i64,
    #[serde(default)]
    inspector_note: Option<String>,
}

/// Port of `build_inspection_payload`; the note defaults to the empty string.
#[must_use]
pub fn build_inspection_payload(
    asset_code: &str,
    land_use_code: &str,
    area_m2: f64,
    condition_score: i64,
    inspector_note: &str,
) -> Value {
    json!({
        "asset_code": asset_code,
        "land_use_code": land_use_code,
        "area_m2": area_m2,
        "condition_score": condition_score,
        "inspector_note": inspector_note,
    })
}

#[derive(Debug, Default, Clone, Copy)]
pub struct LandAssetModule;

impl OvgModule for LandAssetModule {
    fn manifest(&self) -> ModuleManifest {
        // Python `manifest.get("ui_contributions", [])`: the shipped file declares none.
        let mut value = manifest_json();
        value
            .as_object_mut()
            .expect("manifest is an object")
            .entry("ui_contributions")
            .or_insert_with(|| json!([]));
        serde_json::from_value(value).expect("shipped land-asset manifest satisfies the SDK schema")
    }

    fn execute_command(
        &self,
        _ctx: &ModuleExecutionContext,
        request: &ModuleCommandRequest,
    ) -> Result<ModuleCommandResult, AppError> {
        match request.command_id.as_str() {
            "record_asset_inspection" => {
                let invalid = |message: &str| {
                    AppError::validation("INVALID_ASSET_INSPECTION", message.to_owned())
                };
                let inspection: AssetInspection =
                    serde_json::from_value(request.payload.clone())
                        .map_err(|_| invalid("Invalid record_asset_inspection payload."))?;
                if inspection.asset_code.trim().is_empty()
                    || inspection.land_use_code.trim().is_empty()
                {
                    return Err(invalid("asset_code and land_use_code are required."));
                }
                if !inspection.area_m2.is_finite() || inspection.area_m2 < 0.0 {
                    return Err(invalid("area_m2 must be a finite non-negative number."));
                }
                Ok(ModuleCommandResult {
                    command_id: request.command_id.clone(),
                    output: build_inspection_payload(
                        &inspection.asset_code,
                        &inspection.land_use_code,
                        inspection.area_m2,
                        inspection.condition_score,
                        inspection.inspector_note.as_deref().unwrap_or_default(),
                    ),
                })
            }
            other => Err(AppError::not_found(format!(
                "command '{other}' is not declared by the land_asset manifest"
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ovg_core::{ActorContext, ActorType, Permission, TenantScope};
    use ovg_module_sdk::ModuleRegistry;
    use std::sync::Arc;
    use uuid::Uuid;

    fn ctx(permissions: &[&str]) -> ModuleExecutionContext {
        ModuleExecutionContext {
            tenant: TenantScope {
                organization_id: Uuid::new_v4(),
                workspace_id: None,
                project_id: Some(Uuid::new_v4()),
                actor: ActorContext {
                    actor_type: ActorType::Human,
                    actor_id: Uuid::new_v4(),
                    credential_id: None,
                    email: None,
                },
                permissions: vec![Permission::ProjectEdit],
            },
            granted_extension_permissions: permissions.iter().map(|p| (*p).to_owned()).collect(),
        }
    }

    fn inspect(payload: Value) -> ModuleCommandRequest {
        ModuleCommandRequest {
            command_id: "record_asset_inspection".into(),
            payload,
        }
    }

    #[test]
    fn manifest_is_the_shipped_reference_contract() {
        let manifest = LandAssetModule.manifest();
        manifest.validate().unwrap();
        assert_eq!(manifest.extension_key, "land_asset");
        assert_eq!(manifest.version, "1.0.0");
        assert_eq!(
            manifest.permissions,
            ["ext.land_asset.read", "ext.land_asset.inspect"]
        );
        assert_eq!(manifest.commands.len(), 1);
        assert!(manifest.ui_contributions.is_empty());
        // The generic-registration body must stay byte-for-byte the shipped file.
        let mut roundtrip = serde_json::to_value(&manifest).unwrap();
        roundtrip
            .as_object_mut()
            .unwrap()
            .remove("ui_contributions");
        assert_eq!(roundtrip, manifest_json());
    }

    #[test]
    fn payload_builder_matches_the_python_workflow() {
        assert_eq!(
            build_inspection_payload("LND-QN-0042", "ODT", 185.5, 5, "Verified boundary markers"),
            json!({
                "asset_code": "LND-QN-0042", "land_use_code": "ODT", "area_m2": 185.5,
                "condition_score": 5, "inspector_note": "Verified boundary markers",
            })
        );
        assert_eq!(
            build_inspection_payload("A", "B", 1.0, 1, "")["inspector_note"],
            ""
        );
    }

    #[test]
    fn dispatch_requires_the_inspect_permission_and_validates_the_entity() {
        let mut registry = ModuleRegistry::new();
        registry.register(Arc::new(LandAssetModule)).unwrap();
        let good = json!({"asset_code":"LND-01","land_use_code":"ODT","area_m2":185.5,
            "condition_score":5,"inspector_note":null});
        assert!(registry
            .dispatch(
                "land_asset",
                &ctx(&["ext.land_asset.read"]),
                &inspect(good.clone())
            )
            .is_err());
        let inspector = ctx(&["ext.land_asset.inspect"]);
        let out = registry
            .dispatch("land_asset", &inspector, &inspect(good))
            .unwrap();
        assert_eq!(out.output["inspector_note"], "");
        assert_eq!(out.output["area_m2"], 185.5);
        for bad in [
            json!({"asset_code":"L","land_use_code":"ODT","area_m2":1.0,"condition_score":true}),
            json!({"asset_code":"L","land_use_code":"ODT","area_m2":1.0,"condition_score":5.5}),
            json!({"asset_code":"L","land_use_code":"ODT","area_m2":"1","condition_score":5}),
            json!({"asset_code":"L","land_use_code":"ODT","area_m2":-1.0,"condition_score":5}),
            json!({"asset_code":" ","land_use_code":"ODT","area_m2":1.0,"condition_score":5}),
            json!({"asset_code":"L","land_use_code":"ODT","area_m2":1.0,"condition_score":5,"x":1}),
            json!({"land_use_code":"ODT","area_m2":1.0,"condition_score":5}),
        ] {
            assert!(registry
                .dispatch("land_asset", &inspector, &inspect(bad))
                .is_err());
        }
        let mut no_project = inspector;
        no_project.tenant.project_id = None;
        let valid = json!({"asset_code":"L","land_use_code":"O","area_m2":1.0,"condition_score":1});
        assert!(registry
            .dispatch("land_asset", &no_project, &inspect(valid))
            .is_err());
    }
}
