//! UNVERIFIED (not compiled or run in the authoring pass).
//!
//! A handler that takes `ReadActor` accepts a verified service principal (bearer). FastAPI only
//! lets a machine principal through where its route used `authenticate_request`/`require_csrf`
//! with a service-capable scope; `model_vault._scope` (also used by `saved_scenes` and
//! `tilesets`), `terrain_preview`, the field local-storage confirmation and every Rust-only
//! route refuse it. This source-level test pins both lists so a new widening needs review
//! against the FastAPI route first.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Service-capable before this lane (editing/spatial guard); not changed by it.
const PREEXISTING_SERVICE_CAPABLE: &[&str] = &[
    "catalog.rs:page_features",
    "catalog.rs:get_feature",
    "catalog.rs:list_layers",
    "catalog.rs:get_layer",
    "catalog.rs:list_sources",
    "catalog.rs:list_changes",
    "catalog.rs:get_source",
    "catalog.rs:list_crs_profiles",
    "catalog.rs:get_map",
    "catalog.rs:map_history",
];

/// `file:handler` pairs widened by this lane whose FastAPI route accepts a service principal.
const MACHINE_ALLOWED: &[&str] = &[
    // maps.py: MapService accepts human and service_principal
    "catalog.rs:save_map",
    "catalog.rs:map_operation",
    // cartography.py / layout_designer.py: context_for, no actor check
    "cartography/mod.rs:get_layer_style",
    "cartography/mod.rs:list_layouts",
    "cartography/mod.rs:list_exports",
    "cartography/mod.rs:upsert_layer_style",
    "cartography/mod.rs:create_layout",
    "cartography/mod.rs:preview_layout_export",
    "cartography/mod.rs:export_layout",
    "cartography/mod.rs:download_export",
    "cartography/designer.rs:list_designer",
    "cartography/designer.rs:create_designer",
    "cartography/designer.rs:update_designer",
    "cartography/designer.rs:delete_designer",
    // external_sources.py: repository binds a verified service actor; the allowlist read has
    // no permission check (registering needs organization.manage_settings: human-only)
    "external_sources.rs:list_allowlist",
    "external_sources.rs:create_connection",
    "external_sources.rs:list_connections",
    "external_sources.rs:invalidate_cache",
    "external_sources.rs:revoke",
    "external_sources.rs:preview",
    "external_sources.rs:viewport",
    // field.py list/download/snapshot/revoke use authenticate_request
    "field_offline.rs:list_packages",
    "field_offline.rs:download_package",
    "field_offline.rs:download_snapshot",
    "field_offline.rs:revoke_package",
    // map_viewport.py
    "map_render.rs:viewport",
    "map_render.rs:display_extent",
    // SPEC 090 (Rust-only, no FastAPI route): OGC API Features, WFS and WMS exist for desktop GIS
    // and other agencies' service credentials. The extractor only picks the credential (bearer
    // header, else the session; a URL token is refused); `open` applies the same grants, ceiling and RLS as `read_as`, and is
    // the only route that also accepts an OGC-only credential (pinned below).
    "ogc/mod.rs:ogc_actor",
    // queries.py
    "queries.rs:execute_query",
    "queries.rs:create_saved_query",
    "queries.rs:list_saved_queries",
    "queries.rs:delete_saved_query",
    // raster.py: raster_scope has no actor check (terrain_preview adds one: guarded below)
    "raster_compute.rs:analyze",
    "raster_compute.rs:store",
    "raster_compute.rs:report",
    "raster_policy.rs:list_raster_layers",
    "raster_policy.rs:raster_tile",
    "raster_policy.rs:raster_file",
    "raster_policy.rs:delete_raster_layer",
    // workspaces.py / projects.py: require_tenant_access accepts a verified service credential
    "tenancy.rs:list_workspaces",
    "tenancy.rs:create_workspace",
    "tenancy.rs:update_workspace",
    "tenancy.rs:list_projects",
    "tenancy.rs:create_project",
    "tenancy.rs:get_project",
    "tenancy.rs:update_project",
    // transfers.py: the 11 routes use authenticate_request / require_csrf
    "transfers/mod.rs:upload_import_asset",
    "transfers/mod.rs:inspect_import_asset",
    "transfers/mod.rs:confirm_import",
    "transfers/mod.rs:preview_export",
    "transfers/mod.rs:confirm_export",
    "transfers/mod.rs:list_transfer_jobs",
    "transfers/mod.rs:get_transfer_job",
    "transfers/mod.rs:cancel_transfer_job",
    "transfers/mod.rs:retry_transfer_job",
    "transfers/mod.rs:get_derived_artifact",
    "transfers/mod.rs:download_derived_artifact",
];

