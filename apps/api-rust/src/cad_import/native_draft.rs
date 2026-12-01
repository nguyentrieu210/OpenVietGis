//! Conservative byte-preserving native XY DXF rewrite. Reuse the qualified
//! decoder/mapping; change only existing coordinate-value spans. Unresolved
//! layout/vertex-count profiles retain their explicit compatibility adapter.
use super::{delta, placement, records, CadError};
use crate::{
    connectors::transfer_worker::WorkerError,
    transfers::codec::{py_float, Geom},
};
use ovg_core::cad_placement::{Placement, Point};
use serde_json::Value;
use std::collections::BTreeMap;

const LIMIT: usize = 25 * 1024 * 1024;
type Result<T> = std::result::Result<T, WorkerError>;
struct Patch {
    start: usize,
    end: usize,
    value: String,
}

fn patch(text: &str, raw: &str, value: f64) -> Result<Patch> {
    if !value.is_finite() {
        return Err(delta::invalid("Native coordinate is not finite"));
    }
    let start = (raw.as_ptr() as usize)
        .checked_sub(text.as_ptr() as usize)
        .ok_or_else(|| delta::invalid("Invalid native coordinate span"))?;
    let end = start
        .checked_add(raw.len())
        .filter(|&n| n <= text.len())
        .ok_or_else(|| delta::invalid("Invalid native coordinate span"))?;
    if text.get(start..end) != Some(raw) {
        return Err(delta::invalid("Invalid native coordinate span"));
    }
    Ok(Patch {
        start,
        end,
        value: py_float(value),
    })
}

fn span_pair(
    text: &str,
    tags: &records::Tags<'_>,
    codes: [u16; 2],
    point: Point,
    scale: f64,
    patches: &mut Vec<Patch>,
) -> Result<bool> {
    for (code, value) in codes.into_iter().zip(point) {
        let Some(raw) = records::first(tags, code) else {
            return Ok(false);
        };
        patches.push(patch(text, raw, value / scale)?);
    }
    Ok(true)
}

fn plan_entity(
    text: &str,
    ent: &records::Entity<'_>,
    old: &Geom,
    local: &Geom,
    scale: f64,
    patches: &mut Vec<Patch>,
) -> Result<bool> {
    if old.family() != local.family() {
        return Err(delta::invalid(
            "Geometry family change requires mapping review",
        ));
    }
    match (ent.kind, local) {
        ("POINT", Geom::Point(p)) => span_pair(text, ent.tags, [10, 20], *p, scale, patches),
        ("LINE", Geom::Line(p)) => {
            if p.len() != 2 || p[0] == p[1] {
                return Err(delta::invalid(
                    "Native LINE requires two distinct endpoints",
                ));
            }
            Ok(span_pair(text, ent.tags, [10, 20], p[0], scale, patches)?
                && span_pair(text, ent.tags, [11, 21], p[1], scale, patches)?)
        }
        ("LWPOLYLINE", Geom::Line(_) | Geom::Polygon(_)) => {
            // Per-vertex identifiers or extra coordinate semantics are not
            // silently reassigned; use the retained compatibility path.
            if ent.tags.iter().any(|p| p.0 == 91) {
                return Ok(false);
            }
            let xs: Vec<_> = ent.tags.iter().filter(|p| p.0 == 10).map(|p| p.1).collect();
            let ys: Vec<_> = ent.tags.iter().filter(|p| p.0 == 20).map(|p| p.1).collect();
            if xs.len() != ys.len() || xs.len() < 2 {
                return Ok(false);
            }
            let points = match local {
                Geom::Line(points) => points.as_slice(),
                Geom::Polygon(rings) => {
                    if rings.len() != 1 {
                        return Err(delta::invalid(
                            "Polygon holes cannot be represented by native simple polyline",
                        ));
                    }
                    let points = &rings[0];
                    if points.len() < 4 {
                        return Err(delta::invalid("Degenerate native polygon"));
                    }
                    let explicit = records::num(ent.tags, 70, 0.)
                        .map_err(|_| delta::invalid("Invalid native polyline flags"))?
                        as i32
                        & 1
                        != 0;
                    let repeated = xs.first().and_then(|v| v.trim().parse::<f64>().ok())
                        == xs.last().and_then(|v| v.trim().parse::<f64>().ok())
                        && ys.first().and_then(|v| v.trim().parse::<f64>().ok())
                            == ys.last().and_then(|v| v.trim().parse::<f64>().ok());
                    if explicit && !repeated {
                        &points[..points.len() - 1]
                    } else {
                        points.as_slice()
                    }
                }
                _ => unreachable!(),
            };
            // The initial native profile preserves vertex cardinality and
            // every non-coordinate group exactly. No partial rewrite.
            if points.len() != xs.len() {
                return Ok(false);
            }
            for ((x, y), p) in xs.into_iter().zip(ys).zip(points) {
                patches.push(patch(text, x, p[0] / scale)?);
                patches.push(patch(text, y, p[1] / scale)?);
            }
            Ok(true)
        }
        _ => Err(delta::invalid("Unsupported native entity")),
    }
}

fn geometry(raw: &Value) -> Result<Geom> {
    serde_json::from_value(raw.clone()).map_err(|_| delta::invalid("Invalid native geometry"))
}
fn by_id(features: &[Value]) -> Result<BTreeMap<String, Geom>> {
    let mut result = BTreeMap::new();
    for f in features {
        let id = f["feature_id"]
            .as_str()
            .ok_or_else(|| delta::invalid("Invalid GIS feature identity"))?;
        if result
            .insert(id.to_owned(), geometry(&f["geometry"])?)
            .is_some()
        {
            return Err(delta::invalid(
                "GIS feature additions/deletions require separate review",
            ));
        }
    }
    Ok(result)
}

