//! `HouseNumberingModule` implementing `ovg_module_sdk::OvgModule`.

use ovg_core::AppError;
use ovg_module_sdk::{
    ModuleCommandRequest, ModuleCommandResult, ModuleExecutionContext, ModuleManifest, OvgModule,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::domain::{locate_on_route, proposal_transition, DomainError, Rule};
use crate::numbering::{generate_street_numbers, NumberingRule};

fn invalid_payload(command: &str) -> AppError {
    AppError::validation(
        "INVALID_HOUSE_NUMBERING_PAYLOAD",
        format!("Invalid {command} request payload."),
    )
}

fn payload<T: for<'de> Deserialize<'de>>(request: &ModuleCommandRequest) -> Result<T, AppError> {
    serde_json::from_value(request.payload.clone())
        .map_err(|_| invalid_payload(&request.command_id))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RulePayload {
    version: String,
    left_odd: bool,
    suffix_style: String,
    max_distance_m: f64,
    #[serde(default)]
    authority_ref: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TransitionPayload {
    state: String,
    eligible: bool,
    #[serde(default)]
    rule: Option<RulePayload>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LocationPayload {
    x: f64,
    y: f64,
    crs: String,
    route: Vec<(f64, f64)>,
}

fn transition_conflict(error: DomainError) -> AppError {
    AppError::conflict("INVALID_PROPOSAL_TRANSITION", error.0)
}

/// Legal proposal state change only; persistence, revision and uniqueness stay in the SQL boundary.
fn transition_command(request: &ModuleCommandRequest, action: &str) -> Result<Value, AppError> {
    let body: TransitionPayload = payload(request)?;
    let rule = body
        .rule
        .map(|rule| {
            Rule::new(
                &rule.version,
                rule.left_odd,
                &rule.suffix_style,
                rule.max_distance_m,
                rule.authority_ref.as_deref(),
            )
        })
        .transpose()
        .map_err(transition_conflict)?;
    // Command-level authorization is the manifest permission; `approve` is the reviewer role.
    let reviewer = action == "approve";
    let state = proposal_transition(
        &body.state,
        action,
        reviewer,
        None,
        rule.as_ref(),
        body.eligible,
    )
    .map_err(transition_conflict)?;
    Ok(json!({ "state": state }))
}

#[derive(Debug, Default, Clone, Copy)]
pub struct HouseNumberingModule;

impl OvgModule for HouseNumberingModule {
    fn manifest(&self) -> ModuleManifest {
        serde_json::from_str(include_str!("../../manifest.json"))
            .expect("shipped house-numbering manifest must satisfy Rust SDK schema")
    }

    fn execute_command(
        &self,
        _ctx: &ModuleExecutionContext,
        request: &ModuleCommandRequest,
    ) -> Result<ModuleCommandResult, AppError> {
        match request.command_id.as_str() {
            "preview_numbering" => {
                let rule: NumberingRule =
                    serde_json::from_value(request.payload.clone()).map_err(|_| {
                        AppError::validation(
                            "INVALID_NUMBERING_PAYLOAD",
                            "Invalid preview_numbering request payload.",
                        )
                    })?;
                let proposals = generate_street_numbers(&rule)?;
                Ok(ModuleCommandResult {
                    command_id: request.command_id.clone(),
                    output: json!({
                        "count": proposals.len(),
                        "proposals": proposals,
                    }),
                })
            }
            "submit_proposal" => Ok(ModuleCommandResult {
                command_id: request.command_id.clone(),
                output: transition_command(request, "submit")?,
            }),
            "approve_proposal" => Ok(ModuleCommandResult {
                command_id: request.command_id.clone(),
                output: transition_command(request, "approve")?,
            }),
            "inspect_location" => {
                let body: LocationPayload = payload(request)?;
                let location = locate_on_route((body.x, body.y), &body.route, &body.crs)
                    .map_err(|error| AppError::validation("INVALID_ROUTE_LOCATION", error.0))?;
                Ok(ModuleCommandResult {
                    command_id: request.command_id.clone(),
                    output: json!({
                        "measure": location.measure,
                        "distance": location.distance,
                        "side": location.side,
                        "crs": location.crs,
                    }),
                })
            }
            // `apply_numbering` mutates persisted state; it runs only inside the SQL
            // transaction boundary (previews/{id}/apply), never as a pure module command.
            other => Err(AppError::not_found(format!(
                "command '{other}' is not executable as a pure module command"
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use ovg_core::{ActorContext, ActorType, Permission, TenantScope};
    use ovg_module_sdk::ModuleRegistry;
    use uuid::Uuid;

    #[test]
    fn rust_manifest_is_exactly_the_shipped_official_manifest() {
        let rust_manifest = serde_json::to_value(HouseNumberingModule.manifest()).unwrap();
        let shipped: serde_json::Value =
            serde_json::from_str(include_str!("../../manifest.json")).unwrap();
        assert_eq!(rust_manifest, shipped);
        HouseNumberingModule.manifest().validate().unwrap();
    }

    #[test]
    fn registers_with_sdk_and_executes_preview_numbering() {
        let mut registry = ModuleRegistry::new();
        registry.register(Arc::new(HouseNumberingModule)).unwrap();

        let manifests = registry.list_manifests();
        assert_eq!(manifests.len(), 1);
        assert_eq!(manifests[0].extension_key, "house_numbering");

        let ctx = ModuleExecutionContext {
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
            granted_extension_permissions: vec!["ext.house_numbering.assign".to_string()],
        };

        let res = registry
            .dispatch(
                "house_numbering",
                &ctx,
                &ModuleCommandRequest {
                    command_id: "preview_numbering".to_string(),
                    payload: json!({
                        "street_name": "Lê Lợi",
                        "alley_prefix": "8B",
                        "side": "right_even",
                        "start_number": 2,
                        "step": 2,
                        "count": 2
                    }),
                },
            )
            .unwrap();
        assert_eq!(res.output["count"], 2);
        assert_eq!(res.output["proposals"][0]["house_number"], "8B/2");
        assert_eq!(res.output["proposals"][1]["house_number"], "8B/4");
    }
    fn command(id: &str, payload: serde_json::Value) -> ModuleCommandRequest {
        ModuleCommandRequest {
            command_id: id.into(),
            payload,
        }
    }

    #[test]
    fn declared_pure_commands_use_the_shared_domain_rules() {
        let ctx = ModuleExecutionContext {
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
            granted_extension_permissions: vec![
                "ext.house_numbering.read".into(),
                "ext.house_numbering.edit".into(),
                "ext.house_numbering.approve".into(),
            ],
        };
        let mut registry = ModuleRegistry::new();
        registry.register(Arc::new(HouseNumberingModule)).unwrap();
        let run = |request| registry.dispatch("house_numbering", &ctx, &request);

        let submitted = run(command(
            "submit_proposal",
            json!({"state":"draft","eligible":true}),
        ));
        assert_eq!(submitted.unwrap().output["state"], "submitted");
        assert!(run(command(
            "submit_proposal",
            json!({"state":"draft","eligible":false})
        ))
        .is_err());
        let rule = json!({"version":"v1","left_odd":true,"suffix_style":"letters",
            "max_distance_m":150.0,"authority_ref":"QD-1"});
        let approved = run(command(
            "approve_proposal",
            json!({"state":"submitted","eligible":true,"rule":rule}),
        ));
        assert_eq!(approved.unwrap().output["state"], "approved");
        let draft_rule =
            json!({"version":"v1","left_odd":true,"suffix_style":"letters","max_distance_m":150.0});
        for payload in [
            json!({"state":"submitted","eligible":true,"rule":draft_rule}),
            json!({"state":"submitted","eligible":true}),
            json!({"state":"draft","eligible":true,"rule":rule}),
        ] {
            assert!(run(command("approve_proposal", payload)).is_err());
        }
        let located = run(command(
            "inspect_location",
            json!({"x":5.0,"y":1.0,"crs":"EPSG:3405","route":[[0.0,0.0],[10.0,0.0]]}),
        ))
        .unwrap();
        assert_eq!(located.output["measure"], 5.0);
        assert_eq!(located.output["side"], "left");
        assert!(run(command(
            "inspect_location",
            json!({"x":5.0,"y":1.0,"crs":" ","route":[[0.0,0.0],[10.0,0.0]]})
        ))
        .is_err());
        // Persistent mutation is not a pure command.
        assert!(run(command("apply_numbering", json!({}))).is_err());
    }

    #[test]
    fn official_module_identity_and_scope_are_preserved() {
        let mut registry = ModuleRegistry::new();
        registry.register(Arc::new(HouseNumberingModule)).unwrap();
        assert!(registry.register(Arc::new(HouseNumberingModule)).is_err());
        let manifest = registry.list_manifests().pop().unwrap();
        assert_eq!(manifest.version, "2.0.0");
        assert_eq!(manifest.extension_key, "house_numbering");
        let mut ctx = ModuleExecutionContext {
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
            granted_extension_permissions: vec!["ext.house_numbering.read".into()],
        };
        let request = ModuleCommandRequest {
            command_id: "preview_numbering".into(),
            payload: json!({"street_name":"Lê Lợi","alley_prefix":"8B","side":"right_even","start_number":2,"step":2,"count":2}),
        };
        assert!(registry
            .dispatch("house_numbering", &ctx, &request)
            .is_err());
        ctx.granted_extension_permissions = vec!["ext.house_numbering.assign".into()];
        assert!(registry.dispatch("house_numbering", &ctx, &request).is_ok());
        ctx.tenant.project_id = None;
        assert!(registry
            .dispatch("house_numbering", &ctx, &request)
            .is_err());
    }
}
