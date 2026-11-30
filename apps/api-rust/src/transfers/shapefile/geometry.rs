use crate::transfers::codec::Geom;

pub(crate) fn header(bytes: &[u8]) -> Option<i32> {
    let h = bytes.get(..100)?;
    let length = u32::from_be_bytes(h[24..28].try_into().ok()?);
    if h[..4] != 9994u32.to_be_bytes()
        || u64::from(length) * 2 != bytes.len() as u64
        || h[28..32] != 1000u32.to_le_bytes()
    {
        return None;
    }
    Some(i32::from_le_bytes(h[32..36].try_into().ok()?))
}

pub(super) fn record<'a>(
    shp: &'a [u8],
    shx: &[u8],
    idx: usize,
    expected: &mut usize,
) -> Option<&'a [u8]> {
    next_record(shp, Some(shx), idx, expected)
}

pub(crate) fn next_record<'a>(
    shp: &'a [u8],
    shx: Option<&[u8]>,
    idx: usize,
    expected: &mut usize,
) -> Option<&'a [u8]> {
    let offset = *expected;
    let head = shp.get(offset..offset + 8)?;
    if let Some(shx) = shx {
        let pos = 100 + idx * 8;
        let entry = shx.get(pos..pos + 8)?;
        let words = u32::from_be_bytes(entry[..4].try_into().ok()?);
        if u64::from(words) * 2 != offset as u64 || head[4..] != entry[4..] {
            return None;
        }
    }
    let length = u32::from_be_bytes(head[4..].try_into().ok()?) as usize;
    let end = offset.checked_add(8)?.checked_add(length.checked_mul(2)?)?;
    let content = shp.get(offset + 8..end)?;
    *expected = end;
    Some(content)
}

type Issue = (&'static str, &'static str);
const TRUNCATED: Issue = ("INVALID_GEOMETRY", "Invalid Shapefile geometry record.");
fn point(data: &[u8]) -> Result<[f64; 2], Issue> {
    let x = f64::from_le_bytes(data[..8].try_into().unwrap());
    let y = f64::from_le_bytes(data[8..].try_into().unwrap());
    if !x.is_finite() || !y.is_finite() {
        return Err(("INVALID_GEOMETRY", "Non-finite coordinate."));
    }
    Ok([x, y])
}

pub(super) fn decode(data: &[u8], shape: i32) -> Result<Geom, Issue> {
    let kind = i32::from_le_bytes(data.get(..4).ok_or(TRUNCATED)?.try_into().unwrap());
    if kind == 0 {
        return Err(("NULL_GEOMETRY", "Feature has null/empty geometry."));
    }
    if kind != shape {
        return Err(("UNSUPPORTED_GEOMETRY", "Shape type disagrees with member."));
    }
    if kind == 1 {
        return point(data.get(4..).filter(|p| p.len() == 16).ok_or(TRUNCATED)?).map(Geom::Point);
    }
    let h = data.get(..44).ok_or(TRUNCATED)?;
    let count = u32::from_le_bytes(h[36..40].try_into().unwrap()) as usize;
    let points = u32::from_le_bytes(h[40..44].try_into().unwrap()) as usize;
    if count == 0 || points == 0 {
        return Err(("NULL_GEOMETRY", "Feature has null/empty geometry."));
    }
    if points > 4096 {
        return Err((
            "INVALID_GEOMETRY",
            "Geometry exceeds the supported vertex limit.",
        ));
    }
    let split = 44 + count.checked_mul(4).ok_or(TRUNCATED)?;
    let indices = data.get(44..split).ok_or(TRUNCATED)?;
    let coords = data
        .get(split..)
        .filter(|p| p.len() % 16 == 0 && p.len() / 16 == points)
        .ok_or(TRUNCATED)?;
    if kind == 3 && count != 1 {
        return Err((
            "UNSUPPORTED_GEOMETRY",
            "Multipart LineString is unsupported.",
        ));
    }
    let mut starts = indices
        .chunks_exact(4)
        .map(|p| u32::from_le_bytes(p.try_into().unwrap()) as usize)
        .peekable();
    if starts.peek() != Some(&0) {
        return Err(TRUNCATED);
    }
    let mut rings = Vec::new();
    while let Some(start) = starts.next() {
        let end = starts.peek().copied().unwrap_or(points);
        if start >= end || end > points {
            return Err(TRUNCATED);
        }
        let mut ring = coords[start * 16..end * 16]
            .chunks_exact(16)
            .map(point)
            .collect::<Result<Vec<_>, _>>()?;
        if kind == 3 {
            return Ok(Geom::Line(ring));
        }
        if ring.len() < 4 {
            return Err(("INVALID_GEOMETRY", "Degenerate polygon ring."));
        }
        if ring.first() != ring.last() {
            ring.push(ring[0])
        }
        rings.push(ring);
    }
    // ESRI rings can arrive in any order. The transfer profile accepts one
    // exterior per feature and the wire format puts that exterior first.
    if rings.len() > 1 {
        let mut exteriors = rings.iter().enumerate().filter(|(_, ring)| {
            ring.windows(2)
                .map(|w| w[0][0] * w[1][1] - w[1][0] * w[0][1])
                .sum::<f64>()
                < 0.0
        });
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
