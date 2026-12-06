//! Repository gates: documentation navigation, runtime scope and architecture boundaries.
//! UNVERIFIED until built.

use crate::args;
use crate::fsutil::{decode_ignore, rel_posix, repo_root, suffix, walk_files};
use regex::Regex;
use std::fs;
use std::path::{Path, PathBuf};

fn root_from(argv: &[String]) -> Result<PathBuf, String> {
    let parsed = args::parse(argv, &["root"], &[])?;
    repo_root(parsed.opt("root"))
}

fn report(label: &str, issues: &[String], ok_line: &str) -> i32 {
    if issues.is_empty() {
        println!("{ok_line}");
        0
    } else {
        for issue in issues {
            println!("{label}: {issue}");
        }
        1
    }
}

// ---------------------------------------------------------------- check_docs

const REQUIRED_PATHS: [&str; 5] = [
    ".specify/memory/constitution.md",
    "docs/adr/README.md",
    "docs/architecture.md",
    "specs/084-product-architecture/spec.md",
    "specs/085-native-identity-kanidm/spec.md",
];
const README_REFERENCES: [&str; 5] = [
    ".specify/memory/constitution.md",
    "docs/adr/README.md",
    "docs/architecture.md",
    "specs/084-product-architecture/",
    "specs/085-native-identity-kanidm/",
];

pub fn documentation_issues(root: &Path) -> Vec<String> {
    let mut issues: Vec<String> = REQUIRED_PATHS
        .iter()
        .filter(|relative| !root.join(relative).exists())
        .map(|relative| format!("Missing required documentation: {relative}"))
        .collect();
    let readme = root.join("README.md");
    if !readme.exists() {
        issues.push("Missing README.md".to_owned());
        return issues;
    }
    let content = match fs::read(&readme) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(error) => {
            issues.push(format!("Unreadable README.md: {error}"));
            return issues;
        }
    };
    for reference in README_REFERENCES {
        if !content.contains(reference) {
            issues.push(format!("README.md does not reference {reference}"));
        }
    }
    issues
}

pub fn check_docs(argv: &[String]) -> i32 {
    match root_from(argv) {
        Ok(root) => report(
            "DOCUMENTATION ISSUE",
            &documentation_issues(&root),
            "Documentation navigation: OK",
        ),
        Err(error) => {
            eprintln!("error: {error}");
            2
        }
    }
}

// --------------------------------------------------------------- check_scope

const SCOPE_SKIP_DIRS: [&str; 7] = [
    "node_modules",
    ".venv",
    "dist",
    "build",
    "coverage",
    "__pycache__",
    "generated",
];
const SCOPE_EXTENSIONS: [&str; 7] = [".py", ".ts", ".tsx", ".js", ".jsx", ".json", ".toml"];
const FORBIDDEN_MARKERS: [(&str, &str); 10] = [
    ("maplibre", "map rendering engine"),
    ("terra-draw", "GIS editing engine"),
    ("terradraw", "GIS editing engine"),
    ("geoserver", "OGC server"),
    ("martin", "tile server"),
    ("house-number", "house-numbering vertical"),
    ("house_number", "house-numbering vertical"),
    ("binh-hung", "legacy vertical"),
    ("customrolebuilder", "custom-role builder"),
    ("publicsharelink", "public/anonymous sharing"),
];
const RENDERER_OWNERS: [&str; 13] = [
    "apps/frontend/src/desktop/FrameProbePanel.tsx",
    "apps/frontend/src/desktop/LocalWorkbench.tsx",
    "apps/frontend/src/desktop/ManagedCandidateWorkbench.tsx",
    "apps/frontend/src/desktop/UnifiedWorkbench.tsx",
    "apps/frontend/src/desktop/mapLayout.ts",
    "apps/frontend/src/desktop/nativeVectorMap.ts",
    "apps/frontend/src/map-surface.ts",
    "apps/frontend/src/LiveApp.tsx",
    "apps/frontend/src/SurveyTerrain.tsx",
    "packages/spatial-workspace/src/maplibre3d.ts",
    "packages/spatial-workspace/src/renderer3d.ts",
    "packages/spatial-workspace/tests/browser/3d.ts",
    "packages/spatial-workspace/tests/browser/worker.ts",
];
const RENDERER_MANIFESTS: [&str; 4] = [
    "apps/frontend/package.json",
    "apps/frontend/vite.config.ts",
    "apps/frontend/tsconfig.json",
    "packages/spatial-workspace/package.json",
];
const RENDERER_MENTIONS: [&str; 11] = [
    "apps/frontend/src/compat/ProtectedPages.tsx",
    "apps/frontend/src/desktop/DesktopCesiumPanel.tsx",
    "apps/frontend/src/desktop/LocalTilesPanel.tsx",
    "apps/frontend/src/desktop/NativeMapPreview.tsx",
    "apps/frontend/src/desktop/OfflineScenePanel.tsx",
    "apps/frontend/src/desktop/PhotoTerrainPanel.tsx",
    "apps/frontend/src/desktop/copcScene.ts",
    "apps/frontend/src/desktop/localTiles.ts",
    "apps/frontend/src/desktop/renderNativeMapPreview.ts",
    "apps/frontend/src/navigation/navigation.ts",
    "packages/spatial-workspace/src/cesium3d.ts",
];
const EDITING_ENGINE_OWNERS: [&str; 2] = [
    "apps/frontend/package.json",
    "apps/frontend/src/TerraDraftValidation.ts",
];

