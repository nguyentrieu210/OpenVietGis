//! Native `tools/check_tenant_timing.py`: verify only the synthetic, scalar browser
//! timing evidence attached to Playwright JSON reports. Report contents and parser
//! errors are never printed. UNVERIFIED until compared with the Python checker.

use ovg_pyjson::{self as pyjson, J};
use std::fs;
use std::path::Path;

const P1_LIMITS: [(&str, i64); 4] = [
    ("sc-001-switch-1", 10_000),
    ("sc-001-switch-2", 10_000),
    ("sc-001-switch-3", 10_000),
    ("sc-004-invitation-acceptance", 180_000),
];
const BOOTSTRAP_LIMITS: [(&str, i64); 1] = [("sc-011-bootstrap-timing", 300_000)];

/// Missing, ambiguous, malformed or over-budget timing evidence (no detail by design).
#[derive(Debug, PartialEq)]
pub struct TimingEvidenceError;

type Outcome<T> = Result<T, TimingEvidenceError>;

fn list<'a>(parent: &'a J, key: &str) -> Outcome<&'a [J]> {
    match parent.get(key) {
        None => Ok(&[]),
        Some(J::Arr(items)) => Ok(items),
        Some(_) => Err(TimingEvidenceError),
    }
}

/// Results of every test whose expected status is `passed`, depth first like the Python generator.
fn passed_results<'a>(suites: &'a [J], out: &mut Vec<&'a J>) -> Outcome<()> {
    for suite in suites {
        if suite.as_object().is_none() {
            return Err(TimingEvidenceError);
        }
        for spec in list(suite, "specs")? {
            for test in list(spec, "tests")? {
                if test.get("expectedStatus").and_then(J::as_str) == Some("passed") {
                    out.extend(list(test, "results")?);
                }
            }
        }
        passed_results(list(suite, "suites")?, out)?;
    }
    Ok(())
}

/// Strict standard-alphabet Base64 (`validate=True`): no whitespace, canonical length and padding.
fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.len() % 4 != 0 {
        return None;
    }
    let padding = bytes.iter().rev().take_while(|&&b| b == b'=').count();
    if padding > 2 {
        return None;
    }
    let body = &bytes[..bytes.len() - padding];
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let (mut buffer, mut bits) = (0u32, 0u32);
    for &byte in body {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32;
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Some(out)
}

pub fn collect(report: &J, limits: &[(&str, i64)]) -> Outcome<Vec<(String, i64)>> {
    let suites = match report.get("suites") {
        Some(J::Arr(items)) => items,
        _ => return Err(TimingEvidenceError),
    };
    let mut results = Vec::new();
    passed_results(suites, &mut results)?;
    let known = |name: &str| {
        P1_LIMITS
            .iter()
            .chain(BOOTSTRAP_LIMITS.iter())
            .any(|(n, _)| *n == name)
    };
    let mut measured: Vec<(String, i64)> = Vec::new();
    for result in results {
        if result.get("status").and_then(J::as_str) != Some("passed") {
            continue;
        }
        for attachment in list(result, "attachments")? {
            let Some(name) = attachment.get("name").and_then(J::as_str) else {
                continue;
            };
            if !known(name) {
                continue;
            }
            let Some(&(_, limit)) = limits.iter().find(|(n, _)| *n == name) else {
                return Err(TimingEvidenceError);
            };
            if measured.iter().any(|(n, _)| n == name) {
                return Err(TimingEvidenceError);
            }
            if attachment.get("contentType").and_then(J::as_str) != Some("application/json") {
                return Err(TimingEvidenceError);
            }
            let body = attachment
                .get("body")
                .and_then(J::as_str)
                .ok_or(TimingEvidenceError)?;
            let decoded = base64_decode(body).ok_or(TimingEvidenceError)?;
            let text = String::from_utf8(decoded).map_err(|_| TimingEvidenceError)?;
            let payload = pyjson::parse(&text).map_err(|_| TimingEvidenceError)?;
            let mut keys = payload.keys().ok_or(TimingEvidenceError)?;
            keys.sort_unstable();
            let mut expected = vec!["elapsedMs"];
            if name.starts_with("sc-001-switch-") {
                expected.push("switchNumber");
                let number = name
                    .chars()
                    .last()
                    .and_then(|c| c.to_digit(10))
                    .ok_or(TimingEvidenceError)?;
                if payload.get("switchNumber").and_then(J::as_i64) != Some(i64::from(number)) {
                    return Err(TimingEvidenceError);
                }
            }
            expected.sort_unstable();
            let elapsed = payload
                .get("elapsedMs")
                .and_then(J::as_i64)
                .ok_or(TimingEvidenceError)?;
            if keys != expected || !(0..limit).contains(&elapsed) {
                return Err(TimingEvidenceError);
            }
            measured.push((name.to_owned(), elapsed));
        }
    }
    let mut got: Vec<&str> = measured.iter().map(|(n, _)| n.as_str()).collect();
    let mut want: Vec<&str> = limits.iter().map(|(n, _)| *n).collect();
    got.sort_unstable();
    want.sort_unstable();
    if got != want {
        return Err(TimingEvidenceError);
    }
    Ok(measured)
}

