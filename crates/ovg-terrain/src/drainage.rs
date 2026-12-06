//! Extract thresholded D8 drainage reaches in projected metric coordinates.
//! Uses existing accumulation/basin result, validates monotonically increasing
//! downstream accumulation. No smoothing, culvert or hydraulic simulation.
use crate::{hydrology::ResultGrid, Grid};
const DIRS: [(i64, i64); 8] = [
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];
const NONE: u32 = u32::MAX;
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub min_area_m2: f64,
    pub max_cells: usize,
    pub max_reaches: usize,
    pub max_vertices: usize,
    pub max_work_bytes: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
}
#[derive(Debug)]
pub struct Reach {
    pub start: u32,
    pub end: u32,
    pub basin: u32,
    pub contributing_area_m2: f64,
    pub length_m: f64,
    pub points: Vec<[f64; 2]>,
}
fn target(i: usize, w: usize, h: usize, d: u8) -> Option<usize> {
    let (dx, dy) = *DIRS.get(d as usize)?;
    let x = (i % w) as i64 + dx;
    let y = (i / w) as i64 + dy;
    if x < 0 || y < 0 || x >= w as i64 || y >= h as i64 {
        None
    } else {
        Some(y as usize * w + x as usize)
    }
}
pub fn extract(
    g: Grid,
    q: &ResultGrid,
    p: Policy,
    mut stop: impl FnMut() -> bool,
    mut emit: impl FnMut(Reach) -> Result<(), Error>,
) -> Result<usize, Error> {
    if g.width == 0
        || g.height == 0
        || !g.gsd.is_finite()
        || g.gsd <= 0.
        || !g.origin_x.is_finite()
        || !g.origin_y.is_finite()
        || !p.min_area_m2.is_finite()
        || p.min_area_m2 <= 0.
        || p.max_reaches == 0
        || p.max_vertices < 2
    {
        return Err(Error::Invalid);
    }
    let (w, h) = (g.width as usize, g.height as usize);
    let n = w.checked_mul(h).ok_or(Error::Limit)?;
    let area = g.gsd * g.gsd;
    if !area.is_finite()
        || area <= 0.
        || !(area * n as f64).is_finite()
        || !(g.origin_x + g.gsd * w as f64).is_finite()
        || !(g.origin_y - g.gsd * h as f64).is_finite()
    {
        return Err(Error::Invalid);
    }
    if n > p.max_cells
        || n > 16_000_000
        || n as u64 * 12 + (p.max_vertices.min(n) as u64) * 32 > p.max_work_bytes
    {
        return Err(Error::Limit);
    }
    if q.direction.len() != n
        || q.accumulation.len() != n
        || q.basin.len() != n
        || q.filled.len() != n
    {
        return Err(Error::Invalid);
    }
    let mut downstream = vec![NONE; n];
    let mut incoming = vec![0u8; n];
    let mut active = vec![false; n];
    let mut valid = 0u64;
    let mut sinks = 0u32;
    let mut sink_sum = 0u64;
    for i in 0..n {
        if i % 4096 == 0 && stop() {
            return Err(Error::Cancelled);
        }
        let d = q.direction[i];
        let a = q.accumulation[i];
        if d == 255 {
            if a != 0 || q.basin[i] != NONE || !q.filled[i].is_nan() {
                return Err(Error::Invalid);
            }
            continue;
        }
        if !q.filled[i].is_finite() || a == 0 || a > n as u64 || q.basin[i] as usize >= n {
            return Err(Error::Invalid);
        }
        valid += 1;
        if d == 254 {
            if q.basin[i] != i as u32 {
                return Err(Error::Invalid);
            }
            sinks += 1;
            sink_sum = sink_sum.checked_add(a).ok_or(Error::Limit)?;
        } else {
            let j = target(i, w, h, d).ok_or(Error::Invalid)?;
            if q.direction[j] == 255
                || q.accumulation[j] <= a
                || q.basin[i] != q.basin[j]
                || q.filled[j] > q.filled[i]
            {
                return Err(Error::Invalid);
            }
            downstream[i] = j as u32;
        }
        active[i] = a as f64 * area >= p.min_area_m2;
    }
    if valid != q.valid_cells || sinks != q.outlets || sink_sum != valid {
        return Err(Error::Invalid);
    }
    for i in 0..n {
        if i % 4096 == 0 && stop() {
            return Err(Error::Cancelled);
        }
        if active[i] && downstream[i] != NONE {
            let j = downstream[i] as usize;
            if !active[j] {
                return Err(Error::Invalid);
            }
            incoming[j] = incoming[j].checked_add(1).ok_or(Error::Invalid)?;
        }
    }
    let xy = |i: usize| {
        [
            g.origin_x + (i % w) as f64 * g.gsd + 0.5 * g.gsd,
            g.origin_y - (i / w) as f64 * g.gsd - 0.5 * g.gsd,
        ]
    };
    let (mut count, mut vertices) = (0usize, 0usize);
    for i in 0..n {
        if i % 4096 == 0 && stop() {
            return Err(Error::Cancelled);
        }
        if !active[i] || incoming[i] == 1 || downstream[i] == NONE {
            continue;
        }
        if count >= p.max_reaches {
            return Err(Error::Limit);
        }
        let mut points = vec![xy(i)];
        vertices = vertices.checked_add(1).ok_or(Error::Limit)?;
        let mut current = i;
        let mut length = 0.;
        loop {
            if vertices >= p.max_vertices {
                return Err(Error::Limit);
            }
            if vertices % 4096 == 0 && stop() {
                return Err(Error::Cancelled);
            }
            let next = downstream[current] as usize;
            length += if q.direction[current] % 2 == 0 {
                g.gsd
            } else {
                g.gsd * std::f64::consts::SQRT_2
            };
            points.push(xy(next));
            vertices += 1;
            current = next;
            if incoming[current] != 1 || downstream[current] == NONE {
                break;
            }
        }
        emit(Reach {
            start: i as u32,
            end: current as u32,
            basin: q.basin[i],
            contributing_area_m2: q.accumulation[current] as f64 * area,
            length_m: length,
            points,
        })?;
        count += 1;
    }
    if stop() {
        return Err(Error::Cancelled);
    }
    Ok(count)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::hydrology;
    #[test]
    fn routes_into_sink_and_extracts_confluences() {
        let g = Grid {
            origin_x: 0.,
            origin_y: 3.,
            gsd: 1.,
            width: 3,
            height: 3,
        };
        let q = hydrology::route(
            g,
            &[5., 5., 5., 5., 1., 5., 5., 5., 5.],
            hydrology::Policy {
                fill_depressions: false,
                max_cells: 9,
                max_work_bytes: 8192,
                max_fill_m: 0.,
                nodata_drains: false,
            },
            || false,
        )
        .unwrap();
        let p = Policy {
            min_area_m2: 1.,
            max_cells: 9,
            max_reaches: 10,
            max_vertices: 20,
            max_work_bytes: 8192,
        };
        let mut reaches = Vec::new();
        assert_eq!(
            extract(
                g,
                &q,
                p,
                || false,
                |r| {
                    reaches.push(r);
                    Ok(())
                }
            )
            .unwrap(),
            8
        );
        assert!(reaches
            .iter()
            .all(|r| r.end == 4 && r.points.len() == 2 && r.contributing_area_m2 == 9.));
        assert_eq!(
            extract(
                g,
                &q,
                Policy {
                    min_area_m2: 2.,
                    ..p
                },
                || false,
                |_| Ok(())
            )
            .unwrap(),
            0
        );
    }
}
