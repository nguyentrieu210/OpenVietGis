//! UNVERIFIED (not compiled or run in the authoring pass).
//!
//! Route parity between `contracts/openapi/collaboration-scope-api.yaml` and the Axum
//! routers (regions in `gis_access.rs`, data branches and feature versions in `editing.rs`,
//! publish/clone/lineage in `tenancy/lifecycle.rs`; every file under `src/` is scanned, so a
//! router that moves is still found). Both sides are derived from the sources, nothing is
//! snapshotted: a (method, path) in the contract needs a `.route(...)` registration with that
//! method, and a registration under a collaboration prefix needs a contract entry. Path
//! parameter names are ignored (`{id}` equals `{region_id}`); `check-contracts` already
//! proves that every template variable is declared as a path parameter.
//!
//! A route another lane is adding while the contract is being updated can be listed in
//! `EXPECTED_NEW`: it may then be on one side only until both land, and passes either way. The list
//! is empty now (regions/mine, region history, editing/capabilities and the feature-set lease
//! batch routes `/collaboration/edit-locks/batch[/release]` exist on both sides); the mechanism stays.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

type Route = (String, String);

const METHODS: [&str; 5] = ["get", "post", "put", "patch", "delete"];

/// Code routes containing one of these are checked against the contract (reverse direction).
const SCOPE_PREFIXES: &[&str] = &[
    "/access/regions",
    "/editing/branches",
    "/project-publications",
    "/projects/{}/clone",
    "/projects/{}/lineage",
    "/feature-versions",
    "/editing/capabilities",
    "/edit-locks",
    "/changesets",
    "/collaboration/activities",
];

