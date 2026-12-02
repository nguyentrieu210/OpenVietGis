//! UNVERIFIED: not compiled or run.
//!
//! `spec066-postgis-viewport` (SQL-only measurements over `docker exec ... psql` on a disposable
//! fixture database) and `spec066-qualification-gate` (fail-closed checks of browser lab samples).

use crate::args;
use ovg_pyjson::{self as pyjson, J};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::process::{Command, Stdio};

type Res<T> = Result<T, String>;

// ---------------------------------------------------------------- shared helpers

fn strs<I, T>(items: I) -> J
where
    I: IntoIterator<Item = T>,
    T: AsRef<str>,
{
    J::Arr(items.into_iter().map(|x| J::s(x.as_ref())).collect())
}

fn num(value: usize) -> J {
    J::i(value as i64)
}

fn get_or(value: &J, key: &str, default: J) -> J {
    value.get(key).cloned().unwrap_or(default)
}

fn finish(result: Res<String>) -> i32 {
    match result {
        Ok(text) => {
            println!("{text}");
            0
        }
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}

/// Run a program; `(success, stdout)`. `inherit_stderr` mirrors `check_output` (true) versus
/// `capture_output=True` whose stderr is discarded (false).
fn capture(
    program: &str,
    arguments: &[&str],
    input: Option<&str>,
    inherit_stderr: bool,
) -> Res<(bool, String)> {
    let mut child = Command::new(program)
        .args(arguments)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(if inherit_stderr {
            Stdio::inherit()
        } else {
            Stdio::null()
        })
        .spawn()
        .map_err(|error| format!("Unable to start {program}: {error}"))?;
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        stdin
            .write_all(text.as_bytes())
            .map_err(|error| format!("Unable to write to {program}: {error}"))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|error| format!("Unable to wait for {program}: {error}"))?;
    Ok((
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    ))
}

// ---------------------------------------------------------------- postgis-viewport

const CONTAINER: &str = "ovg066-postgis-fixture";
const TABLE: &str = "ovg066_fixture.features";
const ORG: &str = "00000000-0000-0000-0000-000000000001";
const PROJECT: &str = "00000000-0000-0000-0000-000000000002";
const BOX: &str = "ST_MakeEnvelope(105.51,20.51,105.52,20.52,4326)";
const DOMAIN: &str =
    "ST_CoveredBy(geometry, ST_MakeEnvelope(-180,-85.0511287798066,180,85.0511287798066,4326))";

fn valid_expression() -> String {
    format!(
        "content_revision=repeat('a',64) AND schema_revision=repeat('b',64) AND geometry_state='present' AND ST_SRID(geometry)=4326 AND ST_GeometryType(geometry)='ST_Point' AND {DOMAIN}"
    )
}

fn psql(sql: &str) -> Res<String> {
    let (ok, out) = capture(
        "docker",
        &[
            "exec",
            "-i",
            CONTAINER,
            "psql",
            "-X",
            "-qAt",
            "-v",
            "ON_ERROR_STOP=1",
            "-U",
            "postgres",
            "-d",
            "ovg066",
        ],
        Some(sql),
        true,
    )?;
    if ok {
        Ok(out.trim().to_owned())
    } else {
        Err("docker exec psql returned a non-zero exit status.".to_owned())
    }
}

fn scoped(sql: &str, mode: &str, org: &str) -> Res<String> {
    psql(&format!(
        "BEGIN READ ONLY; SET LOCAL ROLE openvietgis_runtime; SET LOCAL openvietgis.organization_id='{org}'; SET LOCAL openvietgis.project_id='{PROJECT}'; SET LOCAL ovg066.scope='{mode}'; SET LOCAL statement_timeout='15s'; {sql}; ROLLBACK;"
    ))
}

fn where_clause(scale: u64) -> String {
    format!(
        "organization_id='{ORG}' AND project_id='{PROJECT}' AND source_id='00000000-0000-0000-0000-{scale:012}'"
    )
}

