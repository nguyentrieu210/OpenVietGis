//! Port of tools/tests/test_release_gate.py. The Python tests mutated the in-memory
//! `release_inventory()` before calling `release_gate_failures`; the binary only ever
//! checks its own catalogue, so the gate modules are compiled into this test crate by
//! path (the crate has no library target). UNVERIFIED: written without being run.
//!
//! shortcut: path-included modules also re-run their in-crate unit tests here; switch to
//! a `lib` target for ovg-ops if more tests need internals.

#![allow(dead_code, unused_imports)]

#[path = "../src/args.rs"]
mod args;
#[path = "../src/fsutil.rs"]
mod fsutil;
#[path = "../src/release.rs"]
mod release;
#[path = "../src/release_gate.rs"]
mod release_gate;
mod support;

use ovg_pyjson::J;
use release_gate::{release_gate_failures, release_inventory};

const CANDIDATE: &str = "1111111111111111111111111111111111111111";

fn contains(reasons: &[String], needle: &str) -> bool {
    reasons.iter().any(|reason| reason.contains(needle))
}

/// Set (or replace) `key` of a JSON object in place.
fn set(object: &mut J, key: &str, value: J) {
    let J::Obj(entries) = object else {
        panic!("not an object")
    };
    match entries.iter_mut().find(|(k, _)| k == key) {
        Some(slot) => slot.1 = value,
        None => entries.push((key.to_owned(), value)),
    }
}

fn items(report: &mut J) -> &mut Vec<J> {
    let J::Obj(entries) = report else {
        panic!("not an object")
    };
    match entries.iter_mut().find(|(k, _)| k == "items") {
        Some((_, J::Arr(rows))) => rows,
        _ => panic!("items missing"),
    }
}

#[test]
fn absent_exact_candidate_acceptance_blocks_release() {
    let reasons = release_gate_failures(&release_inventory(), CANDIDATE);
    assert!(contains(&reasons, "No accepted deployment profile"));
    assert!(contains(&reasons, "exact candidate"));
    assert!(contains(&reasons, "Mandatory team releases not certified"));
}

#[test]
fn static_all_true_flags_do_not_pass_release_gate() {
    let mut report = release_inventory();
    set(&mut report, "accepted_release_count", J::i(15));
    for row in items(&mut report) {
        set(row, "enabled", J::Bool(true));
        set(row, "status", J::s("accepted"));
    }
    let reasons = release_gate_failures(&report, CANDIDATE);
    assert!(contains(&reasons, "lack accepted evidence"));
    assert!(contains(&reasons, "Certification count"));
}

#[test]
fn duplicate_or_missing_ids_cannot_be_certified() {
    let mut report = release_inventory();
    let first_id = items(&mut report)[0].get("id").cloned().expect("id");
    set(&mut items(&mut report)[1], "id", first_id);
    let reasons = release_gate_failures(&report, CANDIDATE);
    assert!(contains(&reasons, "exactly once"));
}

#[test]
fn candidate_and_scope_mismatch_block_release() {
    let mut report = release_inventory();
    set(
        &mut report,
        "verified_candidate",
        J::s("2222222222222222222222222222222222222222"),
    );
    set(&mut report, "profile", J::s("cloud_saas"));
    let reasons = release_gate_failures(&report, CANDIDATE);
    assert!(contains(&reasons, "self-host profile"));
    assert!(contains(&reasons, "exact candidate"));
}

#[test]
fn binary_blocks_the_uncertified_catalogue_for_the_same_candidate() {
    // Not in the Python file: the CLI wiring of the same first case.
    let result = support::ops(&["check-release-gate", "--candidate", CANDIDATE]);
    assert_eq!(result.status.code(), Some(1));
    let stdout = support::out(&result);
    assert!(stdout.contains("RELEASE BLOCKED: No accepted deployment profile"));
    assert!(stdout.contains("exact candidate"));
    assert!(stdout.contains("RELEASE BLOCKED: Mandatory team releases not certified"));
}