fn load(path: &Path, limits: &[(&str, i64)]) -> Outcome<Vec<(String, i64)>> {
    let text = fs::read_to_string(path).map_err(|_| TimingEvidenceError)?;
    let report = pyjson::parse(&text).map_err(|_| TimingEvidenceError)?;
    collect(&report, limits)
}

pub fn run(argv: &[String]) -> i32 {
    if argv.len() != 2 {
        eprintln!("usage: ovg-ops check-tenant-timing <p1_report> <bootstrap_report>");
        return 2;
    }
    let outcome = load(Path::new(&argv[0]), &P1_LIMITS).and_then(|p1| {
        load(Path::new(&argv[1]), &BOOTSTRAP_LIMITS).map(|bootstrap| (p1, bootstrap))
    });
    let Ok((p1, bootstrap)) = outcome else {
        // Do not print arbitrary report contents or parsing exception payloads.
        println!("Tenant timing evidence: missing, invalid, duplicate or over budget");
        return 1;
    };
    for (name, elapsed) in p1.iter().chain(bootstrap.iter()) {
        println!("Tenant timing evidence: {name}: {elapsed} ms");
    }
    println!("SC-013 requires separate uncoached human evidence");
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(text: &str) -> String {
        const ALPHABET: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in text.as_bytes().chunks(3) {
            let n = chunk.iter().enumerate().fold(0u32, |acc, (i, b)| {
                acc | (u32::from(*b) << (16 - 8 * i as u32))
            });
            for i in 0..4 {
                if i <= chunk.len() {
                    out.push(ALPHABET[((n >> (18 - 6 * i as u32)) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    fn attachment(name: &str, payload: &str) -> String {
        format!(
            r#"{{"name":"{name}","contentType":"application/json","body":"{}"}}"#,
            b64(payload)
        )
    }

    fn report(attachments: &[String]) -> J {
        let text = format!(
            r#"{{"suites":[{{"specs":[{{"tests":[{{"expectedStatus":"passed","results":[{{"status":"passed","attachments":[{}]}}]}}]}}]}}]}}"#,
            attachments.join(",")
        );
        pyjson::parse(&text).unwrap()
    }

    #[test]
    fn base64_round_trips_and_rejects_noise() {
        assert_eq!(
            base64_decode(&b64("{\"elapsedMs\":5}")).unwrap(),
            b"{\"elapsedMs\":5}"
        );
        assert!(base64_decode("QQ=").is_none());
        assert!(base64_decode("QQ==\n").is_none());
        assert!(base64_decode("Q Q=").is_none());
    }

    #[test]
    fn bootstrap_evidence_within_budget_is_accepted_and_over_budget_rejected() {
        let ok = report(&[attachment(
            "sc-011-bootstrap-timing",
            r#"{"elapsedMs":1200}"#,
        )]);
        assert_eq!(
            collect(&ok, &BOOTSTRAP_LIMITS).unwrap(),
            vec![("sc-011-bootstrap-timing".to_owned(), 1200)]
        );
        let slow = report(&[attachment(
            "sc-011-bootstrap-timing",
            r#"{"elapsedMs":300000}"#,
        )]);
        assert!(collect(&slow, &BOOTSTRAP_LIMITS).is_err());
    }

    #[test]
    fn duplicate_wrong_scope_and_extra_key_evidence_is_rejected() {
        let one = attachment("sc-011-bootstrap-timing", r#"{"elapsedMs":1}"#);
        assert!(collect(&report(&[one.clone(), one]), &BOOTSTRAP_LIMITS).is_err());
        let wrong = report(&[attachment("sc-011-bootstrap-timing", r#"{"elapsedMs":1}"#)]);
        assert!(collect(&wrong, &P1_LIMITS).is_err());
        let extra = report(&[attachment(
            "sc-011-bootstrap-timing",
            r#"{"elapsedMs":1,"x":2}"#,
        )]);
        assert!(collect(&extra, &BOOTSTRAP_LIMITS).is_err());
        assert!(collect(&pyjson::parse("{}").unwrap(), &BOOTSTRAP_LIMITS).is_err());
    }

    #[test]
    fn switch_number_must_match_attachment_name() {
        let good = report(&[attachment(
            "sc-001-switch-2",
            r#"{"elapsedMs":10,"switchNumber":2}"#,
        )]);
        let limits = [("sc-001-switch-2", 10_000)];
        assert!(collect(&good, &limits).is_ok());
        let bad = report(&[attachment(
            "sc-001-switch-2",
            r#"{"elapsedMs":10,"switchNumber":3}"#,
        )]);
        assert!(collect(&bad, &limits).is_err());
    }
}
