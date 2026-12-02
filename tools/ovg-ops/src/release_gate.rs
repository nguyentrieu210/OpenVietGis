//! Native `tools/check_release_gate.py`: fail-closed release preflight for an exact
//! checkout. It never creates or approves a verification record; a structurally
//! consistent inventory is not independent CI, security or human acceptance.
//!
//! The inventory is the same catalogue the Python gate imported from
//! `openvietgis_api.domains.ops.domain` and the Rust API serves from
//! `apps/api-rust/src/ops.rs`; `catalogue_matches_rust_api_source` keeps the copies
//! from drifting. UNVERIFIED until built.

use crate::args;
use crate::fsutil::repo_root;
use crate::pyjson::J;
use std::process::Command;

const RELEASE_CAPABILITIES: [(&str, &str, &str); 15] = [
    ("R001", "Platform Foundation", "M0"),
    ("R002", "Identity, Organization & Tenancy", "M1"),
    ("R003", "Spatial Catalog & CRS (VN-2000)", "M1"),
    ("R004", "Map Workspace", "M1"),
    ("R005", "Import & Export + Durable Jobs", "M1"),
    ("R006", "Editing & Change History", "M2"),
    ("R007", "Attribute & Spatial Query", "M2"),
    ("R008", "Processing & Jobs (Buffer/Clip/Dissolve)", "M2"),
    ("R009", "Cartography & Print Output (PNG/PDF)", "M2"),
    ("R010", "External Sources (SSRF-safe Allowlist)", "M3"),
    ("R011", "Team Collaboration & Reviews", "M3"),
    ("R012", "CAD 2D DXF & Precision COGO", "M3"),
    ("R013", "Field & Offline GeoPackage + Sync", "M3"),
    ("R014", "Internal Extension Platform", "M3"),
    ("R015", "Production Operations & Self-Host Profile", "M3"),
];
const DEFAULT_REQUESTED_FEATURES: [&str; 7] =
    ["R001", "R002", "R003", "R004", "R005", "R006", "R007"];

fn mandatory_team_release(id: &str) -> bool {
    DEFAULT_REQUESTED_FEATURES.contains(&id) || id == "R011" || id == "R015"
}

/// Certification inventory: no release is certified without an accepted exact-candidate record.
pub fn release_inventory() -> J {
    let items: Vec<J> = RELEASE_CAPABILITIES
        .iter()
        .map(|(id, name, milestone)| {
            J::obj(vec![
                ("id", J::s(id)),
                ("name", J::s(name)),
                ("milestone", J::s(milestone)),
                ("enabled", J::Bool(false)),
                ("status", J::s("unverified")),
                ("reason", J::s("exact_candidate_profile_acceptance_missing")),
                ("required_for_team", J::Bool(mandatory_team_release(id))),
            ])
        })
        .collect();
    J::obj(vec![
        ("profile", J::s("self_host_team")),
        ("profile_status", J::s("unverified")),
        ("verified_candidate", J::Null),
        ("verification_record", J::Null),
        ("production_ready", J::Bool(false)),
        ("enabled_semantics", J::s("release_certification")),
        ("total_releases", J::i(items.len() as i64)),
        ("accepted_release_count", J::i(0)),
        ("items", J::Arr(items)),
    ])
}