fn viewport_query(scale: u64, mode: &str, candidate: bool, invalid: bool) -> String {
    let scope = where_clause(scale);
    let expected = if mode == "full" { scale } else { scale / 3 };
    let valid = if invalid {
        format!("({}) AND feature_id <> 'p00000003'", valid_expression())
    } else {
        valid_expression()
    };
    let summary = "summary AS MATERIALIZED (SELECT count(*) snapshot_count, coalesce(bool_and(valid IS TRUE),true) snapshot_valid FROM display)";
    let display = format!(
        "display AS {}MATERIALIZED (SELECT feature_id,geometry,({valid}) valid FROM {TABLE} WHERE {scope} LIMIT 50001)",
        if candidate { "NOT " } else { "" }
    );
    let matching = if candidate {
        format!(
            "SELECT feature_id,geometry,ST_NPoints(geometry) positions FROM {TABLE} CROSS JOIN summary WHERE {scope} AND geometry_state='present' AND snapshot_count={expected} AND snapshot_valid AND geometry && {BOX} AND ST_Intersects(geometry,{BOX})"
        )
    } else {
        format!(
            "SELECT feature_id,geometry,ST_NPoints(geometry) positions FROM display CROSS JOIN summary WHERE CASE WHEN snapshot_count={expected} AND snapshot_valid AND valid THEN ST_Intersects(geometry,{BOX}) ELSE false END"
        )
    };
    let mut sql = format!(
        "WITH {display}, {summary}, candidate AS MATERIALIZED ({matching} ORDER BY feature_id COLLATE \"C\" LIMIT 501) "
    );
    sql.push_str("SELECT snapshot_count,snapshot_valid,coalesce(array_agg(feature_id ORDER BY feature_id) FILTER (WHERE feature_id IS NOT NULL),'{}') AS ids FROM summary LEFT JOIN candidate ON true GROUP BY snapshot_count,snapshot_valid");
    sql
}

fn tile_query(scale: u64) -> String {
    format!(
        "SELECT feature_id FROM {TABLE} WHERE {} AND geometry_state='present' AND content_revision=repeat('a',64) AND schema_revision=repeat('b',64) AND ST_SRID(geometry)=4326 AND geometry && {BOX} AND ST_Intersects(geometry,{BOX}) ORDER BY feature_id COLLATE \"C\" LIMIT 10001",
        where_clause(scale)
    )
}

fn plan_indexes(plan: &J) -> Vec<String> {
    if let Some(name) = plan.get("Index Name") {
        return vec![name.as_str().unwrap_or_default().to_owned()];
    }
    plan.get("Plans")
        .and_then(J::as_array)
        .map(|children| children.iter().flat_map(plan_indexes).collect())
        .unwrap_or_default()
}

