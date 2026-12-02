//! Native `tools/retention_dry_run.py` (`retention-dry-run <inventory.json> [--output F]`):
//! fail-closed retention plan from a read-only runtime inventory. It never deletes anything;
//! whatever is not explicitly `protect-*` is emitted for manual owner review only.
//!
//! Also hosts `sha256_hex`, shared with `qa_fixtures` (std only, so the crate needs no
//! hashing dependency).
//!
//! UNVERIFIED: not compiled or run.

use crate::args;
use ovg_pyjson::{dumps_with, parse, INDENT2_UTF8, J};
use std::path::Path;

const SECTIONS: [&str; 5] = [
    "worktrees",
    "containers",
    "images",
    "volumes",
    "opt_candidates",
];

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// Lower-case hex SHA-256 (`hashlib.sha256(data).hexdigest()`).
pub fn sha256_hex(data: &[u8]) -> String {
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in message.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (index, word) in block.chunks_exact(4).enumerate() {
            w[index] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for index in 16..64 {
            let s0 = w[index - 15].rotate_right(7)
                ^ w[index - 15].rotate_right(18)
                ^ (w[index - 15] >> 3);
            let s1 = w[index - 2].rotate_right(17)
                ^ w[index - 2].rotate_right(19)
                ^ (w[index - 2] >> 10);
            w[index] = w[index - 16]
                .wrapping_add(s0)
                .wrapping_add(w[index - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for index in 0..64 {
            let big1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choose = (e & f) ^ (!e & g);
            let temp1 = h
                .wrapping_add(big1)
                .wrapping_add(choose)
                .wrapping_add(K[index])
                .wrapping_add(w[index]);
            let big0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = big0.wrapping_add(majority);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, value) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(value);
        }
    }
    state.iter().map(|word| format!("{word:08x}")).collect()
}

/// `classify`: protected / manual-review split; nothing is ever auto-deleted.
pub fn classify(data: &J) -> Result<J, String> {
    if data.as_object().is_none() {
        return Err("inventory must be an object".to_owned());
    }
    let (mut protected, mut manual) = (Vec::new(), Vec::new());
    for section in SECTIONS {
        let rows = match data.get(section) {
            None => continue,
            Some(J::Arr(rows)) => rows,
            Some(_) => return Err(format!("{section} must be a list")),
        };
        for row in rows {
            let J::Obj(fields) = row else {
                return Err(format!("invalid {section} row"));
            };
            let mut item = vec![("section".to_owned(), J::s(section))];
            for (key, value) in fields.iter().filter(|(key, _)| key != "image_id") {
                match item.iter_mut().find(|(name, _)| name == key) {
                    Some((_, slot)) => *slot = value.clone(),
                    None => item.push((key.clone(), value.clone())),
                }
            }
            let is_protected = row
                .get("retention")
                .and_then(J::as_str)
                .is_some_and(|retention| retention.starts_with("protect-"));
            let target = if is_protected {
                &mut protected
            } else {
                &mut manual
            };
            target.push(J::Obj(item));
        }
    }
    Ok(J::obj(vec![
        ("schema", J::i(1)),
        ("mode", J::s("dry-run-only")),
        ("protected", J::Arr(protected)),
        ("manual_review", J::Arr(manual)),
        ("automatic_delete", J::Arr(Vec::new())),
        (
            "rules",
            J::Arr(
                [
                    "No automatic deletion is permitted.",
                    "Live/rollback images, active containers, volumes and active worktrees remain protected.",
                    "Manual-review entries require explicit owner approval and a fresh runtime inventory before any deletion.",
                    "Reclaimable Docker bytes are not evidence that an object is safe to delete.",
                ]
                .iter()
                .map(|rule| J::s(rule))
                .collect(),
            ),
        ),
    ]))
}

pub fn render_plan(raw: &[u8]) -> Result<String, String> {
    let text = std::str::from_utf8(raw).map_err(|error| error.to_string())?;
    let mut plan = classify(&parse(text)?)?;
    if let J::Obj(entries) = &mut plan {
        entries.push(("inventory_sha256".to_owned(), J::s(&sha256_hex(raw))));
    }
    Ok(dumps_with(&plan, INDENT2_UTF8) + "\n")
}

pub fn run(rest: &[String]) -> i32 {
    let parsed = match args::parse(rest, &["output"], &[]) {
        Ok(parsed) if parsed.positional.len() == 1 => parsed,
        Ok(_) => {
            eprintln!("error: expected exactly one inventory path");
            return 2;
        }
        Err(error) => {
            eprintln!("error: {error}");
            return 2;
        }
    };
    let outcome = std::fs::read(&parsed.positional[0])
        .map_err(|error| error.to_string())
        .and_then(|raw| render_plan(&raw));
    let text = match outcome {
        Ok(text) => text,
        Err(error) => {
            eprintln!("error: {error}");
            return 1;
        }
    };
    match parsed.opt("output") {
        Some(path) => match std::fs::write(Path::new(path), text) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("error: {error}");
                1
            }
        },
        None => {
            print!("{text}");
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(text: &str) -> J {
        classify(&parse(text).unwrap()).unwrap()
    }

    fn names(value: &J, key: &str) -> Vec<String> {
        let mut out: Vec<String> = value
            .get(key)
            .and_then(J::as_array)
            .unwrap()
            .iter()
            .map(|row| {
                ["worktree", "path", "section"]
                    .iter()
                    .find_map(|field| row.get(field).and_then(J::as_str))
                    .unwrap()
                    .to_owned()
            })
            .collect();
        out.sort();
        out
    }

    #[test]
    fn retention_plan_never_auto_deletes_and_protects_live_objects() {
        let p = plan(
            r#"{
              "worktrees":[{"worktree":"/opt/ovg-066-work","retention":"protect-active"},{"worktree":"/opt/old","retention":"review-owner-before-delete"}],
              "containers":[{"name":"/openvietgis-live-api-1","retention":"protect-live"}],
              "images":[{"ref":"openvietgis-live-api:latest","retention":"protect-live-or-rollback","image_id":"sha256:x"}],
              "volumes":[{"name":"openvietgis-live_pgdata","retention":"protect-live-data"}],
              "opt_candidates":[{"path":"/opt/stale","retention":"review-owner-before-delete"}]
            }"#,
        );
        assert_eq!(p.get("automatic_delete"), Some(&J::Arr(Vec::new())));
        let mut sections: Vec<String> = p
            .get("protected")
            .and_then(J::as_array)
            .unwrap()
            .iter()
            .map(|row| row.get("section").and_then(J::as_str).unwrap().to_owned())
            .collect();
        sections.sort();
        sections.dedup();
        assert_eq!(sections, ["containers", "images", "volumes", "worktrees"]);
        assert_eq!(names(&p, "manual_review"), ["/opt/old", "/opt/stale"]);
        assert!(p
            .get("protected")
            .and_then(J::as_array)
            .unwrap()
            .iter()
            .all(|row| row.get("image_id").is_none()));
    }

    #[test]
    fn unknown_or_missing_retention_is_manual_review() {
        let p = plan(
            r#"{"worktrees":[{"worktree":"/x"}],"containers":[],"images":[],"volumes":[],"opt_candidates":[]}"#,
        );
        assert_eq!(p.get("automatic_delete"), Some(&J::Arr(Vec::new())));
        let first = &p.get("manual_review").and_then(J::as_array).unwrap()[0];
        assert_eq!(first.get("worktree").and_then(J::as_str), Some("/x"));
    }

    #[test]
    fn malformed_inventories_are_rejected() {
        assert!(classify(&parse("[]").unwrap()).is_err());
        assert!(classify(&parse(r#"{"images":{}}"#).unwrap()).is_err());
        assert!(classify(&parse(r#"{"images":[1]}"#).unwrap()).is_err());
    }

    #[test]
    fn plan_ends_with_the_inventory_digest() {
        let text = render_plan(b"{}").unwrap();
        assert!(text.ends_with(&format!(
            "  \"inventory_sha256\": \"{}\"\n}}\n",
            sha256_hex(b"{}")
        )));
    }

    #[test]
    fn sha256_matches_published_vectors() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        // Two-block message (FIPS 180-2 example).
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }
}