/// Handlers that extract `ReadActor` only to authorize the scope first and then answer 403 for a
/// bearer (FastAPI order), or that are Rust-only. The body must contain the guard token.
const HUMAN_GUARDED: &[(&str, &str, &str)] = &[
    // model_vault.py
    ("three_d.rs", "list_models", "model_vault_human(&auth)?"),
    ("three_d.rs", "model_history", "model_vault_human(&auth)?"),
    ("three_d.rs", "download_model", "model_vault_human(&auth)?"),
    ("three_d.rs", "create_model", "model_vault_human(&auth)?"),
    ("three_d.rs", "revise_model", "model_vault_human(&auth)?"),
    // saved_scenes.py imports model_vault._scope
    ("three_d.rs", "create_scene", "model_vault_human(&auth)?"),
    ("three_d.rs", "revise_scene", "model_vault_human(&auth)?"),
    ("three_d.rs", "open_scene", "model_vault_human(&auth)?"),
    ("three_d.rs", "list_scenes", "model_vault_human(&auth)?"),
    ("three_d.rs", "scene_history", "model_vault_human(&auth)?"),
    // tilesets.py imports model_vault._scope
    ("tilesets.rs", "list_tilesets", "tileset_human(&auth)?"),
    ("tilesets.rs", "create_tileset", "tileset_human(&auth)?"),
    ("tilesets.rs", "generate_tileset", "tileset_human(&auth)?"),
    ("tilesets.rs", "get_tile_feature", "tileset_human(&auth)?"),
    (
        "tilesets.rs",
        "locate_tile_feature",
        "tileset_human(&auth)?",
    ),
    ("tilesets.rs", "get_manifest", "tileset_human(&auth)?"),
    ("tilesets.rs", "get_tile", "tileset_human(&auth)?"),
    // terrain.py: "Terrain preview requires human project access"; georeference is Rust-only
    ("raster_compute.rs", "terrain", "human_only("),
    ("raster_compute.rs", "georeference", "human_only("),
    // Rust-only MVT tile route
    ("map_render.rs", "vector_tile", "!auth.is_human()"),
    // Rust-only transfer routes (retry-pinned, import delegations)
    (
        "transfers/mod.rs",
        "prepare_import_delegation",
        "human_only(&auth)?",
    ),
    (
        "transfers/mod.rs",
        "list_import_delegations",
        "human_only(&auth)?",
    ),
    (
        "transfers/mod.rs",
        "revoke_import_delegation",
        "human_only(&auth)?",
    ),
    (
        "transfers/mod.rs",
        "retry_pinned_transfer_job",
        "human_only(&auth)?",
    ),
    // Rust-only ADR-010 Cloud Drive candidate: browser sessions only
    (
        "transfers/mod.rs",
        "list_cloud_uploads",
        "human_only(&auth)?",
    ),
    ("transfers/mod.rs", "get_cloud_quota", "human_only(&auth)?"),
    ("transfers/mod.rs", "get_cloud_upload", "human_only(&auth)?"),
    (
        "transfers/cloud.rs",
        "start_cloud_upload",
        "human_only(&auth)?",
    ),
    (
        "transfers/cloud.rs",
        "verify_cloud_resume",
        "human_only(&auth)?",
    ),
    (
        "transfers/cloud.rs",
        "presign_cloud_part",
        "human_only(&auth)?",
    ),
    (
        "transfers/cloud.rs",
        "complete_cloud_upload",
        "human_only(&auth)?",
    ),
    (
        "transfers/cloud.rs",
        "abort_cloud_upload",
        "human_only(&auth)?",
    ),
    ("raster_compute.rs", "publish_cloud", "!auth.is_human()"),
    ("raster_policy.rs", "raster_tilejson", "!auth.is_human()"),
];

/// Handlers that authenticate a bearer and then reach a permission check no resource role can
/// pass (FastAPI: 401 only for an invalid credential, 403 `missing permission` otherwise):
/// (file, handler, file holding the check, function holding it, permission token).
const SERVICE_DENIED_BY_PERMISSION: &[(&str, &str, &str, &str, &str)] = &[
    (
        "external_sources.rs",
        "register_allowlist",
        "../../../crates/ovg-storage/src/external_sources.rs",
        "register_allowlist",
        "ORGANIZATION_MANAGE_SETTINGS",
    ),
    (
        "ops.rs",
        "get_entitlement",
        "ops.rs",
        "get_entitlement",
        "ORGANIZATION_READ",
    ),
    (
        "ops.rs",
        "put_entitlement",
        "ops.rs",
        "put_entitlement",
        "ORGANIZATION_MANAGE_SETTINGS",
    ),
];

