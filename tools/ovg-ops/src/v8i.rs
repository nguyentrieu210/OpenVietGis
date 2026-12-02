//! Native `integrations/microstation-v8i-bridge/bridge_contract.py` plus the `validate` and
//! `diff` commands of its `bridge.py`: the portable, read-only V8i exchange contract (no DGN
//! parsing, server writes or implicit CRS transforms). `probe`/`scan` stay Python (pywin32
//! COM), so the Python contract stays too; `bridge.py` delegates here only when
//! `OVG_OPS_BIN` is set.
//!
//! Digests are SHA-256 over `json.dumps(sort_keys=True, separators=(",", ":"),
//! ensure_ascii=False)` of the normalised snapshot or element; ovg-pyjson reproduces the
//! CPython float text. Exit codes: 0, or 2 for usage, read and contract errors.
//!
//! UNVERIFIED: not compiled or run.

use crate::consolidation::sha256_hex;
use ovg_pyjson::{dumps_with, parse_cpython, Format, J};
use std::collections::{BTreeMap, BTreeSet};
use std::{fs, io};

const SCHEMA_VERSION: &str = "ovg.v8i.snapshot.v1";
const MAX_ELEMENTS: usize = 5000;
const MAX_PROPERTIES: usize = 64;
const MAX_BYTES: u64 = 4 * 1024 * 1024;
// Field lists are kept sorted: error messages print them in this order.
const SNAPSHOT_FIELDS: [&str; 6] = [
    "drawing_id",
    "elements",
    "model_id",
    "schema_version",
    "source_crs",
    "unsupported_count",
];
const ELEMENT_FIELDS: [&str; 3] = ["element_id", "geometry", "properties"];
const GEOMETRY_FIELDS: [&str; 2] = ["coordinates", "type"];
const CANONICAL: Format = Format {
    indent: false,
    ascii: false,
    sort_keys: true,
};
const REPORT: Format = Format {
    indent: true,
    ascii: false,
    sort_keys: true,
};

/// A `ContractError` message.
type Check<T> = Result<T, String>;

fn field<'a>(value: &'a J, name: &str) -> &'a J {
    value.get(name).unwrap_or(&J::Null)
}

fn require_fields<'a>(
    value: &'a J,
    label: &str,
    allowed: &[&str],
    required: &[&str],
) -> Check<&'a J> {
    let fits = value.keys().is_some_and(|keys| {
        keys.iter().all(|key| allowed.contains(key)) && required.iter().all(|r| keys.contains(r))
    });
    if fits {
        Ok(value)
    } else {
        Err(format!(
            "{label}: invalid/missing fields (allowed: {})",
            allowed.join(", ")
        ))
    }
}

/// `^[A-Za-z0-9_.:-]{1,128}$`
fn is_identifier(text: &str) -> bool {
    (1..=128).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
}

fn identifier<'a>(value: &'a J, label: &str) -> Check<&'a str> {
    value
        .as_str()
        .filter(|text| is_identifier(text))
        .ok_or_else(|| format!("{label}: expected 1-128 ASCII letters, digits or _ . : -"))
}

/// `^EPSG:[1-9][0-9]{2,5}$`
fn is_crs(text: &str) -> bool {
    text.strip_prefix("EPSG:").is_some_and(|code| {
        (3..=6).contains(&code.len())
            && !code.starts_with('0')
            && code.bytes().all(|b| b.is_ascii_digit())
    })
}

fn number(value: &J, label: &str) -> Check<()> {
    let parsed = match value {
        J::Int(text) | J::Float(text) => text.parse::<f64>().ok().filter(|n| n.is_finite()),
        _ => None,
    };
    match parsed {
        None => Err(format!("{label}: expected finite number")),
        Some(n) if n.abs() > 1e10 => Err(format!("{label}: coordinate exceeds safety bound")),
        Some(_) => Ok(()),
    }
}

fn position(value: &J, label: &str) -> Check<()> {
    match value.as_array().map(Vec::as_slice) {
        Some([x, y]) => {
            number(x, &format!("{label}.x"))?;
            number(y, &format!("{label}.y"))
        }
        _ => Err(format!("{label}: expected 2D coordinate [x, y]")),
    }
}

