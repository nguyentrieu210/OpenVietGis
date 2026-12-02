//! Compare native E12 replay output against the pinned, independent Pillow capture.

use super::{json, png, PyStr, J};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Read as _;

const PROVENANCE: &str = include_str!("../../../../fixtures/064-e12/provider-replay-v1.json");
const IMAGE_KEY: &str = "image_png_base64";
const RESULTS_LIMIT: u64 = 2 * 1024 * 1024;

#[derive(Deserialize)]
struct Provenance {
    version: u32,
    source: Source,
    cases_sha256: String,
    reference_sha256: String,
    images: BTreeMap<String, ImageWitness>,
}

#[derive(Deserialize)]
struct Source {
    cases: usize,
}

#[derive(Deserialize, PartialEq, Eq)]
struct ImageWitness {
    mode: String,
    width: u32,
    height: u32,
    rgba_sha256: String,
}

#[derive(Default, Serialize)]
struct Group {
    cases: usize,
    reference_successes: usize,
    identical: usize,
    images: usize,
    calls: usize,
}

#[derive(Default, Serialize)]
struct Report {
    groups: BTreeMap<String, Group>,
    differences: BTreeMap<String, String>,
}

fn provenance() -> Provenance {
    let provenance: Provenance = serde_json::from_str(PROVENANCE).expect("pinned E12 provenance");
    assert_eq!(provenance.version, 1, "E12 provenance version");
    provenance
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn read_input(variable: &str, limit: u64) -> String {
    let path = std::env::var_os(variable).unwrap_or_else(|| panic!("set {variable}"));
    let file =
        std::fs::File::open(path).unwrap_or_else(|error| panic!("open {variable} input: {error}"));
    let mut contents = String::new();
    file.take(limit + 1)
        .read_to_string(&mut contents)
        .unwrap_or_else(|error| panic!("read {variable} input: {error}"));
    assert!(
        contents.len() as u64 <= limit,
        "{variable} input exceeds {limit} bytes"
    );
    contents
}

pub(super) fn read_cases() -> String {
    let cases = read_input("OVG_E12_CASES", 32 * 1024 * 1024);
    assert_eq!(
        digest(cases.as_bytes()),
        provenance().cases_sha256,
        "E12 case capture differs from the pinned fixture"
    );
    cases
}

fn image_witness(candidate: &J) -> Option<ImageWitness> {
    let base64 = candidate.str().filter(|text| !text.lone)?;
    let raw = base64::engine::general_purpose::STANDARD
        .decode(&base64.s)
        .ok()?;
    let (mode, width, height, rgba) = png::replay_image(&raw)?;
    Some(ImageWitness {
        mode: mode.to_owned(),
        width,
        height,
        rgba_sha256: digest(&rgba),
    })
}

fn object_fields(items: &[(PyStr, J)]) -> BTreeMap<(&str, bool), &J> {
    items
        .iter()
        .map(|(key, value)| ((key.s.as_str(), key.lone), value))
        .collect()
}

fn type_name(value: &J) -> &'static str {
    match value {
        J::Null => "NoneType",
        J::Bool(_) => "bool",
        J::Int(_) | J::BigInt(_) => "int",
        J::Float(_) => "float",
        J::Str(_) => "str",
        J::Arr(_) => "list",
        J::Obj(_) => "dict",
    }
}

fn first_difference(
    expected: &J,
    candidate: &J,
    path: &str,
    image: Option<&ImageWitness>,
) -> Option<String> {
    match (expected, candidate) {
        (J::Obj(left), J::Obj(right)) => {
            let left = object_fields(left);
            let right = object_fields(right);
            if !left.keys().eq(right.keys()) {
                return Some(format!("{path}: different keys"));
            }
            for ((key, lone), expected) in left {
                let field = format!("{path}.{key}");
                let candidate = right[&(key, lone)];
                if path == "entry.body" && key == IMAGE_KEY && !lone {
                    if !image
                        .is_some_and(|expected| image_witness(candidate).as_ref() == Some(expected))
                    {
                        return Some(format!("{field}: different decoded PNG mode, size or RGBA"));
                    }
                } else if let Some(difference) =
                    first_difference(expected, candidate, &field, image)
                {
                    return Some(difference);
                }
            }
            None
        }
        (J::Arr(left), J::Arr(right)) => {
            if left.len() != right.len() {
                return Some(format!(
                    "{path}: expected {} items, got {}",
                    left.len(),
                    right.len()
                ));
            }
            left.iter()
                .zip(right)
                .enumerate()
                .find_map(|(index, (expected, candidate))| {
                    first_difference(expected, candidate, &format!("{path}[{index}]"), image)
                })
        }
        (J::Float(left), J::Float(right)) => {
            (left.to_bits() != right.to_bits()).then(|| format!("{path}: different float value"))
        }
        (left, right) if type_name(left) != type_name(right) => Some(format!(
            "{path}: expected {}, got {}",
            type_name(left),
            type_name(right)
        )),
        (left, right) => (left != right).then(|| format!("{path}: different value")),
    }
}

