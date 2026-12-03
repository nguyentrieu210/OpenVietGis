//! Conservative byte-preserving native XY DXF rewrite. Reuse the qualified
//! decoder/mapping; patch coordinate values, insert a qualified LINE pair or
//! rewrite one LWPOLYLINE vertex block. Other layouts return `None`, which the
//! caller refuses as unsupported.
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

fn raw_span(text: &str, raw: &str) -> Result<(usize, usize)> {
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
    Ok((start, end))
}

fn patch(text: &str, raw: &str, value: f64) -> Result<Patch> {
    if !value.is_finite() {
        return Err(delta::invalid("Native coordinate is not finite"));
    }
    let (start, end) = raw_span(text, raw)?;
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
    // ezdxf keeps the last duplicate and `doc.write` drops the others; patching
    // one span would leave them behind, so a repeated code defers.
    if codes
        .iter()
        .any(|c| tags.iter().filter(|p| p.0 == *c).count() > 1)
    {
        return Ok(false);
    }
    for (code, value) in codes.into_iter().zip(point) {
        let Some(raw) = records::attr(tags, code) else {
            return Ok(false);
        };
        patches.push(patch(text, raw, value / scale)?);
    }
    Ok(true)
}

fn plan_line(
    text: &str,
    tags: &records::Tags<'_>,
    points: [Point; 2],
    scale: f64,
    patches: &mut Vec<Patch>,
) -> Result<bool> {
    let codes = [[10, 20], [11, 21]];
    let missing = match codes.map(|pair| pair.map(|code| records::attr(tags, code).is_some())) {
        [[false, false], [true, true]] => 0,
        [[true, true], [false, false]] => 1,
        _ => {
            return Ok(span_pair(text, tags, codes[0], points[0], scale, patches)?
                && span_pair(text, tags, codes[1], points[1], scale, patches)?);
        }
    };
    let present = 1 - missing;
    let mut classes = tags
        .iter()
        .enumerate()
        .filter_map(|(index, &(code, value))| (code == 100).then_some((index, value)));
    let (Some((entity_class, "AcDbEntity")), Some((subclass, "AcDbLine")), None) =
        (classes.next(), classes.next(), classes.next())
    else {
        return Ok(false);
    };
    let [x, y] = codes[present];
    if tags[..subclass]
        .iter()
        .any(|&(code, _)| matches!(code, 10 | 11 | 20 | 21 | 30 | 31 | 102))
        || [5, 330].iter().any(|&code| {
            tags[..entity_class]
                .iter()
                .filter(|tag| tag.0 == code)
                .count()
                != 1
                || tags[entity_class..].iter().any(|tag| tag.0 == code)
        })
    {
        return Ok(false);
    }
    let geometry = &tags[subclass + 1..];
    let [(first, raw_x), (second, raw_y), trailing @ ..] = geometry else {
        return Ok(false);
    };
    if (*first, *second) != (x, y)
        || trailing.len() > 1
        || trailing.first().is_some_and(|&(code, _)| code != x + 20)
    {
        return Ok(false);
    }

    // Require an explicit next-record tag. The decoder hides XDATA and
    // embedded objects from the entity tags, so neither can anchor insertion.
    let (record_start, _) = raw_span(text, tags[0].1)?;
    let raw_end = trailing.first().map_or(*raw_y, |&(_, value)| value);
    let (_, end) = raw_span(text, raw_end)?;
    let record = text
        .get(record_start..end)
        .ok_or_else(|| delta::invalid("Invalid native coordinate span"))?;
    if record.contains('\r') {
        return Ok(false);
    }
    let Some((next_code, _)) = text[end..]
        .strip_prefix('\n')
        .and_then(|text| text.split_once('\n'))
    else {
        return Ok(false);
    };
    if next_code.trim() != "0" {
        return Ok(false);
    }
    let insert_at = if missing == 0 {
        let (x_start, _) = raw_span(text, raw_x)?;
        let Some((prefix, code)) = text[..x_start]
            .strip_suffix('\n')
            .and_then(|text| text.rsplit_once('\n'))
        else {
            return Ok(false);
        };
        if code.trim().parse::<u16>().ok() != Some(x) {
            return Ok(false);
        }
        prefix.len() + 1
    } else {
        end + 1
    };
    let coordinates = points[missing].map(|value| value / scale);
    if coordinates.iter().any(|value| !value.is_finite()) {
        return Err(delta::invalid("Native coordinate is not finite"));
    }
    if !span_pair(text, tags, codes[present], points[present], scale, patches)? {
        return Ok(false);
    }
    let [x, y] = codes[missing];
    patches.push(Patch {
        start: insert_at,
        end: insert_at,
        value: format!(
            "{x:3}\n{}\n{y:3}\n{}\n",
            py_float(coordinates[0]),
            py_float(coordinates[1])
        ),
    });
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
            plan_line(text, ent.tags, [p[0], p[1]], scale, patches)
        }
        ("LWPOLYLINE", Geom::Line(_) | Geom::Polygon(_)) => {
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
                    let explicit = records::integer(ent.tags, 70, 0)
                        .map_err(|_| delta::invalid("Invalid native polyline flags"))?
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
            // Same cardinality: patch coordinate values only, preserving every
            // other group. A changed count, or vertex IDs that must not be
            // reassigned to moved points, rewrites the vertex block.
            if points.len() != xs.len() || ent.tags.iter().any(|p| p.0 == 91) {
                return rewrite_vertices(text, ent.tags, points, scale, patches);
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

/// LWPOLYLINE vertex-block rewrite, matching the reference's
/// `set_points(points, "xy")`: a new `90` count and one `10/20` pair per
/// vertex. Zero widths/bulges and `91` vertex IDs inside the block are
/// dropped, as the reference drops them (ezdxf 1.4.5 discards `91` already on
/// load); a nonzero width or bulge defers. Only a contiguous vertex block
/// qualifies. The file's own code lines and line endings are reused and every
/// group outside the block, except `90`, stays byte-identical. Otherwise defer
/// (`Ok(false)`).
fn rewrite_vertices(
    text: &str,
    tags: &records::Tags<'_>,
    points: &[Point],
    scale: f64,
    patches: &mut Vec<Patch>,
) -> Result<bool> {
    let vertex_code = |code: u16| matches!(code, 10 | 20 | 40 | 41 | 42 | 91);
    let Some(first) = tags.iter().position(|p| p.0 == 10) else {
        return Ok(false);
    };
    let len = tags[first..]
        .iter()
        .take_while(|p| vertex_code(p.0))
        .count();
    let (block, rest) = tags[first..].split_at(len);
    let starts: Vec<_> = (0..block.len()).filter(|&i| block[i].0 == 10).collect();
    if starts.len() < 2
        || block.iter().filter(|p| p.0 == 20).count() != starts.len()
        || !starts
            .iter()
            .all(|&i| block.get(i + 1).is_some_and(|p| p.0 == 20))
        || block
            .iter()
            .any(|p| matches!(p.0, 40..=42) && p.1.trim().parse::<f64>() != Ok(0.))
        || rest.iter().any(|p| vertex_code(p.0))
    {
        return Ok(false);
    }
    let Some(count) = records::attr(tags, 90) else {
        return Ok(false);
    };
    let second = starts[1];
    let (x0, x0_end) = raw_span(text, block[0].1)?;
    let (y0, _) = raw_span(text, block[1].1)?;
    let (_, before_x1) = raw_span(text, block[second - 1].1)?;
    let (x1, _) = raw_span(text, block[second].1)?;
    let (_, end) = raw_span(text, block[block.len() - 1].1)?;
    // Separators between values carry the original code lines verbatim.
    let (xy, yx) = (&text[x0_end..y0], &text[before_x1..x1]);
    let mut value = String::new();
    for (i, p) in points.iter().enumerate() {
        if !p[0].is_finite() || !p[1].is_finite() {
            return Err(delta::invalid("Native coordinate is not finite"));
        }
        if i > 0 {
            value.push_str(yx);
        }
        value.push_str(&py_float(p[0] / scale));
        value.push_str(xy);
        value.push_str(&py_float(p[1] / scale));
    }
    patches.push(patch(text, count, 0.)?);
    patches.last_mut().expect("count patch").value = points.len().to_string();
    patches.push(Patch {
        start: x0,
        end,
        value,
    });
    Ok(true)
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
    let limits = records::Limits::standard();
    let tags = match records::pairs(text, &limits) {
        Ok(v) => v,
        Err(CadError::Compatibility) => return Ok(None),
        Err(CadError::Validation(code, msg)) => return Err(WorkerError::coded(code, &msg)),
        Err(CadError::Internal(msg)) => return Err(WorkerError::internal(&msg)),
    };
    let drawing = match records::read(&tags, &limits) {
        Ok(v) if v.entities.len() > records::MAX_ENTITIES => return Ok(None),
        // The reference parses the original first and refuses other versions;
        // `read` returns an empty R12 drawing for CRLF files. Leave both to it.
        Ok(v) if !matches!(v.version, "AC1024" | "AC1027" | "AC1032") => return Ok(None),
        Ok(v) => v,
        Err(CadError::Compatibility) => return Ok(None),
        Err(CadError::Validation(code, msg)) => return Err(WorkerError::coded(code, &msg)),
        Err(CadError::Internal(msg)) => return Err(WorkerError::internal(&msg)),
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
        // The reference re-serialises a `*Model_Space` block record into
        // ENTITIES; an in-place patch of one is not a verified equivalent.
        if entity.model_block {
            return Ok(None);
        }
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
