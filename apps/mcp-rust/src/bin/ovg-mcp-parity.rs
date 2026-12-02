//! Offline contract-parity report, native replacement for `tools/benchmark/spec066/mcp-contract-parity.py`.
//! The native `Registry` is the reference; it must expose every frozen workspace contract
//! (`contracts/workspace-tools.json`, originally exported from the retired Python adapter, archived
//! ref backup/085-before-python-retirement-20261202) unchanged apart from the shared optional
//! `session_id` field and the root `additionalProperties:false` rule. Prints JSON, exits 1 on drift.
//! No network, credentials or live GIS session. UNVERIFIED: not compiled or run.
use openvietgis_mcp_rust::{tools::Registry, PROTOCOLS};
use serde_json::{json, Value};
use std::collections::HashSet;

const EXPECTED_TOOLS: usize = 39;

fn main() {
    let contract: Vec<Value> = serde_json::from_str(include_str!("../../contracts/workspace-tools.json")).expect("checked-in contract");
    let registry = Registry::new();
    let mut mismatches = Vec::new();
    for expected in &contract {
        let name = expected["name"].as_str().unwrap_or("");
        let mut want = expected["inputSchema"].clone();
        want["additionalProperties"] = json!(false);
        let ok = registry.list().iter().find(|t| t["name"] == name).is_some_and(|actual| {
            let mut schema = actual["inputSchema"].clone();
            if let Some(p) = schema["properties"].as_object_mut() { p.remove("session_id"); }
            if let Some(r) = schema["required"].as_array_mut() { r.retain(|x| x != "session_id"); }
            schema == want && actual["description"] == expected["description"] && actual["annotations"] == expected["annotations"]
        });
        if !ok { mismatches.push(name.to_string()); }
    }
    let frozen: HashSet<&str> = contract.iter().filter_map(|t| t["name"].as_str()).collect();
    let mut extra: Vec<&str> = registry.list().iter().filter_map(|t| t["name"].as_str()).filter(|n| !frozen.contains(n)).collect();
    extra.sort_unstable();
    let sha = std::process::Command::new("git").args(["rev-parse", "HEAD"]).output().ok()
        .filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    let report = json!({
        "candidate_sha": sha,
        "registry_tools": registry.list().len(),
        "workspace_contract_tools": contract.len(),
        "workspace_schema_mismatches": mismatches,
        "shared_optional_scope_field": "session_id",
        "runtime_schema_rule": "Registry sets root additionalProperties=false on every tool.",
        "extra_shared_tools": extra,
        "protocols": {"current": PROTOCOLS[3], "legacy": PROTOCOLS[2], "accepted": PROTOCOLS},
        "oracle": "backup/085-before-python-retirement-20261202 (retired Python adapter)",
        "method": "In-process native Registry listing compared to the frozen workspace contract; no Python process.",
        "live_network": false,
    });
    println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
    if registry.list().len() != EXPECTED_TOOLS || !mismatches.is_empty() { std::process::exit(1); }
}