fn as_f64(value: &J) -> f64 {
    match value {
        J::Int(t) | J::Float(t) => t.parse().unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}

/// Five `EXPLAIN (ANALYZE,BUFFERS,FORMAT JSON)` runs; the median of an odd count is one sample.
fn measure(query: &str, mode: &str) -> Res<Vec<(String, J)>> {
    const COUNT: usize = 5;
    let mut plans = Vec::new();
    for _ in 0..COUNT {
        let text = scoped(
            &format!("EXPLAIN (ANALYZE,BUFFERS,FORMAT JSON) {query}"),
            mode,
            ORG,
        )?;
        match pyjson::parse(&text)? {
            J::Arr(mut items) if !items.is_empty() => plans.push(items.remove(0)),
            _ => return Err("EXPLAIN did not return a JSON plan array".to_owned()),
        }
    }
    let times: Vec<J> = plans
        .iter()
        .map(|p| get_or(p, "Execution Time", J::Null))
        .collect();
    let mut ordered = times.clone();
    ordered.sort_by(|a, b| as_f64(a).total_cmp(&as_f64(b)));
    let last = plans.last().cloned().unwrap_or(J::Null);
    let names: BTreeSet<String> = plan_indexes(&get_or(&last, "Plan", J::Null))
        .into_iter()
        .collect();
    Ok(vec![
        ("samples_ms".to_owned(), J::Arr(times)),
        ("median_ms".to_owned(), ordered[COUNT / 2].clone()),
        ("index_names".to_owned(), strs(names)),
        ("plan".to_owned(), last),
    ])
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn check(condition: bool, message: &str) -> Res<()> {
    if condition {
        Ok(())
    } else {
        Err(format!("AssertionError: {message}"))
    }
}

pub fn postgis_viewport(rest: &[String]) -> i32 {
    finish(postgis_report(rest))
}

fn postgis_report(rest: &[String]) -> Res<String> {
    if rest != ["--disposable-fixture"] {
        return Err("Explicit disposable fixture flag required".to_owned());
    }
    check(
        psql("SELECT current_database()")? == "ovg066",
        "database is not ovg066",
    )?;
    check(
        psql("SELECT count(*) FROM ovg066_fixture.features")? == "1230000",
        "fixture row count",
    )?;
    let database = psql("SELECT version() || ' / PostGIS ' || PostGIS_Lib_Version()")?;
    let mut tile: Vec<(String, J)> = Vec::new();
    let mut viewport: Vec<(String, J)> = Vec::new();
    let mut hashes: BTreeMap<String, String> = BTreeMap::new();
    // Compare the existing migration 0045 effect only inside this disposable DB.
    for leakproof in [false, true] {
        psql(&format!(
            "ALTER FUNCTION geometry_overlaps(geometry,geometry) {}",
            if leakproof {
                "LEAKPROOF"
            } else {
                "NOT LEAKPROOF"
            }
        ))?;
        for scale in [30_000u64, 100_000, 1_000_000] {
            for mode in ["full", "restricted"] {
                let key = format!(
                    "{scale}/{mode}/{}",
                    if leakproof { "True" } else { "False" }
                );
                let query = tile_query(scale);
                let mut entry = measure(&query, mode)?;
                let result = scoped(&query, mode, ORG)?;
                let hash = sha256_hex(result.as_bytes());
                let rows = if result.is_empty() {
                    0
                } else {
                    result.lines().count()
                };
                entry.push(("returned_rows".to_owned(), num(rows)));
                entry.push(("ordered_ids_sha256".to_owned(), J::s(&hash)));
                if leakproof {
                    let previous = hashes.get(&format!("{scale}/{mode}/False"));
                    check(previous == Some(&hash), "leakproof changed tile ordering")?;
                }
                hashes.insert(key.clone(), hash);
                tile.push((key, J::Obj(entry)));
            }
        }
        if leakproof {
            for mode in ["full", "restricted"] {
                let base = viewport_query(30_000, mode, false, false);
                let new = viewport_query(30_000, mode, true, false);
                check(
                    scoped(&base, mode, ORG)? == scoped(&new, mode, ORG)?,
                    "viewport result parity",
                )?;
                let invalid_base = scoped(&viewport_query(30_000, mode, false, true), mode, ORG)?;
                let invalid_new = scoped(&viewport_query(30_000, mode, true, true), mode, ORG)?;
                check(invalid_base == invalid_new, "invalid parity")?;
                check(invalid_base.ends_with("|f|{}"), &invalid_base)?;
                viewport.push((
                    mode.to_owned(),
                    J::obj(vec![
                        ("baseline", J::Obj(measure(&base, mode)?)),
                        ("candidate", J::Obj(measure(&new, mode)?)),
                    ]),
                ));
            }
        }
    }
    check(
        scoped(
            &tile_query(100_000),
            "full",
            "00000000-0000-0000-0000-000000000008",
        )?
        .is_empty(),
        "other tenant must be empty",
    )?;
    check(
        scoped(&tile_query(100_000), "full", "")?.is_empty(),
        "missing tenant must be empty",
    )?;
    // Restore the extension's original setting in this disposable database.
    psql("ALTER FUNCTION geometry_overlaps(geometry,geometry) NOT LEAKPROOF")?;
    let report = J::obj(vec![
        ("database", J::Str(database)),
        (
            "method",
            J::s("SQL only, five EXPLAIN ANALYZE executions per query, synthetic point data, 2 CPU/1GiB, simplified RLS; no HTTP/production claim"),
        ),
        ("tile", J::Obj(tile)),
        ("viewport", J::Obj(viewport)),
        (
            "checks",
            J::obj(vec![
                ("viewport_result_parity", J::Bool(true)),
                ("invalid_outside_bbox_fails_closed", J::Bool(true)),
                ("other_tenant_empty", J::Bool(true)),
                ("missing_tenant_empty", J::Bool(true)),
            ]),
        ),
    ]);
    Ok(pyjson::dumps_with(&report, pyjson::INDENT2))
}

// ---------------------------------------------------------------- qualification_gate

const SOAK_MISSING: &str = "A continuous 60-minute browser soak is missing";

/// A JSON int/float that is finite (`bool`, strings, NaN and infinities are rejected).
fn finite(value: &J) -> Option<f64> {
    match value {
        J::Int(_) | J::Float(_) => Some(as_f64(value)).filter(|v| v.is_finite()),
        _ => None,
    }
}

/// Fail-closed checks for browser lab samples; not release certification.
pub fn evaluate(report: &J, candidate: &str, require_soak: bool) -> Vec<String> {
    let mut failures: Vec<String> = Vec::new();
    if !crate::release::is_sha(candidate) {
        failures.push("Expected an exact 40-character candidate SHA".to_owned());
    }
    if report.as_object().is_none() {
        failures.push("Malformed browser report".to_owned());
        return failures;
    }
    if report.get("sha").and_then(J::as_str) != Some(candidate) {
        failures.push("Browser samples are not pinned to the expected candidate".to_owned());
    }
    if !matches!(report.get("failures"), Some(J::Arr(items)) if items.is_empty()) {
        failures.push("Browser workload contains failures or lacks a failure inventory".to_owned());
    }
    let Some(raw) = report.get("raw").filter(|r| r.as_object().is_some()) else {
        failures.push("Raw samples are missing".to_owned());
        return failures;
    };
    let metrics: [(&str, Option<u32>); 6] = [
        ("cold_shell_ms", None),
        ("cold_gis_ms", None),
        ("warm_shell_ms", Some(1000)),
        ("gis_to_cad_ms", Some(300)),
        ("cad_to_gis_ms", Some(300)),
        ("gis_to_3d_ms", Some(300)),
    ];
    for (metric, limit) in metrics {
        let values: Option<Vec<f64>> = raw
            .get(metric)
            .and_then(J::as_array)
            .filter(|items| items.len() >= 30)
            .and_then(|items| {
                items
                    .iter()
                    .map(|x| finite(x).filter(|v| *v >= 0.0))
                    .collect()
            });
        let Some(mut values) = values else {
            failures.push(format!(
                "{metric}: at least 30 finite independent/declared samples required"
            ));
            continue;
        };
        values.sort_by(f64::total_cmp);
        let index = (values.len() as f64 * 0.95).ceil() as usize - 1;
        let p95 = values[index];
        if let Some(limit) = limit {
            if p95 > f64::from(limit) {
                failures.push(format!("{metric}: p95 {p95:.3} ms exceeds {limit} ms"));
            }
        }
    }
    if require_soak {
        let Some(soak) = report.get("soak").filter(|s| s.as_object().is_some()) else {
            failures.push(SOAK_MISSING.to_owned());
            return failures;
        };
        let requested = soak.get("requested_seconds").and_then(finite);
        let elapsed = soak.get("elapsed_seconds").and_then(finite);
        let samples = soak
            .get("samples")
            .and_then(J::as_array)
            .filter(|s| s.len() >= 60);
        match (requested, elapsed, samples) {
            (Some(requested), Some(elapsed), Some(samples))
                if requested >= 3600.0 && elapsed >= 3600.0 =>
            {
                let times: Vec<Option<f64>> = samples
                    .iter()
                    .map(|s| s.get("elapsed_seconds").and_then(finite))
                    .collect();
                let broken = times.iter().any(|t| !matches!(t, Some(v) if *v >= 0.0)) || {
                    let t: Vec<f64> = times.iter().flatten().copied().collect();
                    let last = t[t.len() - 1];
                    t[0] > 30.0
                        || last < 3540.0
                        || last > elapsed
                        || t.windows(2)
                            .any(|w| !(w[1] - w[0] > 0.0 && w[1] - w[0] <= 90.0))
                };
                if broken {
                    failures.push("Soak sampling continuity is not proven".to_owned());
                }
            }
            _ => failures.push(SOAK_MISSING.to_owned()),
        }
    }
    failures
}

pub fn qualification_gate(rest: &[String]) -> i32 {
    // `args::Args::flag` is test-only, so the boolean is read from argv directly.
    let require_soak = rest.iter().any(|a| a == "--require-soak");
    let parsed = match args::parse(rest, &["candidate"], &["require-soak"]) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("error: {error}");
            return 2;
        }
    };
    let (Some(path), Ok(candidate)) = (parsed.positional.first(), parsed.req("candidate")) else {
        eprintln!("error: report and --candidate are required");
        return 2;
    };
    if parsed.positional.len() > 1 {
        eprintln!(
            "error: unrecognized arguments: {}",
            parsed.positional[1..].join(" ")
        );
        return 2;
    }
    let report = match std::fs::read_to_string(path)
        .map_err(|e| format!("{path}: {e}"))
        .and_then(|text| pyjson::parse(&text))
    {
        Ok(report) => report,
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };
    let failures = evaluate(&report, candidate, require_soak);
    let out = J::obj(vec![
        (
            "scope",
            J::s("browser lab timing only; no process/GPU/RUM or release approval"),
        ),
        ("candidate", J::s(candidate)),
        ("passed", J::Bool(failures.is_empty())),
        ("failures", strs(&failures)),
    ]);
    println!("{}", pyjson::dumps(&out));
    i32::from(!failures.is_empty())
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn floats(count: usize, value: i64) -> J {
        J::Arr((0..count).map(|_| J::i(value)).collect())
    }

    fn report() -> J {
        let raw: Vec<(&str, J)> = [
            "cold_shell_ms",
            "cold_gis_ms",
            "warm_shell_ms",
            "gis_to_cad_ms",
            "cad_to_gis_ms",
            "gis_to_3d_ms",
        ]
        .iter()
        .map(|key| (*key, floats(30, 100)))
        .collect();
        J::obj(vec![
            ("sha", J::s(SHA)),
            ("failures", J::Arr(vec![])),
            ("raw", J::obj(raw)),
        ])
    }

    fn set(node: &mut J, path: &[&str], value: J) {
        let J::Obj(entries) = node else {
            panic!("not an object")
        };
        if path.len() == 1 {
            match entries.iter_mut().find(|(k, _)| k == path[0]) {
                Some(slot) => slot.1 = value,
                None => entries.push((path[0].to_owned(), value)),
            }
            return;
        }
        let child = &mut entries
            .iter_mut()
            .find(|(k, _)| k == path[0])
            .expect("key")
            .1;
        set(child, &path[1..], value);
    }

    fn soak(requested: J, elapsed: J, times: Vec<i64>) -> J {
        J::obj(vec![
            ("requested_seconds", requested),
            ("elapsed_seconds", elapsed),
            (
                "samples",
                J::Arr(
                    times
                        .into_iter()
                        .map(|t| J::obj(vec![("elapsed_seconds", J::i(t))]))
                        .collect(),
                ),
            ),
        ])
    }

    #[test]
    fn lab_gate_requires_actual_raw_samples_and_expected_source() {
        assert!(evaluate(&report(), SHA, false).is_empty());
        let mut bad = report();
        set(&mut bad, &["sha"], J::s(&"b".repeat(40)));
        assert!(!evaluate(&bad, SHA, false).is_empty());
        let mut bad = report();
        set(&mut bad, &["raw", "cold_gis_ms"], floats(5, 100));
        assert!(evaluate(&bad, SHA, false)
            .iter()
            .any(|f| f.contains("cold_gis_ms")));
    }

    #[test]
    fn invalid_samples_cannot_be_a_pass() {
        for bad_value in [
            J::Null,
            J::Bool(true),
            J::i(-1),
            J::Float("NaN".to_owned()),
            J::Float("Infinity".to_owned()),
            J::s("100"),
        ] {
            let mut bad = report();
            let mut samples = vec![bad_value];
            samples.extend((1..30).map(|_| J::i(100)));
            set(&mut bad, &["raw", "warm_shell_ms"], J::Arr(samples));
            assert!(!evaluate(&bad, SHA, false).is_empty());
        }
    }

    #[test]
    fn reported_summary_cannot_hide_slow_raw_samples() {
        let mut bad = report();
        let mut samples: Vec<J> = (0..27).map(|_| J::i(100)).collect();
        samples.extend((0..3).map(|_| J::i(1500)));
        set(&mut bad, &["raw", "gis_to_cad_ms"], J::Arr(samples));
        assert!(evaluate(&bad, SHA, false)
            .iter()
            .any(|f| f.contains("exceeds")));
    }

    #[test]
    fn soak_needs_a_full_continuous_interval() {
        let mut value = report();
        assert!(!evaluate(&value, SHA, true).is_empty());
        let minutes: Vec<i64> = (0..60).map(|n| n * 60).collect();
        set(
            &mut value,
            &["soak"],
            soak(J::i(3600), J::i(3600), minutes.clone()),
        );
        assert!(evaluate(&value, SHA, true).is_empty());
        let mut broken = minutes;
        broken[59] = 100;
        set(&mut value, &["soak"], soak(J::i(3600), J::i(3600), broken));
        assert!(!evaluate(&value, SHA, true).is_empty());
    }

    #[test]
    fn soak_duplicate_timestamps_and_nonfinite_duration_do_not_prove_coverage() {
        let mut value = report();
        set(
            &mut value,
            &["soak"],
            soak(J::i(3600), J::i(3600), vec![3540; 60]),
        );
        assert!(!evaluate(&value, SHA, true).is_empty());
        let minutes: Vec<i64> = (0..60).map(|n| n * 60).collect();
        set(
            &mut value,
            &["soak"],
            soak(J::Float("NaN".to_owned()), J::i(3600), minutes),
        );
        assert!(!evaluate(&value, SHA, true).is_empty());
        assert!(!evaluate(&report(), "main", false).is_empty());
    }

    #[test]
    fn malformed_soak_is_a_reported_failure() {
        for bad_soak in [
            J::Null,
            J::Arr(vec![]),
            J::Arr(vec![J::i(1)]),
            J::s("invalid"),
            J::i(1),
            J::Bool(true),
        ] {
            let mut value = report();
            set(&mut value, &["soak"], bad_soak);
            assert!(evaluate(&value, SHA, true)
                .iter()
                .any(|f| f.contains("soak")));
        }
    }

    #[test]
    fn gate_cli_rejects_missing_arguments_with_usage_status() {
        assert_eq!(qualification_gate(&[]), 2);
        assert_eq!(qualification_gate(&["r.json".to_owned()]), 2);
    }
}
