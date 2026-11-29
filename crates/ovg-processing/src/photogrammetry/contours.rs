//! Marching squares contour segments over cell-centred metric samples.
//! Strict nodata, bounded levels/work/output; ambiguous saddles use the
//! bilinear asymptotic decider. No simplification or topology stitching.
use super::ortho::Grid;
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub interval_m: f64,
    pub base_m: f64,
    pub max_cells: usize,
    pub max_levels: u32,
    pub max_segments: usize,
    pub max_work: u64,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    pub elevation_m: f64,
    pub a: [f64; 2],
    pub b: [f64; 2],
}
pub fn extract(
    g: Grid,
    z: &[f32],
    p: Policy,
    mut stop: impl FnMut() -> bool,
    mut emit: impl FnMut(Segment) -> Result<(), Error>,
) -> Result<usize, Error> {
    if g.width < 2
        || g.height < 2
        || !g.gsd.is_finite()
        || g.gsd <= 0.
        || !g.origin_x.is_finite()
        || !g.origin_y.is_finite()
        || !p.interval_m.is_finite()
        || p.interval_m <= 0.
        || !p.base_m.is_finite()
        || p.max_levels == 0
        || p.max_levels > 4096
        || p.max_segments == 0
        || z.iter().any(|v| v.is_infinite())
    {
        return Err(Error::Invalid);
    }
    let (w, h) = (g.width as usize, g.height as usize);
    let n = w.checked_mul(h).ok_or(Error::Limit)?;
    if z.len() != n || n > p.max_cells || n > 16_000_000 {
        return Err(Error::Limit);
    }
    if !(g.origin_x + f64::from(g.width) * g.gsd).is_finite()
        || !(g.origin_y - f64::from(g.height) * g.gsd).is_finite()
    {
        return Err(Error::Invalid);
    }
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    for &v in z {
        if v.is_finite() {
            low = low.min(f64::from(v));
            high = high.max(f64::from(v));
        }
    }
    if !low.is_finite() {
        return Ok(0);
    }
    // Half-open elevation convention: equal samples on the high side.
    let first = ((low - p.base_m) / p.interval_m).floor() + 1.;
    let last = ((high - p.base_m) / p.interval_m).floor();
    if !first.is_finite() || !last.is_finite() || first.abs() > 1e12 || last.abs() > 1e12 {
        return Err(Error::Limit);
    }
    if last < first {
        return Ok(0);
    }
    let levels = (last - first + 1.) as u64;
    if levels > u64::from(p.max_levels) {
        return Err(Error::Limit);
    }
    let mut work = 0u64;
    let mut count = 0usize;
    for y in 0..h - 1 {
        if stop() {
            return Err(Error::Cancelled);
        }
        for x in 0..w - 1 {
            let i = y * w + x;
            let v = [z[i], z[i + 1], z[i + w + 1], z[i + w]].map(f64::from);
            if v.iter().any(|v| !v.is_finite()) {
                continue;
            }
            let lo = v.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let a = (((lo - p.base_m) / p.interval_m).floor() + 1.).max(first) as i64;
            let b = (((hi - p.base_m) / p.interval_m).floor()).min(last) as i64;
            for k in a..=b {
                work = work.checked_add(1).ok_or(Error::Limit)?;
                if work > p.max_work {
                    return Err(Error::Limit);
                }
                if work % 4096 == 0 && stop() {
                    return Err(Error::Cancelled);
                }
                let level = p.base_m + k as f64 * p.interval_m;
                let d = v.map(|v| v - level);
                let mut edges = [0usize; 4];
                let mut xy = [[0.; 2]; 4];
                let mut m = 0;
                let corners = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
                for e in 0..4 {
                    let j = (e + 1) % 4;
                    if (d[e] >= 0.) == (d[j] >= 0.) {
                        continue;
                    }
                    let t = (level - v[e]) / (v[j] - v[e]);
                    if !t.is_finite() || !(0. ..=1.).contains(&t) {
                        return Err(Error::Invalid);
                    }
                    let u = corners[e][0] + t * (corners[j][0] - corners[e][0]);
                    let vv = corners[e][1] + t * (corners[j][1] - corners[e][1]);
                    xy[e] = [
                        g.origin_x + (x as f64 + 0.5 + u) * g.gsd,
                        g.origin_y - (y as f64 + 0.5 + vv) * g.gsd,
                    ];
                    edges[m] = e;
                    m += 1;
                }
                let mut push = |e: usize, j: usize| -> Result<(), Error> {
                    if xy[e] == xy[j] {
                        return Ok(());
                    }
                    if count >= p.max_segments {
                        return Err(Error::Limit);
                    }
                    emit(Segment {
                        elevation_m: level,
                        a: xy[e],
                        b: xy[j],
                    })?;
                    count += 1;
                    Ok(())
                };
                match m {
                    0 => {}
                    2 => push(edges[0], edges[1])?,
                    4 => {
                        let q = d[0] * d[2] - d[1] * d[3];
                        if q >= 0. {
                            push(0, 1)?;
                            push(2, 3)?;
                        } else {
                            push(0, 3)?;
                            push(1, 2)?;
                        }
                    }
                    _ => return Err(Error::Invalid),
                }
            }
        }
    }
    if stop() {
        return Err(Error::Cancelled);
    }
    Ok(count)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn g() -> Grid {
        Grid {
            origin_x: 0.,
            origin_y: 2.,
            gsd: 1.,
            width: 2,
            height: 2,
        }
    }
    fn p() -> Policy {
        Policy {
            interval_m: 1.,
            base_m: 0.,
            max_cells: 4,
            max_levels: 10,
            max_segments: 10,
            max_work: 100,
        }
    }
    #[test]
    fn plane_contours_and_nodata() {
        let mut v = Vec::new();
        extract(
            g(),
            &[0., 2., 0., 2.],
            p(),
            || false,
            |s| {
                v.push(s);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].elevation_m, 1.);
        assert_eq!(v[0].a, [1., 1.5]);
        assert_eq!(v[0].b, [1., 0.5]);
        assert_eq!(
            extract(g(), &[0., 2., f32::NAN, 2.], p(), || false, |_| Ok(())).unwrap(),
            0
        );
    }
    #[test]
    fn saddle_and_limits() {
        let mut v = Vec::new();
        let q = Policy {
            base_m: 0.5,
            interval_m: 2.,
            ..p()
        };
        extract(
            g(),
            &[1., 0., 0., 1.],
            q,
            || false,
            |s| {
                v.push(s);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(
            extract(
                g(),
                &[1., 0., 0., 1.],
                Policy {
                    max_segments: 1,
                    ..q
                },
                || false,
                |_| Ok(())
            ),
            Err(Error::Limit)
        );
    }
}