fn compare(reference: &str, candidate: &str, provenance: &Provenance) -> Result<Report, String> {
    if digest(reference.as_bytes()) != provenance.reference_sha256 {
        return Err("E12 reference capture differs from the pinned fixture".to_owned());
    }
    let Some(J::Obj(reference)) = json::parse(reference) else {
        return Err("invalid E12 reference result object".to_owned());
    };
    let Some(J::Obj(candidate)) = json::parse(candidate) else {
        return Err("invalid E12 native result object".to_owned());
    };
    let reference = object_fields(&reference);
    let candidate = object_fields(&candidate);
    if reference.is_empty() || reference.len() != provenance.source.cases {
        return Err("E12 reference case count differs from provenance".to_owned());
    }
    if !reference.keys().eq(candidate.keys()) {
        return Err("E12 reference and native case sets differ".to_owned());
    }

    let mut report = Report::default();
    let mut witnessed_images = 0;
    for ((case, lone), expected) in reference {
        let (name, _) = case
            .split_once('/')
            .ok_or_else(|| format!("invalid E12 case name {case}"))?;
        let group = report.groups.entry(name.to_owned()).or_default();
        let image = provenance.images.get(case);
        let has_image = expected
            .get("body")
            .and_then(|body| body.get(IMAGE_KEY))
            .is_some();
        if has_image != image.is_some() {
            return Err(format!(
                "E12 Pillow witness disagrees with reference: {case}"
            ));
        }
        witnessed_images += usize::from(has_image);
        let Some(J::Arr(calls)) = expected.get("calls") else {
            return Err(format!("E12 reference case lacks call history: {case}"));
        };
        group.cases += 1;
        group.reference_successes += usize::from(expected.get("status") == Some(&J::Int(200)));
        group.calls += calls.len();
        let actual = candidate[&(case, lone)];
        if let Some(difference) = first_difference(expected, actual, "entry", image) {
            report.differences.insert(case.to_owned(), difference);
        } else {
            group.identical += 1;
            group.images += usize::from(has_image);
        }
    }
    if witnessed_images != provenance.images.len() {
        return Err("E12 provenance contains an image with no reference case".to_owned());
    }
    Ok(report)
}

pub(super) fn verify(candidate: &str) {
    assert!(
        candidate.len() as u64 <= RESULTS_LIMIT,
        "E12 native results exceed the replay limit"
    );
    let reference = read_input("OVG_E12_REFERENCE", RESULTS_LIMIT);
    let report =
        compare(&reference, candidate, &provenance()).unwrap_or_else(|error| panic!("{error}"));
    println!(
        "{}",
        serde_json::to_string_pretty(&report).expect("serializable E12 report")
    );
    assert!(
        report.differences.is_empty(),
        "{} E12 native cases differ from the pinned reference",
        report.differences.len()
    );
}

/// Exercise the comparator independently of replay with a saved native capture.
#[test]
#[ignore = "compare captured results: set OVG_E12_REFERENCE and OVG_E12_NATIVE"]
fn compare_captured_results() {
    verify(&read_input("OVG_E12_NATIVE", RESULTS_LIMIT));
}

#[test]
fn rejects_reordered_calls_type_changes_and_signed_zero() {
    let compare = |a, b| {
        first_difference(
            &json::parse(a).unwrap(),
            &json::parse(b).unwrap(),
            "entry",
            None,
        )
    };
    assert_eq!(
        compare(
            r#"{"calls":["first","second"]}"#,
            r#"{"calls":["second","first"]}"#
        )
        .as_deref(),
        Some("entry.calls[0]: different value")
    );
    assert_eq!(
        compare(r#"{"returned":1}"#, r#"{"returned":true}"#).as_deref(),
        Some("entry.returned: expected int, got bool")
    );
    assert_eq!(
        compare(r#"{"result":-0.0}"#, r#"{"result":0.0}"#).as_deref(),
        Some("entry.result: different float value")
    );
    assert_eq!(compare(r#"{"a":3.5e+0,"b":2}"#, r#"{"b":2,"a":3.5}"#), None);
}

#[test]
fn rejects_wrong_image_mode_pixels_and_dimensions() {
    use crate::cartography::renderer::{push_png_chunk, zlib};

    let rgba = [5, 11, 19, 255, 7, 13, 23, 255];
    let value = |png: &[u8]| {
        json::parse(
            &serde_json::json!({
                "body": {"image_png_base64": base64::engine::general_purpose::STANDARD.encode(
                    png
                )}
            })
            .to_string(),
        )
        .unwrap()
    };
    let expected = value(&png::encode_rgba(2, 1, &rgba));
    let expected_image = ImageWitness {
        mode: "RGBA".to_owned(),
        width: 2,
        height: 1,
        rgba_sha256: digest(&rgba),
    };
    let compare =
        |candidate: &J| first_difference(&expected, candidate, "entry", Some(&expected_image));
    assert_eq!(compare(&expected), None);
    let mut changed = rgba;
    changed[1] ^= 1;
    let mismatch = Some("entry.body.image_png_base64: different decoded PNG mode, size or RGBA");
    assert_eq!(
        compare(&value(&png::encode_rgba(2, 1, &changed))).as_deref(),
        mismatch
    );
    assert_eq!(
        compare(&value(&png::encode_rgba(1, 2, &rgba))).as_deref(),
        mismatch
    );

    let mut rgb = b"\x89PNG\r\n\x1a\n".to_vec();
    let ihdr = [0, 0, 0, 2, 0, 0, 0, 1, 8, 2, 0, 0, 0];
    push_png_chunk(&mut rgb, b"IHDR", &ihdr);
    push_png_chunk(&mut rgb, b"IDAT", &zlib(&[0, 5, 11, 19, 7, 13, 23]));
    push_png_chunk(&mut rgb, b"IEND", &[]);
    let witness = image_witness(value(&rgb).get("body").unwrap().get(IMAGE_KEY).unwrap()).unwrap();
    assert_eq!(witness.rgba_sha256, expected_image.rgba_sha256);
    assert_eq!(witness.mode, "RGB");
    assert_eq!(compare(&value(&rgb)).as_deref(), mismatch);
}
