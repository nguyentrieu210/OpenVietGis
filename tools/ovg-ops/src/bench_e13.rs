//! Native `tools/benchmark/rust-platform/e13_bench.py` (`bench-e13`) and `e13_parity.py`
//! (`bench-e13-parity`).
//!
//! `bench-e13` pairs two validation workers over the same preparsed payloads. The Rust
//! worker is the `e13_validate` example of `ovg-sync`. The Python reference worker no
//! longer exists in the tree (its source is pinned at git ref
//! `backup/085-before-python-retirement-20261202`), so the baseline row is produced only
//! when `OVG_E13_BASELINE_WORKER` names a command speaking the same protocol (payload JSON
//! on stdin, `{"samples_ns", "errors", "peak_rss_kib"}` on stdout).
//!
//! `bench-e13-parity` rebuilds the deterministic R013 intent fixtures. The reference is now
//! `ovg_sync::field::validate_offline_ops`; to keep the Python-derived expectations as the
//! oracle, every case already pinned in `fixtures/rust-platform/e13-fixtures.json` must
//! produce the same verdict or the run fails without rewriting the file (delete the file to
//! re-baseline on purpose).
//!
//! shortcut: the worker command is split on whitespace (no quoting); upgrade if a worker
//! path with spaces is ever needed.
//!
//! UNVERIFIED: not compiled or run.

use crate::args;
use crate::fsutil::repo_root;
use ovg_pyjson::{self as pyjson, J};
use ovg_sync::field::{offline_core_feature_id, validate_offline_ops};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use uuid::Uuid;

fn uuid_int(value: u128) -> String {
    Uuid::from_u128(value).to_string()
}

/// `json.dumps(value)` for a payload only a Rust/Python JSON parser reads back.
fn payload_text(value: &J) -> String {
    pyjson::dumps_with(value, pyjson::COMPACT_SORTED)
}

fn root_from(args_root: Option<&str>) -> Result<PathBuf, String> {
    repo_root(args_root)
}

// ----------------------------------------------------------------- bench-e13

fn percentile(sorted: &[i64], p: f64) -> i64 {
    let rank = (sorted.len() as f64 * p).ceil() as usize;
    sorted[rank.saturating_sub(1).min(sorted.len() - 1)]
}

fn run_worker(command: &[String], payload: &str) -> Result<J, String> {
    let (program, arguments) = command.split_first().ok_or("empty worker command")?;
    let mut child = Command::new(program)
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("{program}: {error}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        // A worker that exits early leaves a broken pipe; its exit status reports why.
        let _ = stdin.write_all(payload.as_bytes());
    }
    let output = child
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "worker {program} failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    pyjson::parse(&String::from_utf8_lossy(&output.stdout))
}