pub(super) fn rewrite(
    original: &[u8],
    mapping: &Value,
    features: &[Value],
    local: &[Value],
    fitted: &Placement,
) -> Result<Option<(Vec<u8>, Vec<String>)>> {
    let unit = placement::unit(fitted.unit());
    let Some(base) = delta::index(original, unit)? else {
        return Ok(None);
    };
    let links = delta::linked(&base, mapping)?;
    let projected = by_id(features)?;
    let local = by_id(local)?;
    if links.len() != features.len()
        || links
            .values()
            .any(|id| !projected.contains_key(id) || !local.contains_key(id))
    {
        return Err(delta::invalid(
            "GIS feature additions/deletions require separate review",
        ));
    }
    let text = match std::str::from_utf8(original) {
        Ok(v) => v,
        Err(_) => return Ok(None),
    };
    let tags = match records::pairs(text) {
        Ok(v) => v,
        Err(CadError::Compatibility) => return Ok(None),
        Err(CadError::Validation(code, msg)) => return Err(WorkerError::coded(code, &msg)),
    };
    let drawing = match records::read(&tags) {
        Ok(v) => v,
        Err(CadError::Compatibility) => return Ok(None),
        Err(CadError::Validation(code, msg)) => return Err(WorkerError::coded(code, &msg)),
    };
    let entities: BTreeMap<_, _> = drawing
        .entities
        .iter()
        .map(|e| (e.handle.to_ascii_uppercase(), e))
        .collect();
    let mut patches = Vec::new();
    let mut changed = Vec::new();
    for (handle, id) in &links {
        let before = &base[handle].shape;
        let desired = &local[id];
        if before.family() != desired.family() {
            return Err(delta::invalid(
                "Geometry family change requires mapping review",
            ));
        }
        if matches!(desired,Geom::Polygon(rings) if rings.len()!=1) {
            return Err(delta::invalid(
                "Polygon holes cannot be represented by native simple polyline",
            ));
        }
        let old_projected = placement::transform(before.clone(), |p| {
            fitted.web_point(p).map_err(placement::georef)
        })?;
        if old_projected == projected[id] {
            continue;
        }
        if changed.len() >= 1000 {
            return Err(delta::invalid("Native delta exceeds 1000 updates"));
        }
        let entity = entities
            .get(handle)
            .ok_or_else(|| delta::invalid("Missing native handle"))?;
        if !plan_entity(
            text,
            entity,
            before,
            desired,
            fitted.unit().metres(),
            &mut patches,
        )? {
            return Ok(None);
        }
        changed.push(handle.clone());
    }
    if changed.is_empty() {
        return Ok(Some((original.to_vec(), changed)));
    }
    patches.sort_by_key(|p| p.start);
    let mut bytes = Vec::with_capacity(original.len());
    let mut cursor = 0;
    for p in patches {
        if p.start < cursor || p.end > original.len() {
            return Err(delta::invalid("Overlapping native coordinate spans"));
        }
        let extra = (p.start - cursor).saturating_add(p.value.len());
        if bytes.len().saturating_add(extra) > LIMIT {
            return Err(delta::invalid("Native proposal exceeds byte limit"));
        }
        bytes.extend_from_slice(&original[cursor..p.start]);
        bytes.extend_from_slice(p.value.as_bytes());
        cursor = p.end;
    }
    if bytes.len().saturating_add(original.len() - cursor) > LIMIT {
        return Err(delta::invalid("Native proposal exceeds byte limit"));
    }
    bytes.extend_from_slice(&original[cursor..]);
    let after = delta::index(&bytes, unit)?
        .ok_or_else(|| delta::invalid("Native roundtrip cannot be verified"))?;
    if !after.keys().eq(base.keys()) {
        return Err(delta::invalid("Native roundtrip changed handle set"));
    }
    for (handle, id) in links {
        let old = &base[&handle];
        let new = &after[&handle];
        if !delta::same_mapping(&old.row, &new.row) {
            return Err(delta::invalid(
                "Native roundtrip changed qualified entity properties",
            ));
        }
        if changed.binary_search(&handle).is_err() {
            if old.shape != new.shape {
                return Err(delta::invalid(
                    "Native roundtrip changed unrelated geometry",
                ));
            }
        } else {
            let expected = placement::transform(local[&id].clone(), |p| {
                fitted.web_point(p).map_err(placement::georef)
            })?;
            let got = placement::transform(new.shape.clone(), |p| {
                fitted.web_point(p).map_err(placement::georef)
            })?;
            let tol = fitted.tolerance().min(1e-7);
            let structure = match (&expected, &got) {
                (Geom::Point(_), Geom::Point(_)) => true,
                (Geom::Line(a), Geom::Line(b)) => a.len() == b.len(),
                (Geom::Polygon(a), Geom::Polygon(b)) => {
                    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.len() == b.len())
                }
                _ => false,
            };
            if !structure
                || !expected
                    .positions()
                    .zip(got.positions())
                    .all(|(a, b)| a.into_iter().zip(b).all(|(a, b)| (a - b).abs() <= tol))
            {
                return Err(delta::invalid(
                    "Native roundtrip differs from proposed geometry",
                ));
            }
        }
    }
    Ok(Some((bytes, changed)))
}