/// Hybrid Spec 064 retained owners; path-specific so a marker elsewhere is still rejected.
fn retained_marker_owners(marker: &str) -> &'static [&'static str] {
    match marker {
        "geoserver" => &["apps/frontend/src/DsmPanes.tsx"],
        "house-number" => &["apps/api-rust/Cargo.toml"],
        "house_number" => &[
            "apps/frontend/src/AppMarket.tsx",
            "apps/api-rust/src/house_numbering/file_codec/fixtures/geojson-expected.json",
            "apps/api-rust/src/house_numbering/file_codec/fixtures/geojson-request.json",
        ],
        _ => &[],
    }
}

/// Exact allowed non-renderer references (UI labels and type-only contracts), lowercase.
fn renderer_non_api_references(relative: &str) -> &'static [&'static str] {
    match relative {
        "apps/frontend/src/SpatialWorkspace.tsx" => &[
            "\"3d tiles · maplibre (tương thích)\"",
            "\"địa hình thực tế trên bản đồ gis (maplibre)\"",
            "import type {geographiccamera} from \"@openvietgis/spatial-workspace/maplibre3d\";",
        ],
        "apps/frontend/src/TerrainEngineering.tsx" => &["import type {map as mlmap} from \"maplibre-gl\";"],
        "apps/frontend/src/LiveApp.tsx" => &["\"cập nhật nguồn maplibre\""],
        "packages/design-tokens/workbench-color-exceptions.json" => &[
            "\"selector\": \".maplibregl-ctrl-scale\"",
            "\"selector\": \".qgis-map-region .maplibregl-ctrl-scale\"",
        ],
        "packages/spatial-workspace/src/cesium3d.ts" => &[
            "import type {geographiccamera,namedmodel,selectablefootprintengine} from \"./maplibre3d\";",
            "import type {geographiccamera,namedmodel,selectablefootprintengine,sharedvector} from \"./maplibre3d\";",
            "import type {geographiccamera,namedmodel,selectablefootprintengine,sharedvector,cloudpoint} from \"./maplibre3d\";",
        ],
        _ => &[],
    }
}