fn bench(root: &Path) -> Result<(), String> {
    let fixture_path = root.join("fixtures/rust-platform/e13-fixtures.json");
    let fixture = pyjson::parse(
        &std::fs::read_to_string(&fixture_path)
            .map_err(|error| format!("{}: {error}", fixture_path.display()))?,
    )?;
    let snapshot = fixture
        .get("snapshot")
        .ok_or("fixture has no snapshot")?
        .clone();
    let props = fixture
        .get("cases")
        .and_then(J::as_array)
        .and_then(|cases| cases.first())
        .and_then(|case| case.get("ops"))
        .and_then(J::as_array)
        .and_then(|ops| ops.first())
        .and_then(|op| op.get("properties"))
        .ok_or("fixture case 0 has no operation properties")?
        .clone();

    let rust_worker = std::env::var("OVG_E13_RUST_WORKER").unwrap_or_else(|_| {
        root.join("target/debug/examples/e13_validate")
            .to_string_lossy()
            .into_owned()
    });
    let mut engines: Vec<(&str, Vec<String>)> = Vec::new();
    let baseline = std::env::var("OVG_E13_BASELINE_WORKER")
        .ok()
        .filter(|text| !text.trim().is_empty());
    if let Some(text) = &baseline {
        engines.push((
            "python",
            text.split_whitespace().map(str::to_owned).collect(),
        ));
    }
    engines.push(("rust-dev", vec![rust_worker]));

    let mut results: Vec<J> = Vec::new();
    for n in [1usize, 100, 1000, 2000] {
        let ops: Vec<J> = (0..n)
            .map(|i| {
                J::obj(vec![
                    ("op_type", J::s("create")),
                    ("feature_id", J::Str(format!("capture-{i}"))),
                    ("properties", props.clone()),
                    ("client_operation_id", J::Str(uuid_int(i as u128 + 100))),
                    (
                        "geometry",
                        J::obj(vec![
                            ("type", J::s("Point")),
                            (
                                "coordinates",
                                J::Arr(vec![J::Float("105.5".into()), J::Float("20.5".into())]),
                            ),
                        ]),
                    ),
                ])
            })
            .collect();
        let payload = payload_text(&J::obj(vec![
            ("snapshot", snapshot.clone()),
            ("ops", J::Arr(ops)),
            ("runs", J::i(101)),
        ]));
        for (engine, command) in &engines {
            let row = run_worker(command, &payload)?;
            let samples: Vec<i64> = row
                .get("samples_ns")
                .and_then(J::as_array)
                .ok_or("worker output has no samples_ns")?
                .iter()
                .map(|value| value.as_i64().ok_or("non-integer sample"))
                .collect::<Result<_, _>>()?;
            if samples.len() < 2 {
                return Err("worker returned fewer than two samples".to_owned());
            }
            let mut warm = samples[1..].to_vec();
            warm.sort_unstable();
            let (p50, p95, p99) = (
                percentile(&warm, 0.50),
                percentile(&warm, 0.95),
                percentile(&warm, 0.99),
            );
            let errors = row.get("errors").cloned().unwrap_or(J::i(0));
            let mut entries = row
                .as_object()
                .cloned()
                .ok_or("worker output is not an object")?;
            for (key, value) in [
                ("engine", J::s(engine)),
                ("operations", J::i(n as i64)),
                ("cold_first_ns", J::i(samples[0])),
                ("warm_p50_ns", J::i(p50)),
                ("warm_p95_ns", J::i(p95)),
                ("warm_p99_ns", J::i(p99)),
            ] {
                match entries.iter_mut().find(|(name, _)| name == key) {
                    Some(slot) => slot.1 = value,
                    None => entries.push((key.to_owned(), value)),
                }
            }
            println!("{engine} {n} {p50} {p95} {p99} {}", pyjson::dumps(&errors));
            if errors.truthy() {
                return Err("invalid benchmark fixture".to_owned());
            }
            results.push(J::Obj(entries));
        }
    }
    let out = J::obj(vec![
        (
            "method",
            J::s("101 validation calls; first cold, 100 warm; JSON decode excluded, process RSS includes runtime; Rust dev profile; shared VPS; not HTTP or DB"),
        ),
        (
            "python",
            J::s(if baseline.is_some() {
                "baseline worker from OVG_E13_BASELINE_WORKER"
            } else {
                "not run (Python reference retired; see backup/085-before-python-retirement-20261202)"
            }),
        ),
        ("rows", J::Arr(results)),
    ]);
    let output = root.join("dist/benchmarks/e13-benchmark.json");
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("{}: {error}", parent.display()))?;
    }
    std::fs::write(&output, format!("{}\n", pyjson::dumps(&out)))
        .map_err(|error| format!("{}: {error}", output.display()))
}

pub fn run(rest: &[String]) -> i32 {
    let parsed = match args::parse(rest, &["root"], &[]) {
        Ok(parsed) if parsed.positional.is_empty() => parsed,
        Ok(_) | Err(_) => {
            eprintln!("usage: ovg-ops bench-e13 [--root DIR]");
            return 2;
        }
    };
    match root_from(parsed.opt("root")).and_then(|root| bench(&root)) {
        Ok(()) => 0,
        Err(message) => {
            eprintln!("{message}");
            1
        }
    }
}