/// `(method or "*", needle in the normalised path, owner)`: routes that are being added by
/// another lane; they may exist in only one of code and contract until both land. Empty on
/// purpose: add an entry only while a lane's route and its contract entry are still in flight,
/// and delete it once both sides carry the route.
const EXPECTED_NEW: &[(&str, &str, &str)] = &[];

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn rust_files(directory: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(directory).expect("read src directory") {
        let path = entry.expect("directory entry").path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

/// `{name}` -> `{}`, trailing slash dropped.
fn normalise(path: &str) -> String {
    let mut out = String::new();
    let mut in_parameter = false;
    for c in path.chars() {
        match c {
            '{' => {
                out.push_str("{}");
                in_parameter = true;
            }
            '}' => in_parameter = false,
            _ if !in_parameter => out.push(c),
            _ => {}
        }
    }
    out.trim_end_matches('/').to_owned()
}

/// `(method, path)` of every operation under `paths:` (block-style YAML, as written there).
fn contract_routes(text: &str) -> BTreeSet<Route> {
    let mut found = BTreeSet::new();
    let mut in_paths = false;
    let mut path: Option<String> = None;
    for line in text.lines() {
        let line = line.trim_end();
        let body = line.trim_start();
        if body.is_empty() || body.starts_with('#') {
            continue;
        }
        let indent = line.len() - body.len();
        if indent == 0 {
            in_paths = line == "paths:";
            path = None;
        } else if !in_paths {
            continue;
        } else if indent == 2 {
            path = body
                .strip_suffix(':')
                .filter(|candidate| candidate.starts_with('/'))
                .map(str::to_owned);
        } else if indent == 4 {
            if let (Some(path), Some(method)) = (&path, body.strip_suffix(':')) {
                if METHODS.contains(&method) {
                    found.insert((method.to_uppercase(), normalise(path)));
                }
            }
        }
    }
    found
}

/// `NAME -> "value"` for every `const NAME: &str = "value";` in the file.
fn string_consts(text: &str) -> Vec<(String, String)> {
    let mut consts = Vec::new();
    for line in text.lines() {
        let code = line.split("//").next().unwrap_or("");
        let Some(after) = code.split_once("const ").map(|(_, after)| after) else {
            continue;
        };
        let Some((name, rest)) = after.split_once(':') else {
            continue;
        };
        if !rest.trim_start().starts_with("&str") {
            continue;
        }
        let Some((_, value)) = rest.split_once('=') else {
            continue;
        };
        let value = value.trim().trim_end_matches(';').trim();
        if let Some(literal) = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
            consts.push((name.trim().to_owned(), literal.to_owned()));
        }
    }
    consts
}

/// Index of the `)` matching the `(` at `open`, skipping string literals.
fn matching_paren(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let (mut depth, mut in_string, mut index) = (0usize, false, open);
    while index < bytes.len() {
        let byte = bytes[index];
        if in_string {
            if byte == b'\\' {
                index += 1;
            } else if byte == b'"' {
                in_string = false;
            }
        } else if byte == b'"' {
            in_string = true;
        } else if byte == b'(' {
            depth += 1;
        } else if byte == b')' {
            depth -= 1;
            if depth == 0 {
                return Some(index);
            }
        }
        index += 1;
    }
    None
}

/// First top-level argument and the remainder of a call body.
fn split_first_argument(body: &str) -> (&str, &str) {
    let (mut depth, mut in_string) = (0i32, false);
    let mut chars = body.char_indices();
    while let Some((index, c)) = chars.next() {
        if in_string {
            if c == '\\' {
                chars.next();
            } else if c == '"' {
                in_string = false;
            }
        } else {
            match c {
                '"' => in_string = true,
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                ',' if depth == 0 => return (&body[..index], &body[index + 1..]),
                _ => {}
            }
        }
    }
    (body, "")
}

/// Replaces `{CONST}` placeholders and un-escapes `{{`/`}}` of a `format!` template.
fn expand(template: &str, consts: &[(String, String)]) -> String {
    let mut text = template.replace("{{", "\u{1}").replace("}}", "\u{2}");
    for (name, value) in consts {
        text = text.replace(&format!("{{{name}}}"), value);
    }
    text.replace('\u{1}', "{").replace('\u{2}', "}")
}

/// Upper-case HTTP methods used in `get(h).post(h)` style handler chains.
fn handler_methods(chain: &str) -> Vec<String> {
    let mut found = Vec::new();
    for method in METHODS {
        let mut from = 0;
        while let Some(offset) = chain[from..].find(method) {
            let at = from + offset;
            let before = chain[..at].chars().last();
            let after = chain[at + method.len()..].chars().next();
            if !before.is_some_and(|c| c.is_alphanumeric() || c == '_') && after == Some('(') {
                found.push(method.to_uppercase());
            }
            from = at + method.len();
        }
    }
    found
}

/// Every `.route(path, handlers)` registration of one source file.
fn code_routes(text: &str) -> BTreeSet<Route> {
    let code: String = text
        .lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n");
    let consts = string_consts(&code);
    let mut found = BTreeSet::new();
    let mut from = 0;
    while let Some(offset) = code[from..].find(".route(") {
        let open = from + offset + ".route".len();
        let Some(close) = matching_paren(&code, open) else {
            break;
        };
        let (first, chain) = split_first_argument(&code[open + 1..close]);
        let path = match first.split_once('"') {
            Some((_, after)) => after
                .split_once('"')
                .map(|(template, _)| expand(template, &consts)),
            None => {
                let name = first.trim().trim_start_matches('&');
                consts
                    .iter()
                    .find(|(candidate, _)| candidate == name)
                    .map(|(_, value)| value.clone())
            }
        };
        if let Some(path) = path {
            for method in handler_methods(chain) {
                found.insert((method, normalise(&path)));
            }
        }
        from = close;
    }
    found
}

fn all_code_routes() -> BTreeSet<Route> {
    let mut files = Vec::new();
    rust_files(&root().join("src"), &mut files);
    let mut found = BTreeSet::new();
    for file in files {
        found.extend(code_routes(
            &std::fs::read_to_string(&file).expect("read source"),
        ));
    }
    found
}

fn expected_new_in(
    list: &[(&'static str, &'static str, &'static str)],
    route: &Route,
) -> Option<&'static str> {
    list.iter()
        .find(|(method, needle, _)| {
            (*method == "*" || *method == route.0) && route.1.contains(needle)
        })
        .map(|(_, _, owner)| *owner)
}

fn expected_new(route: &Route) -> Option<&'static str> {
    expected_new_in(EXPECTED_NEW, route)
}

fn contract() -> BTreeSet<Route> {
    let path = root().join("../../contracts/openapi/collaboration-scope-api.yaml");
    contract_routes(&std::fs::read_to_string(path).expect("read collaboration-scope-api.yaml"))
}

#[test]
fn contract_and_routers_register_the_same_collaboration_routes() {
    let contract = contract();
    let code = all_code_routes();
    assert!(
        contract.len() >= 20 && !code.is_empty(),
        "route extraction found nothing: the YAML `paths:` layout or the `.route(` call style changed; \
         update this test's parsers (contract {} routes, code {} routes)",
        contract.len(),
        code.len()
    );
    let missing_in_code: Vec<_> = contract
        .iter()
        .filter(|route| !code.contains(*route) && expected_new(route).is_none())
        .collect();
    let undocumented: Vec<_> = code
        .iter()
        .filter(|route| {
            SCOPE_PREFIXES.iter().any(|prefix| route.1.contains(prefix))
                && !contract.contains(*route)
                && expected_new(route).is_none()
        })
        .collect();
    for route in contract.iter().chain(code.iter()) {
        if let Some(owner) = expected_new(route) {
            let sides = (contract.contains(route), code.contains(route));
            eprintln!(
                "expected-new {} {} ({owner}): contract={}, code={}",
                route.0, route.1, sides.0, sides.1
            );
        }
    }
    assert!(
        missing_in_code.is_empty() && undocumented.is_empty(),
        "collaboration route parity broke.\n\
         In contracts/openapi/collaboration-scope-api.yaml but with no `.route(` registration \
         (add the route, or remove it from the contract): {missing_in_code:#?}\n\
         Registered under a collaboration prefix but missing from the contract (document it in \
         the YAML with its operationId, permission and responses): {undocumented:#?}\n\
         A route another lane is adding right now belongs in EXPECTED_NEW with its owner; \
         remove the entry once both sides carry it."
    );
}

#[test]
fn scope_prefixes_and_expected_new_entries_still_mean_something() {
    let contract = contract();
    for prefix in SCOPE_PREFIXES {
        assert!(
            contract.iter().any(|route| route.1.contains(prefix)),
            "SCOPE_PREFIXES entry {prefix} matches no contract path; update the list"
        );
    }
    for (method, needle, owner) in EXPECTED_NEW {
        assert!(
            *method == "*" || METHODS.contains(&method.to_lowercase().as_str()),
            "EXPECTED_NEW {needle} ({owner}) has an unknown method {method}"
        );
        assert!(
            needle.starts_with('/'),
            "EXPECTED_NEW needle {needle} must be a path fragment"
        );
    }
}

#[test]
fn parsers_read_the_router_and_contract_styles() {
    let source = r#"
        const BASE: &str = "/organizations/{organization_id}/projects/{project_id}/access";
        pub(crate) fn router() -> Router<AppState> {
            const ORG: &str = "/organizations/{organization_id}";
            Router::new()
                .route(BASE, get(get_access))
                .route(&format!("{BASE}/mine"), get(mine))
                .route(
                    &format!("{BASE}/regions/{{region_id}}"),
                    patch(update_region).delete(drop_region),
                )
                // .route("/commented/out", get(nope))
                .route(&format!("{ORG}/project-publications"), get(list_publications).post(stage_publication))
                .route("/plain/{id}", put(replace))
        }
    "#;
    let routes: Vec<_> = code_routes(source).into_iter().collect();
    let expected = [
        ("DELETE", "/organizations/{}/projects/{}/access/regions/{}"),
        ("GET", "/organizations/{}/projects/{}/access"),
        ("GET", "/organizations/{}/projects/{}/access/mine"),
        ("GET", "/organizations/{}/project-publications"),
        ("PATCH", "/organizations/{}/projects/{}/access/regions/{}"),
        ("POST", "/organizations/{}/project-publications"),
        ("PUT", "/plain/{}"),
    ];
    let mut expected: Vec<Route> = expected
        .iter()
        .map(|(method, path)| ((*method).to_owned(), (*path).to_owned()))
        .collect();
    expected.sort();
    assert_eq!(routes, expected);

    let yaml = "openapi: 3.1.0\npaths:\n  /a/{id}:\n    parameters:\n      - $ref: '#/x'\n    get:\n      operationId: a\n    delete:\n      operationId: b\n  /b:\n    post:\n      operationId: c\ncomponents:\n  schemas:\n    get:\n      type: object\n";
    let found: Vec<_> = contract_routes(yaml).into_iter().collect();
    assert_eq!(
        found,
        vec![
            ("DELETE".to_owned(), "/a/{}".to_owned()),
            ("GET".to_owned(), "/a/{}".to_owned()),
            ("POST".to_owned(), "/b".to_owned()),
        ]
    );
}

#[test]
fn expected_new_matches_by_method_and_fragment() {
    // Synthetic list: the real EXPECTED_NEW is empty and must not be needed to test the mechanism.
    let list: &[(&str, &str, &str)] = &[
        ("GET", "/widgets/{}/history", "lane X (history)"),
        ("*", "/widget-set", "lane Y (set)"),
    ];
    let get = |path: &str| ("GET".to_owned(), path.to_owned());
    assert_eq!(
        expected_new_in(list, &get("/o/{}/widgets/{}/history")),
        Some("lane X (history)")
    );
    assert_eq!(
        expected_new_in(list, &("POST".to_owned(), "/x/widget-set/{}".to_owned())),
        Some("lane Y (set)")
    );
    assert!(expected_new_in(
        list,
        &("DELETE".to_owned(), "/o/{}/widgets/{}/history".to_owned())
    )
    .is_none());
    assert!(expected_new_in(list, &get("/o/{}/widgets")).is_none());
    assert!(expected_new_in(&[], &get("/anything")).is_none());
}

#[test]
fn feature_set_lease_batch_routes_exist_on_both_sides() {
    let contract = contract();
    let code = all_code_routes();
    for suffix in [
        "/collaboration/edit-locks/batch",
        "/collaboration/edit-locks/batch/release",
    ] {
        let route = (
            "POST".to_owned(),
            format!("/organizations/{{}}/projects/{{}}{suffix}"),
        );
        assert!(contract.contains(&route), "contract is missing {route:?}");
        assert!(
            code.contains(&route),
            "no .route( registration (team.rs) for {route:?}"
        );
    }
}
