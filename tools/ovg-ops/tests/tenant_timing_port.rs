//! Port of tools/tests/test_tenant_timing.py against `ovg-ops check-tenant-timing`.
//! `collect` and the limit tables are private to the binary, so the Python
//! `collect(report, LIMITS)` calls are replayed as CLI runs: the P1 report under test is
//! paired with a valid bootstrap report, and an accepted/rejected `collect` becomes exit
//! code 0 / 1 with the Python-identical stdout. UNVERIFIED: written without being run.

mod support;

use support::{b64, ops, out, scratch, write};

const REJECTED: &str = "Tenant timing evidence: missing, invalid, duplicate or over budget\n";

fn attachment(name: &str, payload: &str) -> String {
    format!(
        "{{\"name\":\"{name}\",\"contentType\":\"application/json\",\"body\":\"{}\"}}",
        b64(payload)
    )
}

fn report(attachments: &[String], status: &str) -> String {
    format!(
        "{{\"suites\":[{{\"suites\":[{{\"specs\":[{{\"tests\":[{{\"expectedStatus\":\"passed\",\"results\":[{{\"status\":\"{status}\",\"attachments\":[{}]}}]}}]}}]}}]}}]}}",
        attachments.join(",")
    )
}

fn p1() -> Vec<String> {
    let mut items: Vec<String> = (1..=3)
        .map(|i| {
            attachment(
                &format!("sc-001-switch-{i}"),
                &format!("{{\"switchNumber\": {i}, \"elapsedMs\": 42}}"),
            )
        })
        .collect();
    items.push(attachment(
        "sc-004-invitation-acceptance",
        "{\"elapsedMs\": 99}",
    ));
    items
}

fn bootstrap() -> String {
    report(
        &[attachment(
            "sc-011-bootstrap-timing",
            "{\"elapsedMs\": 120}",
        )],
        "passed",
    )
}

fn run(p1_report: &str, bootstrap_report: &str) -> std::process::Output {
    let dir = scratch("timing");
    let (a, b) = (dir.join("p1.json"), dir.join("bootstrap.json"));
    write(&a, p1_report);
    write(&b, bootstrap_report);
    let result = ops(&[
        "check-tenant-timing",
        a.to_str().unwrap(),
        b.to_str().unwrap(),
    ]);
    let _ = std::fs::remove_dir_all(dir);
    result
}

#[test]
fn collects_exact_passing_measurements() {
    let result = run(&report(&p1(), "passed"), &bootstrap());
    assert_eq!(result.status.code(), Some(0), "{}", out(&result));
    assert_eq!(
        out(&result),
        "Tenant timing evidence: sc-001-switch-1: 42 ms\n\
Tenant timing evidence: sc-001-switch-2: 42 ms\n\
Tenant timing evidence: sc-001-switch-3: 42 ms\n\
Tenant timing evidence: sc-004-invitation-acceptance: 99 ms\n\
Tenant timing evidence: sc-011-bootstrap-timing: 120 ms\n\
SC-013 requires separate uncoached human evidence\n"
    );
}

fn assert_rejected(attachments: Vec<String>, status: &str, why: &str) {
    let result = run(&report(&attachments, status), &bootstrap());
    assert_eq!(result.status.code(), Some(1), "{why}");
    assert_eq!(out(&result), REJECTED, "{why}");
}

#[test]
fn rejects_incomplete_or_invalid_evidence() {
    let base = p1();
    let without_last = || base[..base.len() - 1].to_vec();

    assert_rejected(without_last(), "passed", "missing invitation measurement");

    let mut duplicate = base.clone();
    duplicate.push(base[0].clone());
    assert_rejected(duplicate, "passed", "duplicate attachment");

    assert_rejected(base.clone(), "failed", "failed result is not evidence");

    let mut foreign = base.clone();
    foreign.push(attachment("sc-011-bootstrap-timing", "{\"elapsedMs\": 1}"));
    assert_rejected(foreign, "passed", "bootstrap evidence in the P1 report");

    let mut over = without_last();
    over.push(attachment(
        "sc-004-invitation-acceptance",
        "{\"elapsedMs\": 180000}",
    ));
    assert_rejected(over, "passed", "budget is exclusive");

    let mut boolean = without_last();
    boolean.push(attachment(
        "sc-004-invitation-acceptance",
        "{\"elapsedMs\": true}",
    ));
    assert_rejected(boolean, "passed", "true is not a measurement");

    let mut extra = without_last();
    extra.push(attachment(
        "sc-004-invitation-acceptance",
        "{\"elapsedMs\": 1, \"extra\": \"x\"}",
    ));
    assert_rejected(extra, "passed", "unexpected payload key");

    let mut mismatched = vec![attachment(
        "sc-001-switch-1",
        "{\"switchNumber\": 2, \"elapsedMs\": 42}",
    )];
    mismatched.extend_from_slice(&base[1..]);
    assert_rejected(mismatched, "passed", "switch number differs from name");
}

#[test]
fn unreadable_reports_and_wrong_arity_never_echo_contents() {
    let dir = scratch("timing-usage");
    let missing = dir.join("missing.json");
    let result = ops(&[
        "check-tenant-timing",
        missing.to_str().unwrap(),
        missing.to_str().unwrap(),
    ]);
    assert_eq!(result.status.code(), Some(1));
    assert_eq!(out(&result), REJECTED);
    assert_eq!(ops(&["check-tenant-timing", "one"]).status.code(), Some(2));
    let _ = std::fs::remove_dir_all(dir);
}