// ----------------------------------------------------------- bench-e13-parity

/// `{**base, **overrides}`: replaced keys keep their position, new keys are appended.
fn merge(base: &J, overrides: Vec<(&str, J)>) -> J {
    let mut entries = base.as_object().cloned().unwrap_or_default();
    for (key, value) in overrides {
        match entries.iter_mut().find(|(name, _)| name == key) {
            Some(slot) => slot.1 = value,
            None => entries.push((key.to_owned(), value)),
        }
    }
    J::Obj(entries)
}

fn point(coordinates: Vec<J>) -> J {
    J::obj(vec![
        ("type", J::s("Point")),
        ("coordinates", J::Arr(coordinates)),
    ])
}

fn float(text: &str) -> J {
    J::Float(text.to_owned())
}

struct Fixture {
    snapshot: J,
    cases: Vec<(String, Vec<J>)>,
    scope: Vec<Uuid>,
}

fn build_cases() -> Fixture {
    let scope: Vec<Uuid> = (1u128..=6).map(Uuid::from_u128).collect();
    let fields: Vec<J> = [
        ("v", "decimal", false),
        ("i", "integer", false),
        ("b", "boolean", false),
        ("t", "timestamp", false),
        ("s", "text", true),
    ]
    .iter()
    .map(|(key, kind, nullable)| {
        J::obj(vec![
            ("field_id", J::s(key)),
            ("name", J::s(key)),
            ("type", J::s(kind)),
            ("nullable", J::Bool(*nullable)),
        ])
    })
    .collect();
    let snapshot = J::obj(vec![
        ("organization_id", J::Str(scope[1].to_string())),
        ("project_id", J::Str(scope[2].to_string())),
        ("source_id", J::Str(scope[4].to_string())),
        ("schema_revision", J::Str("a".repeat(64))),
        ("geometry_family", J::s("Point")),
        (
            "aoi_bbox",
            J::obj(vec![
                ("min_x", J::i(105)),
                ("min_y", J::i(20)),
                ("max_x", J::i(106)),
                ("max_y", J::i(21)),
            ]),
        ),
        ("fields", J::Arr(fields)),
        (
            "features",
            J::Arr(vec![J::obj(vec![("feature_id", J::s("p1"))])]),
        ),
    ]);
    let p = J::obj(vec![
        ("v", J::s("123456789.123456789")),
        ("i", J::i(42)),
        ("b", J::Bool(true)),
        ("t", J::s("2026-11-21T00:00:00.123000Z")),
        ("s", J::Null),
    ]);
    let u = J::obj(vec![
        ("op_type", J::s("update")),
        ("feature_id", J::s("p1")),
        ("properties", p.clone()),
        ("client_operation_id", J::Str(uuid_int(8))),
    ]);
    let c = J::obj(vec![
        ("op_type", J::s("create")),
        ("feature_id", J::s("p2")),
        ("properties", p.clone()),
        ("client_operation_id", J::Str(uuid_int(9))),
        ("geometry", point(vec![float("105.5"), float("20.5")])),
    ]);
    let uuid_of = |op: &J| op.get("client_operation_id").cloned().unwrap_or(J::Null);
    let without_id = J::Obj(
        u.as_object()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|(key, _)| key != "client_operation_id")
            .collect(),
    );
    let mut cases: Vec<(String, Vec<J>)> = vec![
        ("valid-update-create".into(), vec![u.clone(), c.clone()]),
        ("legacy".into(), vec![without_id]),
        (
            "edge-point".into(),
            vec![merge(
                &c,
                vec![("geometry", point(vec![J::i(105), J::i(21)]))],
            )],
        ),
        (
            "missing-scope".into(),
            vec![merge(&u, vec![("feature_id", J::s("other"))])],
        ),
        (
            "geometry-update".into(),
            vec![merge(
                &u,
                vec![("geometry", c.get("geometry").cloned().unwrap_or(J::Null))],
            )],
        ),
        (
            "outside-aoi".into(),
            vec![merge(
                &c,
                vec![("geometry", point(vec![J::i(107), J::i(20)]))],
            )],
        ),
        (
            "boolean-coordinate".into(),
            vec![merge(
                &c,
                vec![("geometry", point(vec![J::Bool(true), J::i(20)]))],
            )],
        ),
        (
            "unsupported-delete".into(),
            vec![merge(&u, vec![("op_type", J::s("delete"))])],
        ),
        ("duplicate-feature".into(), vec![u.clone(), u.clone()]),
        (
            "duplicate-op-id".into(),
            vec![
                u.clone(),
                merge(&c, vec![("client_operation_id", uuid_of(&u))]),
            ],
        ),
        (
            "nil-id".into(),
            vec![merge(
                &u,
                vec![("client_operation_id", J::Str(uuid_int(0)))],
            )],
        ),
        (
            "invalid-feature-id".into(),
            vec![merge(&c, vec![("feature_id", J::s("bad/id"))])],
        ),
        (
            "unknown-key".into(),
            vec![merge(&u, vec![("injected", J::Bool(true))])],
        ),
        ("empty".into(), vec![]),
        (
            "missing-field".into(),
            vec![merge(
                &u,
                vec![("properties", J::obj(vec![("v", J::s("1"))]))],
            )],
        ),
    ];
    let variants: Vec<(&str, Vec<J>)> = vec![
        (
            "v",
            vec![
                J::s("12.50"),
                float("12.5"),
                J::s("-0"),
                J::s("0.1234567890123456789"),
                J::Null,
            ],
        ),
        ("i", vec![J::Bool(true), J::i(2147483648), float("1.0")]),
        ("b", vec![J::i(1), J::s("true")]),
        (
            "t",
            vec![
                J::s("2026-11-21T00:00:00.123Z"),
                J::s("2026-11-21T00:00:60Z"),
            ],
        ),
        ("s", vec![J::s("bad\u{0}text"), J::Str("x".repeat(4097))]),
    ];
    for (key, values) in variants {
        for (index, value) in values.into_iter().enumerate() {
            cases.push((
                format!("invalid-{key}-{index}"),
                vec![merge(
                    &u,
                    vec![("properties", merge(&p, vec![(key, value)]))],
                )],
            ));
        }
    }
    Fixture {
        snapshot,
        cases,
        scope,
    }
}

