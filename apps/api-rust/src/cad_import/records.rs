//! Read R2010+ text DXF group pairs in file order. Unresolved handles, compound
//! records and nonstandard layouts require the compatibility decoder.
use super::{CadError, Result};
use std::collections::HashSet;

pub(super) type Tags<'a> = [(u16, &'a str)];
pub(super) struct Entity<'a> {
    pub kind: &'a str,
    pub handle: &'a str,
    pub layer: &'a str,
    pub tags: &'a Tags<'a>,
}
pub(super) fn first<'a>(tags: &'a Tags<'a>, code: u16) -> Option<&'a str> {
    tags.iter().find(|p| p.0 == code).map(|p| p.1)
}
pub(super) fn num(tags: &Tags<'_>, code: u16, default: f64) -> Result<f64> {
    first(tags, code).map_or(Ok(default), |v| {
        v.trim().parse().map_err(|_| CadError::Compatibility)
    })
}
pub(super) struct Drawing<'a> {
    pub version: &'a str,
    pub units: i32,
    pub entities: Vec<Entity<'a>>,
}
pub(super) fn pairs(text: &str) -> Result<Vec<(u16, &str)>> {
    let mut lines = text.lines();
    let mut pairs = Vec::new();
    while let Some(code) = lines.next() {
        let value = lines.next().ok_or(CadError::Compatibility)?;
        pairs.push((
            code.trim().parse().map_err(|_| CadError::Compatibility)?,
            value,
        ));
        // Bound tag storage even for a file made entirely of single-byte fields.
        if pairs.len() > 2_000_000 {
            return Err(CadError::Compatibility);
        }
    }
    Ok(pairs)
}
pub(super) fn read<'a>(tags: &'a Tags<'a>) -> Result<Drawing<'a>> {
    let mut version = None;
    let mut units = 0;
    let mut model_owner = None;
    let mut paper_owner = None;
    let mut entities = None;
    let mut sections = HashSet::new();
    let mut i = 0;
    while i < tags.len() {
        if tags[i] == (0, "EOF") && i + 1 == tags.len() {
            break;
        }
        if tags[i] != (0, "SECTION") || tags.get(i + 1).map(|p| p.0) != Some(2) {
            return Err(CadError::Compatibility);
        }
        let section = tags[i + 1].1;
        if !sections.insert(section) {
            return Err(CadError::Compatibility);
        }
        let start = i + 2;
        let len = tags[start..]
            .iter()
            .position(|p| *p == (0, "ENDSEC"))
            .ok_or(CadError::Compatibility)?;
        let content = &tags[start..start + len];
        match section {
            "HEADER" => {
                for pair in content.windows(2) {
                    match (pair[0], pair[1]) {
                        ((9, "$ACADVER"), (1, v)) => version = Some(v),
                        ((9, "$INSUNITS"), (70, u)) => {
                            units = u.trim().parse().map_err(|_| CadError::Compatibility)?
                        }
                        _ => {}
                    }
                }
            }
            "TABLES" => {
                let mut records = content.chunk_by(|_, next| next.0 != 0);
                for rec in &mut records {
                    if rec[0] == (0, "BLOCK_RECORD")
                        && first(rec, 2).is_some_and(|n| n.eq_ignore_ascii_case("*Model_Space"))
                    {
                        if model_owner.is_some() {
                            return Err(CadError::Compatibility);
                        }
                        model_owner = first(rec, 5);
                    }
                    if rec[0] == (0, "BLOCK_RECORD")
                        && first(rec, 2).is_some_and(|n| n.eq_ignore_ascii_case("*Paper_Space"))
                    {
                        if paper_owner.is_some() {
                            return Err(CadError::Compatibility);
                        }
                        paper_owner = first(rec, 5);
                    }
                }
            }
            "ENTITIES" => entities = Some(content),
            _ => {}
        }
        i = start + len + 1;
    }
    if tags.get(i) != Some(&(0, "EOF")) {
        return Err(CadError::Compatibility);
    }
    let version = version.ok_or(CadError::Compatibility)?;
    let records = entities.ok_or(CadError::Compatibility)?;
    let mut handles = HashSet::new();
    let mut structure_error: Option<String> = None;
    let mut out = Vec::new();
    let recs: Vec<&Tags> = records.chunk_by(|_, next| next.0 != 0).collect();
    let mut k = 0;
    while k < recs.len() {
        let full = recs[k];
        let rec = &full[..entity_end(full)];
        k += 1;
        if rec[0].0 != 0 {
            return Err(CadError::Compatibility);
        }
        let kind = rec[0].1;
        // ezdxf's model space yields a compound owner once; its VERTEX/ATTRIB
        // records and the closing SEQEND are not separate entities (entity_linker
        // in ezdxf/entities/subentity.py). A VERTEX or SEQEND outside a compound
        // is an ordinary identity-only row; a standalone ATTRIB is not verified.
        let child = match kind {
            "POLYLINE" => Some("VERTEX"),
            "INSERT" if num(rec, 66, 0.)? != 0. => Some("ATTRIB"),
            "ATTRIB" => return Err(CadError::Compatibility),
            _ => None,
        };
        if let Some(child) = child {
            while recs.get(k).is_some_and(|r| r[0] == (0, child)) {
                claim_handle(&mut handles, recs[k])?;
                k += 1;
            }
            match recs.get(k) {
                Some(r) if r[0] == (0, "SEQEND") => {
                    claim_handle(&mut handles, r)?;
                    k += 1;
                }
                // UNVERIFIED (not run; ezdxf 1.4.5 probe): a compound still open at
                // ENDSEC is accepted without SEQEND.
                None => {}
                // Any other record makes the linker raise DXFStructureError; the
                // first one wins, and it is reported only if nothing else defers.
                Some(r) => {
                    structure_error.get_or_insert_with(|| {
                        format!(
                            "invalid DXF document: Expected DXF entity {} or SEQEND",
                            r[0].1
                        )
                    });
                }
            }
        }
        let plain = without_annotations(rec)?;
        // UNVERIFIED (not compiled/run): ezdxf's ENTITIES loader chooses the
        // layout by owner handle first and only then by the paper-space flag
        // (`67`); paper-space entities never appear in model-space iteration,
        // so they are claimed (handle uniqueness) and skipped. Behaviour of
        // ezdxf 1.4.5 confirmed with a Python probe, not with this Rust code.
        let owner = first(&plain, 330);
        let flag = num(&plain, 67, 0.)? != 0.;
        let paper = match owner {
            Some(o) if Some(o) == model_owner => false,
            Some(o) if Some(o) == paper_owner => true,
            _ => flag,
        };
        if paper {
            if !paper_tags_unambiguous(&plain) {
                return Err(CadError::Compatibility);
            }
            claim_handle(&mut handles, rec)?;
            continue;
        }
        if first(rec, 410).is_some_and(|v| !v.eq_ignore_ascii_case("Model")) {
            return Err(CadError::Compatibility);
        }
        let classes: Vec<_> = plain.iter().filter(|p| p.0 == 100).map(|p| p.1).collect();
        let expected: &[&str] = match kind {
            "POINT" => &["AcDbEntity", "AcDbPoint"],
            "LINE" => &["AcDbEntity", "AcDbLine"],
            "ARC" => &["AcDbEntity", "AcDbCircle", "AcDbArc"],
            "CIRCLE" => &["AcDbEntity", "AcDbCircle"],
            "LWPOLYLINE" => &["AcDbEntity", "AcDbPolyline"],
            // Reported by the reference as unsupported rows, never as geometry
            // (each verified by tests/rust-parity/e10_dxf_compat_oracle.py).
            "TEXT" | "MTEXT" | "HATCH" | "SPLINE" | "ELLIPSE" | "3DFACE" | "SOLID"
            | "DIMENSION" | "POLYLINE" | "INSERT" | "XLINE" | "RAY" | "TRACE" | "MESH"
            | "ATTDEF" | "VERTEX" | "SEQEND" => &[],
            // UNVERIFIED (not run): class chains as written by ezdxf 1.4.5; the
            // reference lists them as unsupported rows. Any other chain defers.
            "IMAGE" => &["AcDbEntity", "AcDbRasterImage"],
            "WIPEOUT" => &["AcDbEntity", "AcDbWipeout"],
            "LEADER" => &["AcDbEntity", "AcDbLeader"],
            "MLINE" => &["AcDbEntity", "AcDbMline"],
            _ => return Err(CadError::Compatibility),
        };
        if classes.first() != Some(&"AcDbEntity") || (!expected.is_empty() && classes != expected) {
            return Err(CadError::Compatibility);
        }
        // Malformed or duplicate singleton fields require the reference decoder's
        // recovery rules. Mapped geometry checks every field (vertex fields may
        // repeat only for LWPOLYLINE); unsupported rows report only handle,
        // layer, space and owner, so only those must be unambiguous.
        let identity_only = !matches!(kind, "POINT" | "LINE" | "ARC" | "CIRCLE" | "LWPOLYLINE");
        let mut seen = [false; 391];
        for &(code, _) in &plain {
            let checked = if identity_only {
                matches!(code, 5 | 8 | 67 | 330 | 410)
            } else {
                code != 100
                    && !(kind == "LWPOLYLINE" && matches!(code, 10 | 20 | 40 | 41 | 42 | 91))
            };
            if !checked {
                continue;
            }
            if let Some(flag) = seen.get_mut(usize::from(code)) {
                if *flag {
                    return Err(CadError::Compatibility);
                }
                *flag = true;
            }
        }
        if let Some(owner) = first(&plain, 330) {
            if model_owner != Some(owner) {
                return Err(CadError::Compatibility);
            }
        }
        let handle = claim_handle(&mut handles, rec)?;
        if out.len() >= 10_000 {
            return Err(CadError::coded(
                "CAD_ENTITY_LIMIT",
                "DXF entity limit exceeded",
            ));
        }
        out.push(Entity {
            kind,
            handle,
            layer: plain.iter().find(|p| p.0 == 8).map_or("0", |p| p.1),
            tags: rec,
        });
    }
    if let Some(message) = structure_error {
        return Err(CadError::Validation("INVALID_DXF", message));
    }
    Ok(Drawing {
        version,
        units,
        entities: out,
    })
}

