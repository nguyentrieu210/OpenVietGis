//! Port of tests/architecture/test_architecture.py against `ovg-ops check-architecture`.
//! The invalid/valid fixture trees stay in tests/architecture/fixtures.
//! UNVERIFIED: written without being run.

mod support;

use std::path::Path;
use support::{ops, out, root, scratch, write};

fn violations(dir: &Path) -> Vec<String> {
    let result = ops(&["check-architecture", "--root", dir.to_str().unwrap()]);
    let stdout = out(&result);
    let found: Vec<String> = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("ARCHITECTURE VIOLATION: "))
        .map(str::to_owned)
        .collect();
    if found.is_empty() {
        assert_eq!(result.status.code(), Some(0), "{stdout}");
        assert_eq!(stdout, "Architecture boundaries: OK\n");
    } else {
        assert_eq!(result.status.code(), Some(1), "{stdout}");
    }
    found
}

fn fixture(name: &str) -> std::path::PathBuf {
    root().join("tests/architecture/fixtures").join(name)
}

#[test]
fn rejects_core_to_vertical_module_dependency() {
    let found = violations(&fixture("invalid_core_to_module"));
    assert!(found.iter().any(|v| v.contains("apps/core/bad.ts")), "{found:?}");
}

#[test]
fn accepts_module_to_public_contract_dependency() {
    assert!(violations(&fixture("valid_module_to_contract")).is_empty());
}

#[test]
fn core_validation_succeeds_when_modules_directory_is_absent() {
    let dir = scratch("arch-no-modules");
    write(&dir.join("apps/core/index.py"), "VALUE = 1\n");
    assert!(violations(&dir).is_empty());
}

#[test]
fn rejects_domain_to_adapter_dependency() {
    let found = violations(&fixture("invalid_domain_to_adapter"));
    assert!(
        found
            .iter()
            .any(|v| v.contains("imports infrastructure adapter code from a domain")),
        "{found:?}"
    );
}

#[test]
fn does_not_treat_module_api_urls_or_prose_as_code_dependency() {
    let dir = scratch("arch-prose");
    write(
        &dir.join("packages/client/url.ts"),
        "export const endpoint = \"/projects/p/modules/house-numbering\";\\n",
    );
    write(
        &dir.join("apps/api/note.py"),
        "\"\"\"Official modules. Stay generic.\"\"\"\\n",
    );
    assert!(violations(&dir).is_empty());
}

#[test]
fn rejects_package_to_app_import() {
    let dir = scratch("arch-pkg-app");
    write(
        &dir.join("packages/spatial-workspace/src/bad.ts"),
        "import {X} from \"../../../apps/web-next/src/X\";",
    );
    assert!(violations(&dir).iter().any(|v| v.contains("imports app internals")));
}

#[test]
fn canonical_frontend_rejects_all_legacy_imports() {
    let dir = scratch("arch-legacy");
    let source = "const X = import(\"../../web/src/features/X\");";
    write(&dir.join("apps/web-next/src/legacy-workbench-bridge.ts"), source);
    let retired = |dir: &Path| {
        violations(dir)
            .into_iter()
            .filter(|v| v.contains("imports retired frontend source"))
            .count()
    };
    assert_eq!(retired(&dir), 1);
    write(&dir.join("apps/web-next/src/bad.ts"), source);
    assert_eq!(retired(&dir), 2);
}

#[test]
fn reverse_frontend_dependency_rejected() {
    let dir = scratch("arch-reverse");
    write(
        &dir.join("apps/web/src/bad.ts"),
        "import \"@openvietgis/web-next/src/X\";",
    );
    assert!(violations(&dir).iter().any(|v| v.contains("canonical app internals")));
}

#[test]
fn domain_framework_rejected_but_adapter_allowed() {
    let dir = scratch("arch-domain");
    let source = "from fastapi import APIRouter\n";
    write(
        &dir.join("apps/api/openvietgis_api/adapters/http/valid.py"),
        source,
    );
    assert!(violations(&dir).is_empty());
    write(&dir.join("apps/api/openvietgis_api/domains/bad.py"), source);
    assert!(violations(&dir)
        .iter()
        .any(|v| v.contains("domain imports framework")));
}

#[test]
fn public_sdk_and_test_fixture_allowed() {
    let dir = scratch("arch-sdk");
    write(
        &dir.join("apps/web-next/src/valid.ts"),
        "import {ApiClient} from \"@openvietgis/client-sdk\";",
    );
    write(
        &dir.join("packages/spatial-workspace/tests/browser/valid.ts"),
        "import {X} from \"../../../../apps/web-next/src/X\";",
    );
    assert!(violations(&dir).is_empty());
}

#[test]
fn generic_module_glob_requires_discovery_gateway() {
    let dir = scratch("arch-glob");
    let source = "const x = import.meta.glob<Manifest>(\"../../../modules/*/manifest.json\");";
    write(&dir.join("apps/web-next/src/official-module-registry.ts"), source);
    assert!(violations(&dir).is_empty());
    write(&dir.join("apps/web-next/src/bad.ts"), source);
    assert!(violations(&dir)
        .iter()
        .any(|v| v.contains("references vertical module code")));
}
