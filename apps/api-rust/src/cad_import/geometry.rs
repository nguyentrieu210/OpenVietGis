use super::records::{attr, integer, num, Entity};
use super::{CadError, Result};
use std::f64::consts::{FRAC_PI_2, TAU};
pub(super) type XY = [f64; 2];
pub(super) struct Shape {
    pub family: &'static str,
    pub points: Vec<XY>,
    pub deviation: Option<f64>,
    pub closed_polyline: bool,
}
fn invalid(msg: &str) -> CadError {
    CadError::coded("INVALID_DXF", msg)
}
fn limit(msg: &str) -> CadError {
    CadError::coded("CAD_CURVE_LIMIT", msg)
}
fn coord(x: f64, y: f64) -> Result<XY> {
    if [x, y].iter().any(|v| !v.is_finite() || v.abs() > 1e9) {
        return Err(CadError::coded(
            "CAD_COORDINATE_LIMIT",
            "invalid or unbounded CAD coordinate",
        ));
    }
    Ok([x, y])
}
fn margin(center: XY, r: f64) -> f64 {
    let m = center[0].abs().max(center[1].abs()).max(r).max(1.);
    64. * (f64::from_bits(m.to_bits() + 1) - m)
}
fn arc(center: XY, r: f64, start: f64, sweep: f64, tol: f64, max: usize) -> Result<(Vec<XY>, f64)> {
    let eps = margin(center, r);
    if !r.is_finite() || r <= 0. || eps >= tol {
        return Err(limit(
            "curve cannot meet the selected tolerance at numeric precision",
        ));
    }
    let step = FRAC_PI_2.min(4. * ((tol - eps) / (2. * r)).min(1.).sqrt().asin());
    let n = (sweep.abs() / step).ceil().max(1.);
    if step <= 0. || n > 4095. {
        return Err(limit("curve exceeds tessellation position limit"));
    }
    let n = n as usize;
    if n + 1 > max {
        return Err(limit("curve exceeds remaining position budget"));
    }
    let bound = 2. * r * (sweep.abs() / n as f64 / 4.).sin().powi(2) + eps;
    let mut points = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let angle = start + sweep * i as f64 / n as f64;
        let p = coord(center[0] + r * angle.cos(), center[1] + r * angle.sin())?;
        if points.last() == Some(&p) {
            return Err(limit("curve collapses at numeric precision"));
        }
        points.push(p);
    }
    Ok((points, bound))
}
fn bulged(a: XY, b: XY, bulge: f64, tol: f64, max: usize) -> Result<(Vec<XY>, f64)> {
    if !bulge.is_finite() {
        return Err(invalid("nonfinite polyline bulge"));
    }
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let chord = dx.hypot(dy);
    if chord == 0. {
        return Err(invalid("bulged segment has coincident endpoints"));
    }
    let sagitta = chord * bulge.abs() / 2.;
    if bulge.abs() <= 1. && sagitta <= tol {
        return Ok((vec![a, b], sagitta));
    }
    let radius = chord * (bulge.abs() + 1. / bulge.abs()) / 4.;
    let offset = (1. / bulge - bulge) / 4.;
    let c = [
        (a[0] + b[0]) / 2. - dy * offset,
        (a[1] + b[1]) / 2. + dx * offset,
    ];
    if !c.iter().all(|v| v.is_finite()) {
        return Err(limit("invalid polyline curve center"));
    }
    let (mut pts, bound) = arc(
        c,
        radius,
        (a[1] - c[1]).atan2(a[0] - c[0]),
        4. * bulge.atan(),
        tol,
        max,
    )?;
    let last = pts.len() - 1;
    for (p, q) in [(pts[0], a), (pts[last], b)] {
        if (p[0] - q[0]).hypot(p[1] - q[1]) > margin(c, radius) {
            return Err(limit(
                "polyline curve reconstruction is numerically unstable",
            ));
        }
    }
    pts[0] = a;
    pts[last] = b;
    Ok((pts, bound))
}
fn poly(e: &Entity<'_>, scale: f64, tol: Option<f64>) -> Result<Shape> {
    let mut raw = Vec::new();
    let mut wide = num(e.tags, 43, 0.)? != 0.;
    for (code, value) in e.tags.iter().copied() {
        if !matches!(code, 10 | 20 | 40 | 41 | 42) {
            continue;
        }
        let v: f64 = value.trim().parse().map_err(|_| CadError::Compatibility)?;
        if code == 10 {
            if raw.len() >= 4096 {
                return Err(limit("polyline position limit exceeded"));
            }
            raw.push((v, None, 0.));
            continue;
        }
        let last = raw.last_mut().ok_or(CadError::Compatibility)?;
        match code {
            20 if last.1.is_none() => last.1 = Some(v),
            20 => return Err(CadError::Compatibility),
            40 | 41 => wide |= v != 0.,
            42 => last.2 = v,
            _ => {}
        }
    }
    if wide {
        return Err(CadError::coded(
            "CAD_WIDTH_UNSUPPORTED",
            "wide polyline cannot be represented as a simple centerline or polygon",
        ));
    }
    let vertices = raw
        .into_iter()
        .map(|(x, y, b)| {
            Ok((
                coord(x * scale, y.ok_or(CadError::Compatibility)? * scale)?,
                b,
            ))
        })
        .collect::<Result<Vec<_>>>()?;
    if vertices.len() < 2 {
        return Err(invalid("degenerate LWPOLYLINE"));
    }
    let last = vertices.len() - 1;
    let explicit = integer(e.tags, 70, 0)? & 1 != 0;
    if !explicit && vertices[last].1 != 0. {
        return Err(invalid("open polyline has dangling final bulge"));
    }
    let repeated = vertices[0].0 == vertices[last].0;
    let closed = explicit || (vertices.len() >= 4 && repeated);
    let edges = if explicit && !repeated {
        vertices.len()
    } else {
        last
    };
    let mut points = vec![vertices[0].0];
    let mut deviation: Option<f64> = None;
    for i in 0..edges {
        let (a, bg) = vertices[i];
        let b = vertices[(i + 1) % vertices.len()].0;
        if bg != 0. {
            let t = tol.ok_or_else(|| {
                CadError::coded(
                    "CAD_BULGE_UNSUPPORTED",
                    "curved LWPOLYLINE bulges require explicit curve_tolerance_m",
                )
            })?;
            let (p, d) = bulged(a, b, bg, t, 4097 - points.len())?;
            points.extend_from_slice(&p[1..]);
            deviation = Some(deviation.unwrap_or(0.).max(d));
        } else if a != b {
            points.push(b)
        } else {
            return Err(invalid("polyline has coincident consecutive vertices"));
        }
        if points.len() > 4096 {
            return Err(limit("polyline tessellation position limit exceeded"));
        }
    }
    if explicit && repeated && vertices[last].1 != 0. {
        return Err(invalid(
            "closed polyline has a bulge on a zero-length closing segment",
        ));
    }
    if closed && (points.len() < 4 || points.first() != points.last()) {
        return Err(invalid("closed polyline cannot form valid polygon ring"));
    }
    Ok(Shape {
        family: if closed { "Polygon" } else { "LineString" },
        points,
        deviation,
        closed_polyline: closed,
    })
}
pub(super) fn convert(e: &Entity<'_>, scale: f64, tol: Option<f64>) -> Result<Option<Shape>> {
    if !matches!(e.kind, "POINT" | "LINE" | "LWPOLYLINE" | "ARC" | "CIRCLE") {
        return Ok(None);
    }
    // Avoid treating application-specific extended data as geometric group codes.
    if e.tags.iter().any(|p| p.0 == 101) {
        return Err(CadError::Compatibility);
    }
    let n = |c| num(e.tags, c, 0.);
    if n(if e.kind == "LWPOLYLINE" { 38 } else { 30 })? != 0.
        || n(39)? != 0.
        || (e.kind == "LINE" && n(31)? != 0.)
    {
        return Err(CadError::coded(
            "CAD_3D_UNSUPPORTED",
            "nonzero CAD elevation/thickness requires a 3D profile",
        ));
    }
    if n(210)? != 0. || n(220)? != 0. || num(e.tags, 230, 1.)? != 1. {
        return Err(CadError::coded(
            "CAD_OCS_UNSUPPORTED",
            "nonstandard object-coordinate extrusion cannot be imported safely",
        ));
    }
    if e.kind == "LWPOLYLINE" {
        return poly(e, scale, tol).map(Some);
    }
    if e.kind == "LINE" {
        // Both endpoints default to the origin in the reference. A lone Y
        // or Z tag is not a point and must not change that default.
        for x in [10, 11] {
            let has_x = attr(e.tags, x).is_some();
            if has_x != attr(e.tags, x + 10).is_some() || (!has_x && attr(e.tags, x + 20).is_some())
            {
                return Err(CadError::Compatibility);
            }
        }
    } else if attr(e.tags, 10).is_none() || attr(e.tags, 20).is_none() {
        return Err(CadError::Compatibility);
    }
    let a = coord(n(10)? * scale, n(20)? * scale)?;
    let (family, points, deviation) = match e.kind {
        "POINT" => ("Point", vec![a], None),
        "LINE" => {
            let b = coord(n(11)? * scale, n(21)? * scale)?;
            if a == b {
                return Err(invalid("zero-length LINE"));
            }
            ("LineString", vec![a, b], None)
        }
        _ => {
            let t = tol.ok_or_else(|| {
                CadError::coded(
                    "CAD_CURVE_TOLERANCE_REQUIRED",
                    &format!("{} requires explicit curve_tolerance_m", e.kind),
                )
            })?;
            let circle = e.kind == "CIRCLE";
            let (start, sweep) = if circle {
                (0., TAU)
            } else {
                let start = n(50)?.rem_euclid(360.);
                let end = n(51)?.rem_euclid(360.);
                if !start.is_finite() || !end.is_finite() {
                    return Err(invalid("nonfinite arc angle"));
                }
                let delta = (end - start).rem_euclid(360.);
                if delta == 0. {
                    return Err(invalid(
                        "ARC with zero or full sweep is ambiguous; use CIRCLE for full circle",
                    ));
                }
                (start.to_radians(), delta.to_radians())
            };
            let (mut pts, d) = arc(a, n(40)? * scale, start, sweep, t, 4096)?;
            if circle {
                let first = pts[0];
                *pts.last_mut().unwrap() = first;
            }
            (if circle { "Polygon" } else { "LineString" }, pts, Some(d))
        }
    };
    Ok(Some(Shape {
        family,
        points,
        deviation,
        closed_polyline: false,
    }))
}