/// A skipped paper-space entity must still be read exactly as ezdxf reads it:
/// handle first, owner (`330`) in the base class (before the first `100`), the
/// flag (`67`) in the `AcDbEntity` subclass, and none of them repeated.
fn paper_tags_unambiguous(plain: &[(u16, &str)]) -> bool {
    let at = |code: u16| plain.iter().position(|p| p.0 == code);
    let count = |code: u16| plain.iter().filter(|p| p.0 == code).count();
    let Some(marker) = at(100) else { return false };
    plain[marker].1 == "AcDbEntity"
        && count(5) == 1
        && [330, 67].iter().all(|&c| count(c) <= 1)
        && at(5).is_some_and(|h| h < marker)
        && at(330).is_none_or(|o| o < marker)
        && at(67).is_none_or(|f| f > marker)
}

/// A unique, well-formed hexadecimal handle (`5`), case-insensitively.
fn claim_handle<'a>(handles: &mut HashSet<String>, rec: &'a Tags<'a>) -> Result<&'a str> {
    let handle = first(rec, 5).ok_or(CadError::Compatibility)?;
    if handle.is_empty()
        || handle.len() > 16
        || !handle.bytes().all(|c| c.is_ascii_hexdigit())
        || !handles.insert(handle.to_ascii_uppercase())
    {
        return Err(CadError::Compatibility);
    }
    Ok(handle)
}

