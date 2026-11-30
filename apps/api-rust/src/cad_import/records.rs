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
    let mut out = Vec::new();
    for rec in records.chunk_by(|_, next| next.0 != 0) {
        if rec[0].0 != 0 {
            return Err(CadError::Compatibility);
        }
        let kind = rec[0].1;
        if matches!(kind, "SEQEND" | "VERTEX" | "ATTRIB" | "POLYLINE" | "INSERT") {
            return Err(CadError::Compatibility);
        }
        if num(rec, 67, 0.)? != 0.
            || first(rec, 410).is_some_and(|v| !v.eq_ignore_ascii_case("Model"))
        {
            return Err(CadError::Compatibility);
        }
        // 330 inside a reactor group is not a model-space owner.
        if rec.iter().any(|p| p.0 == 102 || p.0 >= 1000) {
            return Err(CadError::Compatibility);
        }
        let classes: Vec<_> = rec.iter().filter(|p| p.0 == 100).map(|p| p.1).collect();
        let expected: &[&str] = match kind {
            "POINT" => &["AcDbEntity", "AcDbPoint"],
            "LINE" => &["AcDbEntity", "AcDbLine"],
            "ARC" => &["AcDbEntity", "AcDbCircle", "AcDbArc"],
            "CIRCLE" => &["AcDbEntity", "AcDbCircle"],
            "LWPOLYLINE" => &["AcDbEntity", "AcDbPolyline"],
            "TEXT" | "MTEXT" | "HATCH" | "SPLINE" | "ELLIPSE" | "3DFACE" | "SOLID"
            | "DIMENSION" => &[],
            _ => return Err(CadError::Compatibility),
        };
        if classes.first() != Some(&"AcDbEntity") || (!expected.is_empty() && classes != expected) {
            return Err(CadError::Compatibility);
        }
        // Malformed or duplicate singleton fields require the reference decoder's
        // recovery rules. Vertex fields may repeat only for LWPOLYLINE.
        let mut seen = [false; 391];
        for &(code, _) in rec {
            if code == 100 || (kind == "LWPOLYLINE" && matches!(code, 10 | 20 | 40 | 41 | 42 | 91))
            {
                continue;
            }
            if let Some(flag) = seen.get_mut(usize::from(code)) {
                if *flag {
                    return Err(CadError::Compatibility);
                }
                *flag = true;
            }
        }
        if let Some(owner) = first(rec, 330) {
            if model_owner != Some(owner) {
                return Err(CadError::Compatibility);
            }
        }
        let handle = first(rec, 5).ok_or(CadError::Compatibility)?;
        if handle.is_empty()
            || handle.len() > 16
            || !handle.bytes().all(|c| c.is_ascii_hexdigit())
            || !handles.insert(handle.to_ascii_uppercase())
        {
            return Err(CadError::Compatibility);
        }
        if out.len() >= 10_000 {
            return Err(CadError::coded(
                "CAD_ENTITY_LIMIT",
                "DXF entity limit exceeded",
            ));
        }
        out.push(Entity {
            kind,
            handle,
            layer: first(rec, 8).unwrap_or("0"),
            tags: rec,
        });
    }
    Ok(Drawing {
        version,
        units,
        entities: out,
    })
}