fn to_value(value: &J) -> Result<serde_json::Value, String> {
    serde_json::from_str(&payload_text(value)).map_err(|error| error.to_string())
}

fn verdict(snapshot: &serde_json::Value, ops: &[J]) -> Result<String, String> {
    let values: Vec<serde_json::Value> = ops.iter().map(to_value).collect::<Result<_, _>>()?;
    Ok(match validate_offline_ops(snapshot, &values) {
        Ok(()) => "OK".to_owned(),
        Err(error) => error.code().to_owned(),
    })
}

fn parity(root: &Path) -> Result<(), String> {
    let fixture = build_cases();
    let snapshot = to_value(&fixture.snapshot)?;
    let target = root.join("fixtures/rust-platform/e13-fixtures.json");
    let pinned = match std::fs::read_to_string(&target) {
        Ok(text) => Some(pyjson::parse(&text)?),
        Err(_) => None,
    };
    let mut cases: Vec<J> = Vec::new();
    let mut expected_set: Vec<String> = Vec::new();
    for (name, ops) in &fixture.cases {
        let expected = verdict(&snapshot, ops)?;
        let pinned_verdict = pinned
            .as_ref()
            .and_then(|file| file.get("cases"))
            .and_then(J::as_array)
            .and_then(|list| {
                list.iter()
                    .find(|case| case.get("id").and_then(J::as_str) == Some(name))
            })
            .and_then(|case| case.get("expected"))
            .and_then(J::as_str);
        if let Some(old) = pinned_verdict {
            if old != expected {
                return Err(format!(
                    "case {name}: pinned oracle verdict {old} differs from native {expected}; \
                     refusing to rewrite {} (delete it to re-baseline deliberately)",
                    target.display()
                ));
            }
        }
        if !expected_set.contains(&expected) {
            expected_set.push(expected.clone());
        }
        cases.push(J::obj(vec![
            ("id", J::s(name)),
            ("ops", J::Arr(ops.clone())),
            ("expected", J::Str(expected)),
        ]));
    }
    let scope: [Uuid; 6] = fixture
        .scope
        .clone()
        .try_into()
        .map_err(|_| "scope must hold six UUIDs".to_owned())?;
    let data = J::obj(vec![
        ("snapshot", fixture.snapshot.clone()),
        ("cases", J::Arr(cases.clone())),
        (
            "scope",
            J::Arr(
                fixture
                    .scope
                    .iter()
                    .map(|id| J::Str(id.to_string()))
                    .collect(),
            ),
        ),
        ("core_id", J::Str(offline_core_feature_id(scope))),
    ]);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("{}: {error}", parent.display()))?;
    }
    std::fs::write(
        &target,
        format!("{}\n", pyjson::dumps_with(&data, pyjson::INDENT2_UTF8)),
    )
    .map_err(|error| format!("{}: {error}", target.display()))?;
    expected_set.sort();
    let listed: Vec<String> = expected_set
        .iter()
        .map(|code| format!("'{code}'"))
        .collect();
    println!("{} reference cases [{}]", cases.len(), listed.join(", "));
    Ok(())
}

