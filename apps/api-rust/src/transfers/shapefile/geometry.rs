//! Web transfer profile over the shared Shapefile decoder: Point, single-part
//! LineString and one-exterior Polygon of at most 4096 vertices.
use crate::transfers::codec::Geom;
pub(crate) use ovg_formats::shp::{header, next_record};

type Issue = (&'static str, &'static str);

pub(super) fn record<'a>(
    shp: &'a [u8],
    shx: &[u8],
    idx: usize,
    expected: &mut usize,
) -> Option<&'a [u8]> {
    next_record(shp, Some(shx), idx, expected)
}

pub(super) fn decode(data: &[u8], shape: i32) -> Result<Geom, Issue> {
    let mut rings = ovg_formats::shp::parts(data, shape, 4096)?;
    match shape {
        1 => return Ok(Geom::Point(rings[0][0])),
        3 if rings.len() != 1 => {
            return Err((
                "UNSUPPORTED_GEOMETRY",
                "Multipart LineString is unsupported.",
            ))
        }
        3 => return Ok(Geom::Line(rings.remove(0))),
        _ => {}
    }
    for ring in &mut rings {
        if ring.len() < 4 {
            return Err(("INVALID_GEOMETRY", "Degenerate polygon ring."));
        }
        if ring.first() != ring.last() {
            ring.push(ring[0])
        }
    }
    // ESRI rings can arrive in any order. The transfer profile accepts one
    // exterior per feature and the wire format puts that exterior first.
    if rings.len() > 1 {
        let mut exteriors = rings
            .iter()
            .enumerate()
            .filter(|(_, ring)| ovg_formats::shp::signed_area(ring) < 0.0);
        let exterior = exteriors
            .next()
            .map(|(index, _)| index)
            .ok_or(("INVALID_GEOMETRY", "Missing polygon exterior ring."))?;
        if exteriors.next().is_some() {
            return Err(("UNSUPPORTED_GEOMETRY", "Multipart Polygon is unsupported."));
        }
        rings[..=exterior].rotate_right(1);
    }
    Ok(Geom::Polygon(rings))
}