fn line<'a>(value: &'a J, label: &str, minimum: usize) -> Check<&'a [J]> {
    let points = value
        .as_array()
        .filter(|points| (minimum..=50000).contains(&points.len()))
        .ok_or_else(|| format!("{label}: expected {minimum}..50000 positions"))?;
    for (index, point) in points.iter().enumerate() {
        position(point, &format!("{label}[{index}]"))?;
    }
    Ok(points)
}

#[derive(Clone, Copy)]
enum Num {
    Int(i128),
    Float(f64),
}

impl Num {
    fn float(self) -> f64 {
        match self {
            Num::Int(n) => n as f64,
            Num::Float(n) => n,
        }
    }
}

/// Coordinate `axis` of a position that already passed [`position`] (so |value| <= 1e10).
fn coordinate(point: &J, axis: usize) -> Num {
    match point.as_array().and_then(|pair| pair.get(axis)) {
        Some(J::Int(text)) => Num::Int(text.parse().unwrap_or(0)),
        Some(J::Float(text)) => Num::Float(text.parse().unwrap_or(f64::NAN)),
        _ => Num::Float(f64::NAN),
    }
}

fn product(a: Num, b: Num) -> Num {
    match (a, b) {
        (Num::Int(x), Num::Int(y)) => Num::Int(x * y),
        _ => Num::Float(a.float() * b.float()),
    }
}

/// Shoelace sum as CPython >= 3.12 `sum()` computes it: exact while every term is an int,
/// Neumaier-compensated once a float appears. A naive f64 sum flips near-degenerate rings.
fn twice_area(ring: &[J]) -> f64 {
    let mut exact = 0i128;
    let mut float: Option<(f64, f64)> = None;
    for pair in ring.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        let left = product(coordinate(a, 0), coordinate(b, 1));
        let right = product(coordinate(b, 0), coordinate(a, 1));
        let term = match (left, right) {
            (Num::Int(x), Num::Int(y)) => Num::Int(x - y),
            _ => Num::Float(left.float() - right.float()),
        };
        match (&mut float, term) {
            (None, Num::Int(t)) => exact += t,
            (None, Num::Float(t)) => float = Some((exact as f64 + t, 0.0)),
            (Some((sum, _)), Num::Int(t)) => *sum += t as f64,
            (Some((sum, carry)), Num::Float(t)) => {
                let next = *sum + t;
                *carry += if sum.abs() >= t.abs() {
                    (*sum - next) + t
                } else {
                    (t - next) + *sum
                };
                *sum = next;
            }
        }
    }
    match float {
        None => exact as f64,
        Some((sum, carry)) if carry != 0.0 && carry.is_finite() => sum + carry,
        Some((sum, _)) => sum,
    }
}

fn polygon(value: &J, label: &str) -> Check<()> {
    let rings = value
        .as_array()
        .filter(|rings| (1..=100).contains(&rings.len()))
        .ok_or_else(|| format!("{label}: expected 1..100 linear rings"))?;
    for (index, ring) in rings.iter().enumerate() {
        let label = format!("{label}[{index}]");
        let vertices = line(ring, &label, 4)?;
        let (first, last) = (&vertices[0], &vertices[vertices.len() - 1]);
        // Python list equality: `1 == 1.0`.
        if (0..2).any(|axis| coordinate(first, axis).float() != coordinate(last, axis).float()) {
            return Err(format!("{label}: ring is not closed"));
        }
        let area = twice_area(vertices);
        if !area.is_finite() || area.abs() < 1e-10 {
            return Err(format!("{label}: zero/invalid area"));
        }
    }
    Ok(())
}

fn geometry(raw: &J) -> Check<J> {
    let geom = require_fields(raw, "geometry", &GEOMETRY_FIELDS, &GEOMETRY_FIELDS)?;
    let (kind, coordinates) = (field(geom, "type"), field(geom, "coordinates"));
    let label = "geometry.coordinates";
    match kind.as_str() {
        Some("Point") => position(coordinates, label)?,
        Some("LineString") => {
            line(coordinates, label, 2)?;
        }
        Some("Polygon") => polygon(coordinates, label)?,
        _ => {
            return Err(
                "geometry.type: only Point, LineString, Polygon are supported in v1".to_owned(),
            )
        }
    }
    Ok(J::obj(vec![
        ("type", kind.clone()),
        ("coordinates", coordinates.clone()),
    ]))
}

