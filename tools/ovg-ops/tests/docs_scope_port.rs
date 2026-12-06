//! Port of tools/tests/test_docs.py and tools/tests/test_scope.py against the
//! `ovg-ops check-docs` / `check-scope` binary. UNVERIFIED: written without being run.
//!
//! The Python tests called `find_scope_violations(root)` and counted the returned list;
//! the binary prints one `SCOPE VIOLATION: ...` line per violation, so the same counts are
//! taken from stdout.

mod support;

use std::path::Path;
use support::{ops, out, root, scratch, write};

fn scope(dir: &Path) -> Vec<String> {
    let result = ops(&["check-scope", "--root", dir.to_str().unwrap()]);
    let stdout = out(&result);
    let violations: Vec<String> = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("SCOPE VIOLATION: "))
        .map(str::to_owned)
        .collect();
    if violations.is_empty() {
        assert_eq!(result.status.code(), Some(0), "{stdout}");
        assert_eq!(
            stdout,
            "Accepted runtime scope and MapEngine boundary: OK\n"
        );
    } else {
        assert_eq!(result.status.code(), Some(1), "{stdout}");
    }
    violations
}

#[test]
fn required_documentation_navigation_is_complete() {
    let result = ops(&["check-docs", "--root", root().to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(0), "{}", out(&result));
    assert_eq!(out(&result), "Documentation navigation: OK\n");
}

#[test]
fn scope_checker_accepts_product_neutral_runtime() {
    let dir = scratch("scope-neutral");
    write(
        &dir.join("apps/api/neutral.py"),
        "class Organization: pass\n",
    );
    assert!(scope(&dir).is_empty());
}

#[test]
fn scope_checker_rejects_gis_or_vertical_runtime_markers() {
    let dir = scratch("scope-markers");
    write(
        &dir.join("apps/frontend/src/bad.ts"),
        "import \"maplibre-gl\"; // house-number\n",
    );
    let violations = scope(&dir);
    assert_eq!(violations.len(), 2, "{violations:?}");
    assert!(violations
        .iter()
        .any(|v| v.contains("outside an accepted renderer owner")));
    assert!(violations
        .iter()
        .any(|v| v.contains("house-numbering vertical")));
}

#[test]
fn accepted_renderer_stays_inside_canonical_adapter() {
    let dir = scratch("scope-adapter");
    let src = dir.join("apps/frontend/src");
    write(
        &src.join("map-surface.ts"),
        "export { Map } from \"maplibre-gl\";\n",
    );
    write(
        &src.join("MapWorkspace.tsx"),
        "import { Map } from \"./map-surface\";\n",
    );
    assert!(scope(&dir).is_empty());
}

#[test]
fn business_map_ui_cannot_import_renderer_types_or_dynamic_api() {
    let dir = scratch("scope-business");
    let source = dir.join("apps/frontend/src/MapWorkspace.tsx");
    for content in [
        "import type { Map } from \"maplibre-gl\";",
        "const renderer = await import(\"maplibre-gl\");",
        "import \"maplibre-gl/dist/maplibre-gl.css\";",
    ] {
        write(&source, content);
        let violations = scope(&dir);
        assert_eq!(violations.len(), 1, "{content}: {violations:?}");
        assert!(violations[0].contains("outside an accepted renderer owner"));
    }
}

#[test]
fn studio_renderer_adapter_is_narrowly_scoped() {
    let dir = scratch("scope-studio");
    let src = dir.join("apps/frontend/src");
    write(
        &src.join("map-surface.ts"),
        "export { Map } from \"maplibre-gl\";",
    );
    write(
        &src.join("MapWorkspace.tsx"),
        "import { Map } from \"./map-surface\";",
    );
    assert!(scope(&dir).is_empty());

    write(
        &src.join("MapWorkspace.tsx"),
        "import { Map } from \"maplibre-gl\";",
    );
    assert_eq!(scope(&dir).len(), 1);
}

#[test]
fn three_d_adapter_does_not_grant_renderer_access_to_coordinator() {
    let dir = scratch("scope-3d");
    let src = dir.join("packages/spatial-workspace/src");
    write(
        &src.join("maplibre3d.ts"),
        "const engine = import(\"maplibre-gl\");",
    );
    assert!(scope(&dir).is_empty());

    write(
        &src.join("coordinator.ts"),
        "import type { Map } from \"maplibre-gl\";",
    );
    assert_eq!(scope(&dir).len(), 1);
}

#[test]
fn map_scale_selector_audit_data_does_not_grant_renderer_access() {
    let dir = scratch("scope-css-selectors");
    let audit = dir.join("packages/design-tokens/workbench-color-exceptions.json");
    write(
        &audit,
        r#"[{"selector": ".maplibregl-ctrl-scale"}, {"selector": ".qgis-map-region .maplibregl-ctrl-scale"}]"#,
    );
    assert!(scope(&dir).is_empty());

    write(
        &audit,
        r#"[{"selector": ".maplibregl-ctrl-scale"}, {"engine": "maplibre-gl"}]"#,
    );
    assert_eq!(scope(&dir).len(), 1);

    write(&audit, r#"[{"selector": ".maplibregl-ctrl-scale"}]"#);
    write(
        &dir.join("packages/spatial-workspace/src/space-pan.ts"),
        "import { Map } from \"maplibre-gl\";",
    );
    let violations = scope(&dir);
    assert_eq!(violations.len(), 1);
    assert!(violations[0].contains("outside an accepted renderer owner"));
}

#[test]
fn renderer_owner_still_rejects_vertical_dependencies() {
    let dir = scratch("scope-owner-vertical");
    write(
        &dir.join("apps/frontend/src/map-surface.ts"),
        "import \"maplibre-gl\"; import \"house-number\";",
    );
    let violations = scope(&dir);
    assert_eq!(violations.len(), 1, "{violations:?}");
    assert!(violations[0].contains("house-numbering vertical"));
}

#[test]
fn r031_adapter_allowlist_is_narrow() {
    let dir = scratch("scope-r031");
    let web = dir.join("apps/frontend");
    write(
        &web.join("package.json"),
        "{\"dependencies\":{\"terra-draw\":\"1.40.0\"}}",
    );
    write(
        &web.join("src/TerraDraftValidation.ts"),
        "import {ValidateNotSelfIntersecting} from \"terra-draw\";",
    );
    let workspace = web.join("src/SpatialWorkspace.tsx");
    write(
        &workspace,
        "const label = \"3D Tiles \u{b7} MapLibre (t\u{1b0}\u{1a1}ng th\u{ed}ch)\";",
    );
    let cesium = dir.join("packages/spatial-workspace/src/cesium3d.ts");
    write(
        &cesium,
        "import type {GeographicCamera,NamedModel,SelectableFootprintEngine} from \"./maplibre3d\";",
    );
    assert!(scope(&dir).is_empty());

    write(&workspace, "import {TerraDraw} from \"terra-draw\";");
    assert_eq!(scope(&dir).len(), 2);
    write(&workspace, "import \"maplibre-gl\";");
    write(&cesium, "import \"maplibre-gl\";");
    assert_eq!(scope(&dir).len(), 2);
    write(
        &web.join("src/TerraDraftValidation.ts"),
        "import \"house-number\";",
    );
    assert_eq!(scope(&dir).len(), 3);
}

#[test]
fn hybrid_retained_marker_allowlist_is_path_specific() {
    let dir = scratch("scope-hybrid");
    write(
        &dir.join("apps/api-rust/Cargo.toml"),
        "house-numbering = []",
    );
    let web = dir.join("apps/frontend/src");
    write(
        &web.join("AppMarket.tsx"),
        "const module = \"house_numbering\";",
    );
    write(
        &web.join("DsmPanes.tsx"),
        "const example = \"/geoserver/wfs\";",
    );
    write(
        &web.join("LiveApp.tsx"),
        "import { Map } from \"maplibre-gl\";",
    );
    assert!(scope(&dir).is_empty());

    write(
        &web.join("Unexpected.tsx"),
        "const module = \"house_numbering\"; const server = \"geoserver\"; import \"maplibre-gl\";",
    );
    assert_eq!(scope(&dir).len(), 3);
}