pub fn release_gate_failures(report: &J, candidate: &str) -> Vec<String> {
    let mut failures = Vec::new();
    if !crate::release::is_sha(candidate) {
        failures.push("Expected an integrity-pinned 40-character source SHA.".to_owned());
    }
    if report.get("enabled_semantics").and_then(J::as_str) != Some("release_certification") {
        failures.push("Capability flags do not identify release certification.".to_owned());
    }
    if report.get("profile").and_then(J::as_str) != Some("self_host_team") {
        failures.push("Only the proposed small-team self-host profile is in scope.".to_owned());
    }
    if report.get("profile_status").and_then(J::as_str) != Some("accepted")
        || !report.get("production_ready").is_some_and(J::is_true)
    {
        failures.push("No accepted deployment profile; readiness is withheld.".to_owned());
    }
    if report.get("verified_candidate").and_then(J::as_str) != Some(candidate) {
        failures.push("No verification pinned to this exact candidate.".to_owned());
    }
    if !report.get("verification_record").is_some_and(J::truthy) {
        failures.push("Independent release verification record is absent.".to_owned());
    }

    let rows: Option<Vec<&J>> = match report.get("items") {
        Some(J::Arr(items)) if items.iter().all(|row| row.as_object().is_some()) => {
            Some(items.iter().collect())
        }
        _ => None,
    };
    let Some(rows) = rows else {
        failures.push("Release inventory is missing or malformed.".to_owned());
        return failures;
    };

    let ids: Vec<Option<&str>> = rows
        .iter()
        .map(|row| row.get("id").and_then(J::as_str))
        .collect();
    let mut sorted: Vec<&str> = ids.iter().flatten().copied().collect();
    sorted.sort_unstable();
    let mut expected: Vec<&str> = RELEASE_CAPABILITIES.iter().map(|(id, _, _)| *id).collect();
    expected.sort_unstable();
    if ids.len() != RELEASE_CAPABILITIES.len() || sorted.len() != ids.len() || sorted != expected {
        failures
            .push("Release inventory must contain each stable roadmap ID exactly once.".to_owned());
    }
    if report.get("total_releases").and_then(J::as_i64) != Some(rows.len() as i64) {
        failures.push("Inventory count does not match its records.".to_owned());
    }

    let enabled = |row: &J| row.get("enabled").is_some_and(J::is_true);
    let advertised: Vec<&str> = rows
        .iter()
        .copied()
        .filter(|row| enabled(row))
        .filter_map(|row| row.get("id").and_then(J::as_str))
        .collect();
    let certified: Vec<&str> = rows
        .iter()
        .copied()
        .filter(|row| {
            enabled(row)
                && row.get("status").and_then(J::as_str) == Some("accepted")
                && row.get("evidence").is_some_and(J::truthy)
        })
        .filter_map(|row| row.get("id").and_then(J::as_str))
        .collect();
    if certified.len() != advertised.len() || advertised.iter().any(|id| !certified.contains(id)) {
        failures.push("One or more advertised releases lack accepted evidence.".to_owned());
    }
    let mut distinct = certified.clone();
    distinct.sort_unstable();
    distinct.dedup();
    if report.get("accepted_release_count").and_then(J::as_i64) != Some(distinct.len() as i64) {
        failures
            .push("Certification count is inconsistent with evidence-bearing records.".to_owned());
    }
    let mut missing: Vec<&str> = RELEASE_CAPABILITIES
        .iter()
        .map(|(id, _, _)| *id)
        .filter(|id| mandatory_team_release(id) && !distinct.contains(id))
        .collect();
    if !missing.is_empty() {
        missing.sort_unstable();
        failures.push(format!(
            "Mandatory team releases not certified: {}",
            missing.join(", ")
        ));
    }
    failures
}

pub fn run(argv: &[String]) -> i32 {
    let parsed = match args::parse(argv, &["candidate", "root"], &[]) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("error: {error}");
            return 2;
        }
    };
    let candidate = match parsed.opt("candidate").filter(|value| !value.is_empty()) {
        Some(candidate) => candidate.to_owned(),
        None => {
            let head = repo_root(parsed.opt("root")).and_then(|root| {
                Command::new("git")
                    .args(["rev-parse", "--verify", "HEAD"])
                    .current_dir(root)
                    .output()
                    .map_err(|error| error.to_string())
            });
            match head {
                Ok(output) if output.status.success() => {
                    String::from_utf8_lossy(&output.stdout).trim().to_owned()
                }
                _ => {
                    eprintln!("error: unable to resolve HEAD; pass --candidate");
                    return 1;
                }
            }
        }
    };
    println!("Release preflight \u{2014} candidate {candidate}");
    let failures = release_gate_failures(&release_inventory(), &candidate);
    if failures.is_empty() {
        println!(
            "Release inventory structurally consistent; independent acceptance still required."
        );
        return 0;
    }
    for reason in failures {
        println!("RELEASE BLOCKED: {reason}");
    }
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn uncertified_inventory_blocks_release() {
        let failures = release_gate_failures(&release_inventory(), SHA);
        assert!(failures
            .iter()
            .any(|f| f.contains("No accepted deployment profile")));
        assert!(failures
            .iter()
            .any(|f| f.contains("No verification pinned")));
        assert!(failures
            .iter()
            .any(|f| f.starts_with("Mandatory team releases not certified: R001, R002")));
    }

    #[test]
    fn malformed_candidate_and_inventory_are_rejected() {
        assert!(release_gate_failures(&release_inventory(), "HEAD")
            .iter()
            .any(|f| f.contains("40-character")));
        let broken = J::obj(vec![("items", J::s("nope"))]);
        assert!(release_gate_failures(&broken, SHA)
            .iter()
            .any(|f| f.contains("missing or malformed")));
    }

    #[test]
    fn mandatory_set_matches_python_domain() {
        let required: Vec<&str> = RELEASE_CAPABILITIES
            .iter()
            .map(|(id, _, _)| *id)
            .filter(|id| mandatory_team_release(id))
            .collect();
        assert_eq!(
            required,
            vec!["R001", "R002", "R003", "R004", "R005", "R006", "R007", "R011", "R015"]
        );
    }

    #[test]
    fn catalogue_matches_rust_api_source() {
        let source = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../apps/api-rust/src/ops.rs"
        ))
        .expect("apps/api-rust/src/ops.rs");
        for (id, name, milestone) in RELEASE_CAPABILITIES {
            assert!(
                source.contains(&format!("(\"{id}\", \"{name}\", \"{milestone}\")")),
                "{id}"
            );
        }
    }
}