pub fn scope_violations(root: &Path) -> Vec<String> {
    let renderer_import =
        Regex::new(r#"(?:from\s*|import\s*(?:\(\s*)?)["']maplibre-gl(?:/[^"']*)?["']"#)
            .expect("static regex");
    let mut violations = Vec::new();
    for runtime in ["apps", "packages"] {
        let base = root.join(runtime);
        if !base.exists() {
            continue;
        }
        for path in walk_files(&base, &SCOPE_SKIP_DIRS) {
            if !SCOPE_EXTENSIONS.contains(&suffix(&path).to_lowercase().as_str()) {
                continue;
            }
            let relative = rel_posix(root, &path);
            let bytes = match fs::read(&path) {
                Ok(bytes) => bytes,
                Err(error) => {
                    violations.push(format!("{relative} cannot be read: {error}"));
                    continue;
                }
            };
            let mut content = decode_ignore(&bytes).to_lowercase();
            for reference in renderer_non_api_references(&relative) {
                content = content.replace(reference, "");
            }
            for (marker, label) in FORBIDDEN_MARKERS {
                if retained_marker_owners(marker).contains(&relative.as_str()) {
                    continue;
                }
                if (marker == "terra-draw" || marker == "terradraw")
                    && EDITING_ENGINE_OWNERS.contains(&relative.as_str())
                {
                    continue;
                }
                if marker == "maplibre" {
                    if RENDERER_OWNERS.contains(&relative.as_str())
                        || RENDERER_MANIFESTS.contains(&relative.as_str())
                    {
                        continue;
                    }
                    if renderer_import.is_match(&content) {
                        violations.push(format!(
                            "{relative} imports renderer APIs outside an accepted renderer owner"
                        ));
                        continue;
                    }
                    if RENDERER_MENTIONS.contains(&relative.as_str()) {
                        continue;
                    }
                }
                if content.contains(marker) {
                    violations.push(format!(
                        "{relative} contains out-of-scope {label} marker '{marker}'"
                    ));
                }
            }
        }
    }
    violations
}

pub fn check_scope(argv: &[String]) -> i32 {
    match root_from(argv) {
        Ok(root) => report(
            "SCOPE VIOLATION",
            &scope_violations(&root),
            "Accepted runtime scope and MapEngine boundary: OK",
        ),
        Err(error) => {
            eprintln!("error: {error}");
            2
        }
    }
}

// ------------------------------------------------------- check_architecture

const ARCH_SKIP_DIRS: [&str; 7] = [
    "node_modules",
    ".venv",
    "venv",
    "dist",
    "build",
    "coverage",
    "__pycache__",
];
const ARCH_EXTENSIONS: [&str; 5] = [".ts", ".tsx", ".js", ".jsx", ".json"];
const MODULE_GATEWAYS: [&str; 2] = [
    "apps/frontend/src/official-module-registry.ts",
    "apps/frontend/src/compat/official-module-manifests.ts",
];

struct ArchRegexes {
    js_module: Regex,
    module_package: Regex,
    module_glob: Regex,
    js_import: Regex,
}

impl ArchRegexes {
    fn new() -> ArchRegexes {
        ArchRegexes {
            js_module: Regex::new(
                r#"(?m)\b(?:from\s+|import\s*(?:\(\s*)?)["'][^"']*modules/[^"']*["']"#,
            )
            .expect("static regex"),
            module_package: Regex::new(r#"["']@openvietgis/module-[^"']+["']"#)
                .expect("static regex"),
            module_glob: Regex::new(
                r#"import\.meta\.glob(?:\s*<[^>]+>)?\s*\(\s*["'][^"']*modules/[^"']*["']"#,
            )
            .expect("static regex"),
            js_import: Regex::new(
                r#"(?:\bfrom\s*|\bimport\s*(?:\(\s*)?|\brequire\s*\(\s*)["']([^"']+)["']"#,
            )
            .expect("static regex"),
        }
    }

    fn references_vertical_module_code(&self, content: &str) -> bool {
        self.js_module.is_match(content)
            || self.module_package.is_match(content)
            || self.module_glob.is_match(content)
    }
}

fn runtime_source(relative: &str) -> bool {
    let parts: Vec<&str> = relative.split('/').collect();
    parts.contains(&"src")
        && !parts.contains(&"tests")
        && !parts.iter().any(|part| {
            [".test.ts", ".test.tsx", ".spec.ts", ".spec.tsx"]
                .iter()
                .any(|s| part.ends_with(s))
        })
}

/// Lexical `parent/imported` resolution relative to the checkout root; `None`
/// when the import escapes the root.
fn resolve_relative_import(relative: &str, imported: &str) -> Option<String> {
    let mut parts: Vec<&str> = relative.split('/').collect();
    parts.pop();
    for segment in imported.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    Some(parts.join("/"))
}

fn frontend_boundary_violations(
    regexes: &ArchRegexes,
    relative: &str,
    extension: &str,
    content: &str,
) -> Vec<String> {
    if !runtime_source(relative) || ![".ts", ".tsx", ".js", ".jsx"].contains(&extension) {
        return Vec::new();
    }
    let mut errors = Vec::new();
    for capture in regexes.js_import.captures_iter(content) {
        let imported = &capture[1];
        let target = if imported.starts_with('.') {
            resolve_relative_import(relative, imported).unwrap_or_default()
        } else if imported.starts_with("@openvietgis/frontend") {
            "apps/frontend/".to_owned()
        } else if imported.starts_with("@openvietgis/web") {
            "apps/web/".to_owned()
        } else {
            String::new()
        };
        if relative.starts_with("packages/") && target.starts_with("apps/") {
            errors.push(format!("{relative} imports app internals: {imported}"));
        }
        if relative.starts_with("apps/web/src/") && target.starts_with("apps/frontend/") {
            errors.push(format!(
                "{relative} imports canonical app internals: {imported}"
            ));
        }
        if relative.starts_with("apps/frontend/src/") && target.starts_with("apps/web/") {
            errors.push(format!(
                "{relative} imports retired frontend source: {imported}"
            ));
        }
    }
    errors
}

pub fn architecture_violations(root: &Path) -> Vec<String> {
    let regexes = ArchRegexes::new();
    let mut violations = Vec::new();
    for core in ["apps", "packages"] {
        let base = root.join(core);
        if !base.exists() {
            continue;
        }
        for path in walk_files(&base, &ARCH_SKIP_DIRS) {
            let extension = suffix(&path);
            if !ARCH_EXTENSIONS.contains(&extension.as_str()) {
                continue;
            }
            let relative = rel_posix(root, &path);
            let bytes = match fs::read(&path) {
                Ok(bytes) => bytes,
                Err(error) => {
                    violations.push(format!("{relative} cannot be read: {error}"));
                    continue;
                }
            };
            let content = decode_ignore(&bytes);
            violations.extend(frontend_boundary_violations(
                &regexes, &relative, &extension, &content,
            ));
            if !MODULE_GATEWAYS.contains(&relative.as_str())
                && regexes.references_vertical_module_code(&content)
            {
                violations.push(format!("{relative} references vertical module code"));
            }
        }
    }
    violations
}

pub fn check_architecture(argv: &[String]) -> i32 {
    match root_from(argv) {
        Ok(root) => report(
            "ARCHITECTURE VIOLATION",
            &architecture_violations(&root),
            "Architecture boundaries: OK",
        ),
        Err(error) => {
            eprintln!("error: {error}");
            2
        }
    }
}

const CORE_CRATES: [&str; 6] = [
    "ovg-core",
    "ovg-storage",
    "ovg-spatial",
    "ovg-sync",
    "ovg-processing",
    "ovg-module-sdk",
];

fn core_isolation_violations(metadata: &serde_json::Value) -> Result<Vec<String>, &'static str> {
    use serde_json::Value;

    let packages = metadata["packages"]
        .as_array()
        .ok_or("Cargo metadata is missing its packages array")?;
    let mut violations = Vec::new();
    for package in packages {
        let package_name = package["name"]
            .as_str()
            .ok_or("Cargo metadata package is missing its name")?;
        if !CORE_CRATES.contains(&package_name) {
            continue;
        }
        let dependencies = package["dependencies"]
            .as_array()
            .ok_or("Core crate metadata is missing its dependencies array")?;
        for dependency in dependencies {
            let name = dependency["name"]
                .as_str()
                .ok_or("Cargo metadata dependency is missing its name")?;
            if name.starts_with("ovg-module-") && name != "ovg-module-sdk" {
                violations.push(format!("{package_name} depends on vertical module {name}"));
            }
            let path = match dependency.get("path") {
                None | Some(Value::Null) => continue,
                Some(path) => path
                    .as_str()
                    .ok_or("Cargo metadata dependency path must be a string")?,
            };
            if path.replace('\\', "/").contains("/modules/") {
                violations.push(format!(
                    "{package_name} depends on path inside modules/: {path}"
                ));
            }
        }
    }
    Ok(violations)
}

pub fn check_core_isolation(argv: &[String]) -> i32 {
    let root = match root_from(argv) {
        Ok(root) => root,
        Err(error) => {
            eprintln!("error: {error}");
            return 2;
        }
    };
    let result = (|| -> Result<Vec<String>, String> {
        let output = std::process::Command::new("cargo")
            .args(["metadata", "--format-version", "1", "--no-deps", "--locked"])
            .current_dir(root)
            .stderr(std::process::Stdio::inherit())
            .output()
            .map_err(|error| format!("cannot run Cargo metadata: {error}"))?;
        if !output.status.success() {
            return Err(format!("Cargo metadata failed: {}", output.status));
        }
        let metadata = serde_json::from_slice(&output.stdout)
            .map_err(|error| format!("invalid Cargo metadata: {error}"))?;
        core_isolation_violations(&metadata).map_err(str::to_owned)
    })();
    match result {
        Ok(violations) if violations.is_empty() => {
            println!("Architecture isolation check passed: core crates have zero dependencies on modules/.");
            0
        }
        Ok(violations) => {
            eprintln!("ARCHITECTURE ISOLATION VIOLATIONS:");
            for violation in violations {
                eprintln!("  - {violation}");
            }
            1
        }
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_isolation_allows_sdk_and_noncore_vertical_dependencies() {
        let metadata = serde_json::json!({"packages": [
            {"name": "ovg-core", "dependencies": [
                {"name": "ovg-module-sdk", "path": "/work/crates/ovg-module-sdk"},
                {"name": "regex", "path": null}
            ]},
            {"name": "openvietgis-api-rust", "dependencies": [
                {"name": "ovg-module-house-numbering", "path": "/work/modules/house_numbering/rust"}
            ]}
        ]});
        assert!(core_isolation_violations(&metadata).unwrap().is_empty());
    }

    #[test]
    fn core_isolation_rejects_vertical_dependencies_by_name_or_platform_path() {
        let metadata = serde_json::json!({"packages": [
            {"name": "ovg-storage", "dependencies": [
                {"name": "ovg-module-house-numbering", "path": "/work/modules/house_numbering/rust"},
                {"name": "renamed-tool", "path": r"C:\work\modules\tool"},
                {"name": "ovg-module-audit", "path": null}
            ]}
        ]});
        assert_eq!(
            core_isolation_violations(&metadata).unwrap(),
            [
                "ovg-storage depends on vertical module ovg-module-house-numbering",
                "ovg-storage depends on path inside modules/: /work/modules/house_numbering/rust",
                r"ovg-storage depends on path inside modules/: C:\work\modules\tool",
                "ovg-storage depends on vertical module ovg-module-audit",
            ]
        );
        assert!(core_isolation_violations(&serde_json::json!({})).is_err());
    }

    #[test]
    fn relative_import_resolution_is_lexical_and_root_bound() {
        assert_eq!(
            resolve_relative_import("packages/x/src/a.ts", "../../../apps/frontend/src/b"),
            Some("apps/frontend/src/b".to_owned())
        );
        assert_eq!(resolve_relative_import("a.ts", "../../x"), None);
    }

    #[test]
    fn runtime_source_excludes_tests() {
        assert!(runtime_source("apps/frontend/src/a.ts"));
        assert!(!runtime_source("apps/frontend/src/a.test.ts"));
        assert!(!runtime_source("packages/x/tests/src/a.ts"));
        assert!(!runtime_source("packages/x/a.ts"));
    }

    #[test]
    fn module_reference_patterns() {
        let regexes = ArchRegexes::new();
        assert!(regexes.references_vertical_module_code("import x from '../../modules/y'"));
        assert!(!regexes.references_vertical_module_code("from other import x"));
    }
}