/// ezdxf's ExtendedTags ends the class data at the first XDATA marker (`1001`)
/// or embedded object marker (`101`, "Embedded Object"); everything after it
/// (including `100` subclass markers and geometry codes) belongs to XDATA or
/// the embedded object and is never read by the supported loaders
/// (ezdxf/lldxf/extendedtags.py, probed with ezdxf 1.4.5; UNVERIFIED in Rust).
fn entity_end(rec: &Tags<'_>) -> usize {
    rec.iter()
        .position(|&(code, value)| code == 1001 || (code == 101 && value == "Embedded Object"))
        .unwrap_or(rec.len())
}

/// Entity tags without `102 {NAME ... 102 }` application groups (reactor
/// and extension-dictionary pointers, never geometry or ownership). Unknown
/// group content or nesting stays with the reference decoder.
fn without_annotations<'a>(rec: &'a Tags<'a>) -> Result<Vec<(u16, &'a str)>> {
    let mut plain = Vec::with_capacity(rec.len());
    let mut group = false;
    for &(code, value) in rec {
        match (group, code) {
            (false, 102) if value.starts_with('{') && value.len() > 1 => group = true,
            (true, 102) if value == "}" => group = false,
            (true, 330 | 360) => {}
            (true, _) | (false, 101 | 102) => return Err(CadError::Compatibility),
            (false, _) => plain.push((code, value)),
        }
    }
    if group {
        return Err(CadError::Compatibility);
    }
    Ok(plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal R2010 drawing whose model space block record has handle 1F.
    fn drawing(entities: &str) -> String {
        let mut text = String::from(
            "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n0\nENDSEC\n\
             0\nSECTION\n2\nTABLES\n0\nBLOCK_RECORD\n5\n1F\n2\n*Model_Space\n\
             0\nBLOCK_RECORD\n5\n1B\n2\n*Paper_Space\n0\nENDSEC\n\
             0\nSECTION\n2\nENTITIES\n",
        );
        text.push_str(entities);
        text.push_str("0\nENDSEC\n0\nEOF\n");
        text
    }

    fn kinds(entities: &str) -> Result<Vec<(String, String)>> {
        let text = drawing(entities);
        let tags = pairs(&text)?;
        let doc = read(&tags)?;
        Ok(doc
            .entities
            .iter()
            .map(|e| (e.kind.to_owned(), e.layer.to_owned()))
            .collect())
    }

    const LINE: &str = "0\nLINE\n5\nA1\n330\n1F\n100\nAcDbEntity\n8\nL\n100\nAcDbLine\n\
                        10\n0\n20\n0\n11\n1\n21\n1\n";

    #[test]
    fn compound_owners_collapse_and_annotations_are_skipped() {
        let poly = "0\nPOLYLINE\n5\nB1\n100\nAcDbEntity\n8\nP\n100\nAcDb2dPolyline\n66\n1\n\
                    0\nVERTEX\n5\nB2\n100\nAcDbEntity\n8\nP\n10\n0\n20\n0\n\
                    0\nVERTEX\n5\nB3\n100\nAcDbEntity\n8\nP\n10\n1\n20\n0\n\
                    0\nSEQEND\n5\nB4\n100\nAcDbEntity\n8\nP\n";
        let insert =
            "0\nINSERT\n5\nC1\n100\nAcDbEntity\n8\nI\n100\nAcDbBlockReference\n66\n1\n2\nB\n\
                      0\nATTRIB\n5\nC2\n100\nAcDbEntity\n8\nI\n\
                      0\nSEQEND\n5\nC3\n100\nAcDbEntity\n8\nI\n";
        // Reactor 330 is not an owner; XDATA trails the entity.
        let annotated = "0\nLINE\n5\nD1\n102\n{ACAD_REACTORS\n330\nFF\n102\n}\n\
                         102\n{ACAD_XDICTIONARY\n360\nFE\n102\n}\n330\n1F\n\
                         100\nAcDbEntity\n8\nA\n100\nAcDbLine\n10\n0\n20\n0\n11\n1\n21\n1\n\
                         1001\nAPP\n1010\n5\n1020\n6\n1030\n0\n";
        let all = format!("{LINE}{poly}{insert}{annotated}");
        let got = kinds(&all).unwrap();
        let expected = [
            ("LINE", "L"),
            ("POLYLINE", "P"),
            ("INSERT", "I"),
            ("LINE", "A"),
        ];
        assert_eq!(
            got,
            expected.map(|(k, l)| (k.to_owned(), l.to_owned())).to_vec()
        );
    }

    /// UNVERIFIED (not run). Expected values come from ezdxf 1.4.5 probes:
    /// owner handle wins over the `67` flag, unowned/unknown-owner entities
    /// follow the flag, and paper-space entities are not in model space.
    #[test]
    fn paper_space_entities_are_skipped_like_ezdxf_modelspace() {
        let line = |handle: &str, owner: &str, flag: &str| {
            format!(
                "0\nLINE\n5\n{handle}\n{owner}100\nAcDbEntity\n{flag}8\nL{handle}\n\
                 100\nAcDbLine\n10\n0\n20\n0\n11\n1\n21\n1\n"
            )
        };
        let viewport = "0\nVIEWPORT\n5\nV1\n330\n1B\n100\nAcDbEntity\n67\n1\n410\nLayout1\n8\n0\n\
                        100\nAcDbViewport\n10\n0\n20\n0\n";
        let all = format!(
            "{}{}{}{}{}{}{viewport}",
            line("A1", "", ""),
            line("A2", "330\n1B\n", "67\n1\n410\nLayout1\n"),
            line("A3", "330\n1F\n", "67\n1\n"),
            line("A4", "330\n1B\n", ""),
            line("A5", "", "67\n1\n"),
            line("A6", "", ""),
        );
        let layers: Vec<_> = kinds(&all).unwrap().into_iter().map(|e| e.1).collect();
        assert_eq!(layers, ["LA1", "LA3", "LA6"]);
        // Ambiguous or misplaced owner/flag tags stay with the reference decoder.
        for bad in [
            line("B1", "330\n1B\n330\n1B\n", ""),
            line("B1", "330\n1B\n", "67\n1\n67\n1\n"),
            // Owner after the subclass marker is not read by ezdxf as the owner.
            "0\nLINE\n5\nB1\n100\nAcDbEntity\n330\n1B\n8\n0\n100\nAcDbLine\n10\n0\n20\n0\n11\n1\n21\n1\n"
                .to_owned(),
            // A skipped entity still must not reuse a live handle.
            format!("{}{}", line("B1", "", ""), line("B1", "330\n1B\n", "")),
        ] {
            assert!(matches!(kinds(&bad), Err(CadError::Compatibility)), "{bad}");
        }
    }

    /// UNVERIFIED (not run). Annotation kinds with the class chain ezdxf writes
    /// are unsupported rows (repeated vertex codes allowed); other chains defer.
    #[test]
    fn annotation_kinds_with_known_class_chains_are_unsupported_rows() {
        let rec = |kind: &str, chain: &str| {
            format!(
                "0\n{kind}\n5\nF1\n330\n1F\n100\nAcDbEntity\n8\nN\n{chain}14\n0\n24\n0\n14\n1\n24\n1\n"
            )
        };
        let ok = format!(
            "{}{}{}{}",
            rec("IMAGE", "100\nAcDbRasterImage\n"),
            rec("WIPEOUT", "100\nAcDbWipeout\n").replace("F1", "F2"),
            rec("LEADER", "100\nAcDbLeader\n").replace("F1", "F3"),
            rec("MLINE", "100\nAcDbMline\n").replace("F1", "F4"),
        );
        let got = kinds(&ok).unwrap();
        assert_eq!(
            got.iter().map(|e| e.0.as_str()).collect::<Vec<_>>(),
            ["IMAGE", "WIPEOUT", "LEADER", "MLINE"]
        );
        for bad in [
            rec("IMAGE", "100\nAcDbSomethingElse\n"),
            rec("LEADER", ""),
            rec("MLINE", "100\nAcDbMline\n100\nAcDbExtra\n"),
        ] {
            assert!(matches!(kinds(&bad), Err(CadError::Compatibility)), "{bad}");
        }
    }

    /// UNVERIFIED (not run). Expected values come from ezdxf 1.4.5 probes:
    /// orphan VERTEX/SEQEND are ordinary rows, a compound open at ENDSEC is
    /// accepted, and a wrong child record raises the linker's structure error.
    #[test]
    fn orphan_and_unterminated_sub_records_follow_ezdxf_linker() {
        let orphans = "0\nVERTEX\n5\nE1\n330\n1F\n100\nAcDbEntity\n8\nV\n10\n1\n20\n2\n\
                       0\nSEQEND\n5\nE2\n330\n1F\n100\nAcDbEntity\n8\nS\n";
        let open_polyline = "0\nPOLYLINE\n5\nE3\n100\nAcDbEntity\n8\nP\n66\n1\n\
                             0\nVERTEX\n5\nE4\n100\nAcDbEntity\n8\nP\n10\n1\n20\n2\n";
        let open_insert = "0\nINSERT\n5\nE5\n100\nAcDbEntity\n8\nI\n66\n1\n";
        let got = kinds(&format!("{orphans}{open_polyline}")).unwrap();
        assert_eq!(
            got.iter().map(|e| e.0.as_str()).collect::<Vec<_>>(),
            ["VERTEX", "SEQEND", "POLYLINE"]
        );
        assert_eq!(kinds(open_insert).unwrap().len(), 1);
        let wrong = format!("{open_polyline}{LINE}");
        match kinds(&wrong) {
            Err(CadError::Validation(code, message)) => {
                assert_eq!(code, "INVALID_DXF");
                assert_eq!(
                    message,
                    "invalid DXF document: Expected DXF entity LINE or SEQEND"
                );
            }
            other => panic!("{other:?}"),
        }
    }

    /// UNVERIFIED (not run). ezdxf 1.4.5 probe: tags after the first XDATA or
    /// embedded object marker are not class data, so the entity keeps only the
    /// tags before it (a LINE whose AcDbLine subclass follows XDATA has no
    /// geometry of its own).
    #[test]
    fn tags_after_xdata_or_embedded_object_are_not_entity_data() {
        let after_xdata = "0\nLINE\n5\nE1\n330\n1F\n100\nAcDbEntity\n8\nX\n1001\nAPP\n1000\nv\n\
                           100\nAcDbLine\n10\n5\n20\n6\n11\n7\n21\n8\n";
        let after_embedded = "0\nLINE\n5\nE2\n330\n1F\n100\nAcDbEntity\n8\nY\n100\nAcDbLine\n\
                              10\n0\n20\n0\n11\n1\n21\n1\n101\nEmbedded Object\n70\n1\n";
        let text = drawing(&format!("{after_xdata}{after_embedded}"));
        let tags = pairs(&text).unwrap();
        let doc = read(&tags).unwrap();
        assert_eq!(doc.entities.len(), 2);
        assert!(first(doc.entities[0].tags, 10).is_none());
        assert_eq!(first(doc.entities[0].tags, 8), Some("X"));
        assert_eq!(first(doc.entities[1].tags, 11), Some("1"));
        assert!(first(doc.entities[1].tags, 70).is_none());
    }

    #[test]
    fn malformed_structures_stay_with_the_reference_decoder() {
        let cases = [
            // Orphan ATTRIB is not verified against the reference.
            "0\nATTRIB\n5\nE1\n100\nAcDbEntity\n8\n0\n",
            // Duplicate handle inside a compound entity.
            "0\nPOLYLINE\n5\nE1\n100\nAcDbEntity\n8\n0\n0\nVERTEX\n5\nE1\n100\nAcDbEntity\n8\n0\n\
             0\nSEQEND\n5\nE3\n100\nAcDbEntity\n8\n0\n",
            // Unknown content inside a group; nested and unclosed groups.
            "0\nLINE\n5\nE1\n102\n{X\n10\n0\n102\n}\n100\nAcDbEntity\n8\n0\n100\nAcDbLine\n10\n0\n20\n0\n11\n1\n21\n1\n",
            "0\nLINE\n5\nE1\n102\n{X\n102\n{Y\n102\n}\n102\n}\n100\nAcDbEntity\n8\n0\n100\nAcDbLine\n10\n0\n20\n0\n11\n1\n21\n1\n",
            "0\nLINE\n5\nE1\n102\n{X\n330\n1\n100\nAcDbEntity\n8\n0\n100\nAcDbLine\n10\n0\n20\n0\n11\n1\n21\n1\n",
            "0\nLINE\n5\nE1\n101\nEmbedded Object\n100\nAcDbEntity\n8\n0\n100\nAcDbLine\n10\n0\n20\n0\n11\n1\n21\n1\n",
            // Ambiguous identity on an unsupported row; owner outside model space.
            "0\nTEXT\n5\nE1\n100\nAcDbEntity\n8\nA\n8\nB\n",
            "0\nLINE\n5\nE1\n330\n2A\n100\nAcDbEntity\n8\n0\n100\nAcDbLine\n10\n0\n20\n0\n11\n1\n21\n1\n",
            // Kind not verified against the reference.
            "0\nIMAGE\n5\nE1\n100\nAcDbEntity\n8\n0\n",
        ];
        for case in cases {
            assert!(
                matches!(kinds(case), Err(CadError::Compatibility)),
                "{case}"
            );
        }
    }
}