fn properties(raw: Option<&J>, at: &str) -> Check<J> {
    let Some(raw) = raw else {
        return Ok(J::Obj(vec![]));
    };
    let entries = raw
        .as_object()
        .filter(|entries| entries.len() <= MAX_PROPERTIES)
        .ok_or_else(|| {
            format!("{at}.properties: expected map of at most {MAX_PROPERTIES} fields")
        })?;
    for (key, value) in entries {
        if !is_identifier(key) {
            return Err(format!("{at}.properties: invalid field identifier"));
        }
        let problem = match value {
            J::Arr(_) | J::Obj(_) => "scalar required",
            J::Str(text) if text.chars().count() > 4096 => "string too long",
            J::Float(text) if !text.parse::<f64>().is_ok_and(f64::is_finite) => "non-finite value",
            _ => continue,
        };
        return Err(format!("{at}.properties.{key}: {problem}"));
    }
    Ok(raw.clone())
}

/// Validate a source-CRS-native envelope and return its canonical normalised form.
fn validate_snapshot(raw: &J) -> Check<J> {
    let snap = require_fields(raw, "snapshot", &SNAPSHOT_FIELDS, &SNAPSHOT_FIELDS)?;
    if field(snap, "schema_version").as_str() != Some(SCHEMA_VERSION) {
        return Err("schema_version: unsupported bridge contract".to_owned());
    }
    let drawing_id = identifier(field(snap, "drawing_id"), "drawing_id")?;
    let model_id = identifier(field(snap, "model_id"), "model_id")?;
    let source_crs = field(snap, "source_crs")
        .as_str()
        .filter(|text| is_crs(text))
        .ok_or("source_crs: explicit EPSG code required; never guess VN-2000 zone")?;
    let unsupported = field(snap, "unsupported_count")
        .as_i64()
        .filter(|n| (0..=10_000_000).contains(n))
        .ok_or("unsupported_count: expected nonnegative integer")?;
    let raw_elements = field(snap, "elements")
        .as_array()
        .filter(|elements| elements.len() <= MAX_ELEMENTS)
        .ok_or_else(|| format!("elements: expected array of at most {MAX_ELEMENTS} entities"))?;
    // Keyed by element_id: rejects duplicates and yields the canonical order.
    let mut elements: BTreeMap<&str, J> = BTreeMap::new();
    for (index, entry) in raw_elements.iter().enumerate() {
        let at = format!("elements[{index}]");
        let element = require_fields(entry, &at, &ELEMENT_FIELDS, &ELEMENT_FIELDS[..2])?;
        let id = identifier(field(element, "element_id"), &format!("{at}.element_id"))?;
        if elements.contains_key(id) {
            return Err(format!("{at}: duplicate element_id {id}"));
        }
        let props = properties(element.get("properties"), &at)?;
        let normalized = J::obj(vec![
            ("element_id", J::s(id)),
            ("geometry", geometry(field(element, "geometry"))?),
            ("properties", props),
        ]);
        elements.insert(id, normalized);
    }
    Ok(J::obj(vec![
        ("schema_version", J::s(SCHEMA_VERSION)),
        ("drawing_id", J::s(drawing_id)),
        ("model_id", J::s(model_id)),
        ("source_crs", J::s(source_crs)),
        ("unsupported_count", J::i(unsupported)),
        ("elements", J::Arr(elements.into_values().collect())),
    ]))
}

/// Digest of an already normalised value; insertion order cannot change it.
fn digest(normalized: &J) -> String {
    sha256_hex(dumps_with(normalized, CANONICAL).as_bytes())
}

fn element_digests(snapshot: &J) -> BTreeMap<&str, String> {
    field(snapshot, "elements")
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| Some((field(e, "element_id").as_str()?, digest(e))))
        .collect()
}

