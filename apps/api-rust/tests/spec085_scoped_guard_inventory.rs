//! UNVERIFIED (not compiled or run in the authoring pass).
//!
//! FastAPI `project_access_guard` denies a scoped (GIS ACL) human account on every project
//! operation outside `SAFE_GET`/`SAFE_POST`/`SAFE_DELETE`. The Axum port enforces that per
//! handler, so a handler that opens its project scope with a scoped-permissive profile
//! (`Guard::ReadScopedAllowed`, `Guard::ScopedAllowed`, `ProjectReadPolicy::LayerAcl`) widens
//! access. This test pins the reviewed set; adding a handler here requires an explicit review
//! against the FastAPI allow-list (apps/api/.../gis_access_guard.py) or a SPEC 085 §05A/§07
//! qualified scoped profile, then an update of `REVIEWED`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// `file:handler` pairs reviewed as scoped-permissive.
const REVIEWED: &[&str] = &[
    // SAFE_GET /layers, /layers/{id}, features, feature, /map
    "catalog.rs:page_features",
    "catalog.rs:get_feature",
    "catalog.rs:list_layers",
    "catalog.rs:get_layer",
    "catalog.rs:get_map",
    // SAFE_GET /layers/{id}/viewport, /display-extent (Rust-only MVT tile shares the layer ACL)
    "map_render.rs:project_read",
    // Rust-only project locator over the layer ACL (SPEC 070 navigation)
    "navigation/project_locator.rs:search",
    // SAFE_GET /extensions/activations
    "extensions/activations.rs:list_activations",
    // SAFE_GET /integration-hub/catalog and /adapters/{key}
    "connectors/http.rs:catalog_data",
    // SAFE_GET adapter export, SAFE_POST sync-preview / sync-push
    "connectors/transfer.rs:export_integration_layer",
    "connectors/transfer.rs:preview_integration_layer_sync",
    "connectors/transfer.rs:push_integration_layer_sync",
    // SAFE_POST /sources/{id}/changesets, /editing/snap; Rust-only data branches (SPEC 085 §06B)
    "editing.rs:commit_changeset",
    "editing.rs:branch_write_scope",
    "editing.rs:compute_snap",
    // Rust-only SPEC 085 capability negotiation: static limits, no tenant data
    "editing.rs:editing_capabilities",
    // SAFE_GET /access/mine, /access/export/{id}, /access/reviews; SAFE_POST /access/reviews/{id}
    "gis_access.rs:mine",
    "gis_access.rs:export_layer",
    "gis_access.rs:list_reviews",
    "gis_access.rs:decide_review",
    // Mobile receipts and commits run under the mobile scoped profile
    "identity/mobile.rs:mobile_commit",
    "identity/mobile.rs:mobile_receipt",
    "identity/mobile.rs:mobile_signed_receipt",
    // SAFE_GET/POST/DELETE /integration-hub/managed/*
    "managed_sync.rs:read_scope",
    "managed_sync.rs:write_scope",
    "managed_sync.rs:events",
    "managed_sync.rs:still_valid",
    // SAFE_POST /layers/{id}/geometry-preview and /pro/geometry; SAFE_GET /pro/tiles
    "professional.rs:geometry_preview",
    "professional.rs:tile",
];

const PERMISSIVE: &[&str] = &[
    "Guard::ReadScopedAllowed",
    "Guard::ScopedAllowed",
    "ProjectReadPolicy::LayerAcl",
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

/// Name of a `fn` declaration on this line, if any.
fn declared_function(line: &str) -> Option<&str> {
    let mut rest = line.trim_start();
    if let Some(after) = rest.strip_prefix("pub") {
        rest = match after.strip_prefix('(') {
            Some(scoped) => scoped.split_once(')')?.1,
            None => after,
        }
        .trim_start();
    }
    let rest = rest.strip_prefix("async ").unwrap_or(rest);
    let rest = rest.strip_prefix("fn ")?;
    let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
    Some(&rest[..end])
}

#[test]
fn scoped_permissive_handlers_match_the_reviewed_fastapi_allow_list() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&root, &mut files);
    let mut actual = BTreeSet::new();
    for file in files {
        let text = std::fs::read_to_string(&file).expect("read source");
        let relative = file
            .strip_prefix(&root)
            .expect("source under src")
            .to_string_lossy()
            .replace('\\', "/");
        let mut current = "";
        for line in text.lines() {
            if let Some(name) = declared_function(line) {
                current = name;
            }
            let code = line.split("//").next().unwrap_or("");
            if PERMISSIVE.iter().any(|token| code.contains(token)) {
                actual.insert(format!("{relative}:{current}"));
            }
        }
    }
    let reviewed: BTreeSet<String> = REVIEWED.iter().map(|entry| (*entry).to_owned()).collect();
    let unreviewed: Vec<_> = actual.difference(&reviewed).collect();
    let stale: Vec<_> = reviewed.difference(&actual).collect();
    assert!(
        unreviewed.is_empty() && stale.is_empty(),
        "scoped-permissive handlers changed.\nunreviewed (widen access, review against \
         gis_access_guard.py SAFE_* first): {unreviewed:?}\nstale (no longer permissive; \
         remove from REVIEWED): {stale:?}"
    );
}

#[test]
fn declared_function_reads_plain_and_visibility_qualified_declarations() {
    assert_eq!(declared_function("async fn list(a: u8) {"), Some("list"));
    assert_eq!(
        declared_function("    pub(crate) async fn tile<'a>("),
        Some("tile")
    );
    assert_eq!(
        declared_function("pub fn router() -> Router {"),
        Some("router")
    );
    assert_eq!(declared_function("let fn_value = 1;"), None);
}