fn sources(directory: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(directory).expect("read src directory") {
        let path = entry.expect("directory entry").path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

fn src_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn read(relative: &str) -> String {
    std::fs::read_to_string(src_root().join(relative))
        .expect("read source")
        .replace("\r\n", "\n")
}

/// Text from the `fn name` line to the closing `}` at the same indentation.
fn body_of(text: &str, name: &str) -> String {
    let needle = format!("fn {name}(");
    let start = text
        .lines()
        .position(|line| line.contains(&needle) || line.contains(&format!("fn {name}<")))
        .unwrap_or_else(|| panic!("fn {name} not found"));
    let first = text.lines().nth(start).expect("fn line");
    let indent = &first[..first.len() - first.trim_start().len()];
    let closing = format!("{indent}}}");
    let mut out = String::new();
    for line in text.lines().skip(start) {
        out.push_str(line);
        out.push('\n');
        if line == closing {
            break;
        }
    }
    out
}

/// Names of functions whose signature takes `ReadActor` by value (an extractor).
fn read_actor_handlers(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let mut found = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        let trimmed = trimmed.strip_prefix("pub(crate) ").unwrap_or(trimmed);
        let trimmed = trimmed.strip_prefix("pub(super) ").unwrap_or(trimmed);
        let trimmed = trimmed.strip_prefix("pub ").unwrap_or(trimmed);
        let trimmed = trimmed.strip_prefix("async ").unwrap_or(trimmed);
        let Some(rest) = trimmed.strip_prefix("fn ") else {
            continue;
        };
        let end = rest
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        let mut signature = String::new();
        for line in lines.iter().skip(index).take(16) {
            signature.push_str(line);
            signature.push('\n');
            if line.trim_end().ends_with('{') || line.trim_end().ends_with(';') {
                break;
            }
        }
        if signature.contains(": ReadActor") || signature.contains("Result<ReadActor") {
            found.push(rest[..end].to_owned());
        }
    }
    found
}

#[test]
fn bearer_capable_handlers_are_exactly_the_reviewed_fastapi_set() {
    let root = src_root();
    let mut files = Vec::new();
    sources(&root, &mut files);
    let mut actual = BTreeSet::new();
    for file in files {
        let relative = file
            .strip_prefix(&root)
            .expect("source under src")
            .to_string_lossy()
            .replace('\\', "/");
        let text = std::fs::read_to_string(&file)
            .expect("read source")
            .replace("\r\n", "\n");
        for name in read_actor_handlers(&text) {
            actual.insert(format!("{relative}:{name}"));
        }
    }
    let mut reviewed: BTreeSet<String> = MACHINE_ALLOWED
        .iter()
        .chain(PREEXISTING_SERVICE_CAPABLE)
        .map(|e| (*e).to_owned())
        .collect();
    reviewed.extend(
        SERVICE_DENIED_BY_PERMISSION
            .iter()
            .map(|(file, name, ..)| format!("{file}:{name}")),
    );
    reviewed.extend(
        HUMAN_GUARDED
            .iter()
            .map(|(file, name, _)| format!("{file}:{name}")),
    );
    let unreviewed: Vec<_> = actual.difference(&reviewed).collect();
    let stale: Vec<_> = reviewed.difference(&actual).collect();
    assert!(
        unreviewed.is_empty() && stale.is_empty(),
        "ReadActor handlers changed.\nunreviewed (grant machine principals access; check the \
         FastAPI route first): {unreviewed:?}\nstale: {stale:?}"
    );
}

#[test]
fn python_human_only_routes_refuse_a_bearer_after_the_scope_check() {
    for (file, name, token) in HUMAN_GUARDED {
        let body = body_of(&read(file), name);
        assert!(
            body.contains(token),
            "{file}:{name} must refuse machine principals (token `{token}` missing)"
        );
    }
}

#[test]
fn model_vault_scenes_and_tilesets_share_one_human_guard() {
    // The guard answers 403 only after `read_as` authorized the scope, like `_scope` does.
    for (file, guard) in [
        ("three_d.rs", "model_vault_human(&auth)?"),
        ("tilesets.rs", "tileset_human(&auth)?"),
    ] {
        let text = read(file);
        for (guarded_file, name, _) in HUMAN_GUARDED.iter().filter(|(f, _, _)| *f == file) {
            let body = body_of(&text, name);
            let scope = body.find("read_as(").expect("scope opened");
            let human = body.find(guard).expect("human guard");
            assert!(
                scope < human,
                "{guarded_file}:{name} checks the actor before the scope"
            );
        }
    }
}

#[test]
fn cloud_webp_routes_hide_behind_the_flag_then_refuse_machine_principals() {
    // SPEC 103: Cloud routes are hidden while the flag is off and refuse machine principals,
    // before any scope or bucket read. PNG tiles stay machine-allowed (MACHINE_ALLOWED).
    let text = read("raster_policy.rs");
    for (name, flag, human) in [
        (
            "raster_tilejson",
            "!state.config.cloud_uploads_candidate",
            "!auth.is_human()",
        ),
        (
            "raster_tile",
            "webp && !state.config.cloud_uploads_candidate",
            "webp && !auth.is_human()",
        ),
    ] {
        let body = body_of(&text, name);
        let at = |token: &str| {
            body.find(token)
                .unwrap_or_else(|| panic!("{name} lacks {token}"))
        };
        assert!(
            at(flag) < at(human) && at(human) < at("read_as("),
            "{name}: flag, then actor, then scope"
        );
    }
}

#[test]
fn field_package_creation_requires_a_human_operator() {
    let body = body_of(&read("field_offline.rs"), "create_package");
    assert!(body.contains("!auth.is_human()"));
}

#[test]
fn service_permissions_ignore_membership_roles_and_honor_the_ceiling() {
    let text = read("../../../crates/ovg-storage/src/tenancy.rs");
    let body = body_of(&text, "service_permissions");
    assert!(!body.contains("organization_role_permissions"));
    assert!(body.contains("permission_ceiling"));
    assert!(body.contains("retain("));
}

#[test]
fn staged_projects_are_invisible_to_machine_principals() {
    let text = read("../../../crates/ovg-storage/src/tenancy.rs");
    for name in ["list_projects", "project"] {
        let body = body_of(&text, name);
        assert!(
            body.contains("service && project.status == \"staged\""),
            "{name} must hide staged projects from a service principal"
        );
    }
}

#[test]
fn organization_administration_stays_human_only() {
    // Python: require_human_permission / authenticate_human_request; resource roles never hold
    // organization.* permissions, so machine access would be a Rust-only expansion.
    let tenancy = read("tenancy.rs");
    for name in [
        "update_membership",
        "transfer_ownership",
        "create_resource_grant",
        "revoke_resource_grant",
        "create_service_principal",
        "issue_service_credential",
        "create_invitation",
        "list_audit_events",
    ] {
        let body = body_of(&tenancy, name);
        assert!(body.contains("HumanSession"), "{name} must stay human-only");
        assert!(
            !body.contains("ReadActor"),
            "{name} must not accept a bearer"
        );
    }
}

#[test]
fn organization_level_routes_authenticate_a_bearer_but_it_never_holds_the_permission() {
    for (file, name, check_file, check_fn, permission) in SERVICE_DENIED_BY_PERMISSION {
        let handler = body_of(&read(file), name);
        assert!(
            handler.contains("open_as(") || handler.contains("begin_as("),
            "{file}:{name} must authenticate the credential (401) before the permission (403)"
        );
        let check = body_of(&read(check_file), check_fn);
        assert!(
            check.contains(".require(") && check.contains(permission),
            "{check_file}:{check_fn} must require {permission}"
        );
    }
    // The permission engine for a machine principal is resource-role only.
    let storage = read("../../../crates/ovg-storage/src/tenancy.rs");
    let roles = body_of(&storage, "resource_role_permissions");
    assert!(
        !roles.contains("ORGANIZATION_"),
        "a resource role must never carry an organization.* permission"
    );
}

#[test]
fn ogc_only_credentials_are_accepted_by_the_ogc_entry_alone() {
    // SPEC 090: an OGC-only token (empty ceiling) reads published layers through the OGC
    // endpoints; every other bearer route authenticates with `authenticate_service`, which
    // refuses it, so it never reaches an unpublished layer through the REST API.
    let root = src_root();
    let mut files = Vec::new();
    sources(&root, &mut files);
    let callers: Vec<String> = files
        .iter()
        .filter(|file| {
            std::fs::read_to_string(file)
                .expect("read source")
                .contains("authenticate_ogc_service")
        })
        .map(|file| {
            file.strip_prefix(&root)
                .expect("source under src")
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    assert_eq!(callers, ["ogc/mod.rs"]);
}