pub fn run_parity(rest: &[String]) -> i32 {
    let parsed = match args::parse(rest, &["root"], &[]) {
        Ok(parsed) if parsed.positional.is_empty() => parsed,
        Ok(_) | Err(_) => {
            eprintln!("usage: ovg-ops bench-e13-parity [--root DIR]");
            return 2;
        }
    };
    match root_from(parsed.opt("root")).and_then(|root| parity(&root)) {
        Ok(()) => 0,
        Err(message) => {
            eprintln!("{message}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    #[test]
    fn percentile_matches_the_python_index_rule() {
        let warm: Vec<i64> = (1..=100).collect();
        assert_eq!(percentile(&warm, 0.50), 50);
        assert_eq!(percentile(&warm, 0.95), 95);
        assert_eq!(percentile(&warm, 0.99), 99);
    }

    #[test]
    fn merge_keeps_position_and_appends_new_keys() {
        let base = J::obj(vec![("a", J::i(1)), ("b", J::i(2))]);
        let merged = merge(&base, vec![("a", J::i(9)), ("c", J::i(3))]);
        assert_eq!(merged.keys().unwrap(), vec!["a", "b", "c"]);
        assert_eq!(merged.get("a").unwrap().as_i64(), Some(9));
    }

    #[test]
    fn generated_cases_match_the_pinned_python_oracle() {
        let fixture = build_cases();
        let snapshot = to_value(&fixture.snapshot).unwrap();
        let text = std::fs::read_to_string(repo().join("fixtures/rust-platform/e13-fixtures.json"))
            .unwrap();
        let pinned = pyjson::parse(&text).unwrap();
        let list = pinned.get("cases").and_then(J::as_array).unwrap();
        assert_eq!(list.len(), fixture.cases.len());
        for ((name, ops), case) in fixture.cases.iter().zip(list) {
            assert_eq!(case.get("id").and_then(J::as_str), Some(name.as_str()));
            assert_eq!(
                case.get("expected").and_then(J::as_str),
                Some(verdict(&snapshot, ops).unwrap().as_str()),
                "{name}"
            );
            assert!(
                pyjson::same(&J::Arr(ops.clone()), case.get("ops").unwrap()),
                "{name}"
            );
        }
    }
}