/// Preview only: missing elements are delete candidates, never automatic deletes.
fn diff_snapshots(previous: &J, current: &J) -> Check<J> {
    let before = validate_snapshot(previous)?;
    let after = validate_snapshot(current)?;
    for key in ["drawing_id", "model_id", "source_crs"] {
        if field(&before, key) != field(&after, key) {
            return Err(format!("diff refused: {key} changed"));
        }
    }
    if field(&before, "unsupported_count").truthy() || field(&after, "unsupported_count").truthy() {
        return Err(
            "diff refused: unsupported CAD entities prevent complete-source comparison".to_owned(),
        );
    }
    let (old, new) = (element_digests(&before), element_digests(&after));
    let ids: BTreeSet<&str> = old.keys().chain(new.keys()).copied().collect();
    let optional = |digest: Option<&String>| digest.map_or(J::Null, |d| J::s(d));
    let changes = ids
        .into_iter()
        .map(|id| {
            let (b, a) = (old.get(id), new.get(id));
            let operation = match (b, a) {
                (Some(_), None) => "delete_candidate",
                (Some(b), Some(a)) if b == a => "unchanged",
                _ => "upsert",
            };
            J::obj(vec![
                ("operation", J::s(operation)),
                ("element_id", J::s(id)),
                ("before_digest", optional(b)),
                ("after_digest", optional(a)),
            ])
        })
        .collect();
    Ok(J::obj(vec![
        ("schema_version", J::s("ovg.v8i.delta.v1")),
        ("drawing_id", field(&before, "drawing_id").clone()),
        ("model_id", field(&before, "model_id").clone()),
        ("source_crs", field(&before, "source_crs").clone()),
        ("before_revision", J::s(&digest(&before))),
        ("after_revision", J::s(&digest(&after))),
        ("applied", J::Bool(false)),
        ("changes", J::Arr(changes)),
    ]))
}

fn validate_report(raw: &J) -> Check<J> {
    let snapshot = validate_snapshot(raw)?;
    let count = field(&snapshot, "elements").as_array().map_or(0, Vec::len);
    Ok(J::obj(vec![
        ("status", J::s("validated")),
        ("revision_digest", J::s(&digest(&snapshot))),
        ("source_crs", field(&snapshot, "source_crs").clone()),
        ("element_count", J::i(count as i64)),
        (
            "unsupported_count",
            field(&snapshot, "unsupported_count").clone(),
        ),
        ("cadastral_completeness_verified", J::Bool(false)),
        ("uploaded", J::Bool(false)),
    ]))
}

/// `ERROR: ...` text. Read failures name only the Python exception type: never raw DGN
/// data or full local paths.
fn contract_error(message: String) -> String {
    format!("ContractError: {message}")
}

fn unreadable(kind: &str) -> String {
    format!("{kind}: cannot read snapshot")
}

fn os_error(error: io::Error) -> String {
    unreadable(match error.kind() {
        io::ErrorKind::NotFound => "FileNotFoundError",
        io::ErrorKind::PermissionDenied => "PermissionError",
        io::ErrorKind::IsADirectory => "IsADirectoryError",
        io::ErrorKind::NotADirectory => "NotADirectoryError",
        _ => "OSError",
    })
}

fn read_snapshot(path: &str) -> Result<J, String> {
    if fs::metadata(path).map_err(os_error)?.len() > MAX_BYTES {
        return Err(contract_error(
            "snapshot exceeds 4 MiB local preview limit".to_owned(),
        ));
    }
    let bytes = fs::read(path).map_err(os_error)?;
    let text = String::from_utf8(bytes).map_err(|_| unreadable("UnicodeDecodeError"))?;
    parse_cpython(&text).map_err(|error| {
        // CPython decodes a lone surrogate and then fails to UTF-8 encode it for the digest.
        unreadable(if error.starts_with("Lone surrogate") {
            "UnicodeEncodeError"
        } else {
            "JSONDecodeError"
        })
    })
}

pub fn run(rest: &[String]) -> i32 {
    let argv: Vec<&str> = rest.iter().map(String::as_str).collect();
    let outcome = match argv.as_slice() {
        ["validate", snapshot] => {
            read_snapshot(snapshot).and_then(|s| validate_report(&s).map_err(contract_error))
        }
        ["diff", previous, current] => read_snapshot(previous).and_then(|p| {
            let c = read_snapshot(current)?;
            diff_snapshots(&p, &c).map_err(contract_error)
        }),
        _ => {
            eprintln!("usage: ovg-ops v8i-bridge validate SNAPSHOT | diff PREVIOUS CURRENT");
            return 2;
        }
    };
    match outcome {
        Ok(report) => {
            println!("{}", dumps_with(&report, REPORT));
            0
        }
        Err(error) => {
            eprintln!("ERROR: {error}");
            2
        }
    }
}
