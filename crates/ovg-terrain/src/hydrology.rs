//! Bounded global D8 terrain routing. Priority flood optionally fills depressions
//! and routes flats through a deterministic drainage tree. No rainfall model.
use crate::Grid;
use std::{cmp::Ordering, collections::BinaryHeap};
const NONE: u32 = u32::MAX;
const DIRS: [(i32, i32); 8] = [
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub fill_depressions: bool,
    pub max_cells: u32,
    pub max_work_bytes: u64,
    pub max_fill_m: f64,
    /// Cells next to NoData also drain out, as for a clipped DEM. Otherwise NoData is a barrier.
    pub nodata_drains: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    FillLimit,
    Disconnected,
    Cycle,
}
#[derive(Debug)]
pub struct ResultGrid {
    /// D8 direction 0..7 clockwise starting east; 254 outlet/sink; 255 nodata.
    pub direction: Vec<u8>,
    pub accumulation: Vec<u64>,
    pub basin: Vec<u32>,
    pub filled: Vec<f32>,
    pub valid_cells: u64,
    pub outlets: u32,
    pub max_fill_m: f64,
}
#[derive(Clone, Copy)]
struct Entry {
    z: f32,
    i: u32,
}
impl PartialEq for Entry {
    fn eq(&self, o: &Self) -> bool {
        self.z.total_cmp(&o.z) == Ordering::Equal && self.i == o.i
    }
}
impl Eq for Entry {}
impl PartialOrd for Entry {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Entry {
    fn cmp(&self, o: &Self) -> Ordering {
        o.z.total_cmp(&self.z).then_with(|| o.i.cmp(&self.i))
    }
}
fn neighbor(i: usize, w: usize, h: usize, d: usize) -> Option<usize> {
    let (x, y) = ((i % w) as i64, (i / w) as i64);
    let (dx, dy) = DIRS[d];
    let (x, y) = (x + i64::from(dx), y + i64::from(dy));
    if x < 0 || y < 0 || x >= w as i64 || y >= h as i64 {
        None
    } else {
        Some(y as usize * w + x as usize)
    }
}
pub fn route(
    g: Grid,
    dem: &[f32],
    p: Policy,
    mut stop: impl FnMut() -> bool,
) -> Result<ResultGrid, Error> {
    if g.width == 0
        || g.height == 0
        || !g.gsd.is_finite()
        || g.gsd <= 0.
        || !p.max_fill_m.is_finite()
        || p.max_fill_m < 0.
        || dem.iter().any(|v| v.is_infinite())
    {
        return Err(Error::Invalid);
    }
    let (w, h) = (g.width as usize, g.height as usize);
    let n = w.checked_mul(h).ok_or(Error::Limit)?;
    if n != dem.len()
        || n > p.max_cells as usize
        || n > 16_000_000
        || (n as u64) * 80 > p.max_work_bytes
    {
        return Err(Error::Limit);
    }
    let mut filled = dem.to_vec();
    let mut parent = vec![NONE; n];
    let mut order = Vec::<u32>::with_capacity(n);
    let mut max_fill = 0f64;
    let valid = dem.iter().filter(|v| v.is_finite()).count();
    if valid == 0 {
        return Err(Error::Invalid);
    }
    if p.fill_depressions {
        let mut seen = vec![false; n];
        let mut heap = BinaryHeap::new();
        // NoData is a barrier, NOT an outlet, unless the policy lets it drain.
        // The outside raster perimeter always drains.
        for i in 0..n {
            if i % 65536 == 0 && stop() {
                return Err(Error::Cancelled);
            }
            if !dem[i].is_finite() {
                continue;
            }
            if i % w == 0
                || i % w == w - 1
                || i / w == 0
                || i / w == h - 1
                || (p.nodata_drains
                    && (0..8).any(|d| neighbor(i, w, h, d).is_some_and(|j| !dem[j].is_finite())))
            {
                seen[i] = true;
                heap.push(Entry {
                    z: dem[i],
                    i: i as u32,
                });
            }
        }
        while let Some(e) = heap.pop() {
            if order.len() % 4096 == 0 && stop() {
                return Err(Error::Cancelled);
            }
            order.push(e.i);
            let i = e.i as usize;
            for d in 0..8 {
                let Some(j) = neighbor(i, w, h, d) else {
                    continue;
                };
                if seen[j] || !dem[j].is_finite() {
                    continue;
                }
                seen[j] = true;
                parent[j] = e.i;
                let z = dem[j].max(e.z);
                let raise = f64::from(z) - f64::from(dem[j]);
                if raise > p.max_fill_m {
                    return Err(Error::FillLimit);
                }
                max_fill = max_fill.max(raise);
                filled[j] = z;
                heap.push(Entry { z, i: j as u32 });
            }
        }
        if order.len() != valid {
            return Err(Error::Disconnected);
        }
    } else {
        order.extend((0..n).filter(|&i| dem[i].is_finite()).map(|i| i as u32));
        order.sort_unstable_by(|&a, &b| {
            dem[a as usize]
                .total_cmp(&dem[b as usize])
                .then_with(|| a.cmp(&b))
        });
    }
    let mut rank = vec![NONE; n];
    for (i, &j) in order.iter().enumerate() {
        rank[j as usize] = i as u32;
    }
    let mut downstream = vec![NONE; n];
    let mut direction = vec![255; n];
    let mut basin = vec![NONE; n];
    let mut accumulation = vec![0u64; n];
    let mut outlets = 0u32;
    for (r, &i) in order.iter().enumerate() {
        if r % 4096 == 0 && stop() {
            return Err(Error::Cancelled);
        }
        let i = i as usize;
        let mut best = 0f64;
        let mut d8 = 254u8;
        let mut dest = NONE;
        for d in 0..8 {
            let Some(j) = neighbor(i, w, h, d) else {
                continue;
            };
            if rank[j] >= rank[i] {
                continue;
            }
            let distance = if d % 2 == 0 {
                g.gsd
            } else {
                g.gsd * std::f64::consts::SQRT_2
            };
            let slope = (f64::from(filled[i]) - f64::from(filled[j])) / distance;
            if slope > best {
                best = slope;
                dest = j as u32;
                d8 = d as u8;
            }
        }
        if dest == NONE && p.fill_depressions && parent[i] != NONE {
            dest = parent[i];
            if rank[dest as usize] >= rank[i] {
                return Err(Error::Cycle);
            }
            d8 = (0..8)
                .find(|&d| neighbor(i, w, h, d) == Some(dest as usize))
                .ok_or(Error::Invalid)? as u8;
        }
        direction[i] = d8;
        downstream[i] = dest;
        accumulation[i] = 1;
        if dest == NONE {
            basin[i] = i as u32;
            outlets = outlets.checked_add(1).ok_or(Error::Limit)?;
        } else {
            basin[i] = basin[dest as usize];
            if basin[i] == NONE {
                return Err(Error::Cycle);
            }
        }
    }
    for (r, &i) in order.iter().rev().enumerate() {
        if r % 4096 == 0 && stop() {
            return Err(Error::Cancelled);
        }
        let i = i as usize;
        let d = downstream[i];
        if d != NONE {
            accumulation[d as usize] = accumulation[d as usize]
                .checked_add(accumulation[i])
                .ok_or(Error::Limit)?;
        }
    }
    if stop() {
        return Err(Error::Cancelled);
    }
    Ok(ResultGrid {
        direction,
        accumulation,
        basin,
        filled,
        valid_cells: valid as u64,
        outlets,
        max_fill_m: max_fill,
    })
}
/// Cells whose D8 path in a [`route`] result reaches `pour`, inclusive. NoData is false.
pub fn watershed(g: Grid, q: &ResultGrid, pour: usize) -> Result<Vec<bool>, Error> {
    let (w, h) = (g.width as usize, g.height as usize);
    let n = w.checked_mul(h).ok_or(Error::Limit)?;
    if q.direction.len() != n || pour >= n || q.direction[pour] == 255 {
        return Err(Error::Invalid);
    }
    // 0 unknown, 1 drains to the pour cell, 2 does not. Resolved paths are memoised.
    let mut state = vec![0u8; n];
    state[pour] = 1;
    let mut path = Vec::new();
    for start in 0..n {
        let mut i = start;
        while state[i] == 0 {
            path.push(i);
            if path.len() > n {
                return Err(Error::Cycle);
            }
            match q.direction[i] {
                254 | 255 => state[i] = 2,
                d => i = neighbor(i, w, h, usize::from(d)).ok_or(Error::Invalid)?,
            }
        }
        let resolved = state[i];
        for k in path.drain(..) {
            state[k] = resolved;
        }
    }
    Ok(state.into_iter().map(|s| s == 1).collect())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn g() -> Grid {
        Grid {
            origin_x: 0.,
            origin_y: 3.,
            gsd: 1.,
            width: 3,
            height: 3,
        }
    }
    fn p() -> Policy {
        Policy {
            fill_depressions: true,
            max_cells: 9,
            max_work_bytes: 8192,
            max_fill_m: 10.,
            nodata_drains: false,
        }
    }
    #[test]
    fn fill_pit_and_conserve_cells() {
        let z = [5., 5., 5., 5., 1., 5., 5., 5., 4.];
        let q = route(g(), &z, p(), || false).unwrap();
        assert_eq!(q.filled[4], 4.);
        assert_eq!(q.max_fill_m, 3.);
        assert_eq!(q.direction[4], 1);
        let sum: u64 = q
            .accumulation
            .iter()
            .zip(&q.direction)
            .filter(|(_, d)| **d == 254)
            .map(|(a, _)| *a)
            .sum();
        assert_eq!(sum, 9);
    }
    #[test]
    fn reject_island_and_excessive_fill() {
        let z = [
            f32::NAN,
            f32::NAN,
            f32::NAN,
            f32::NAN,
            1.,
            f32::NAN,
            f32::NAN,
            f32::NAN,
            f32::NAN,
        ];
        assert!(matches!(
            route(g(), &z, p(), || false),
            Err(Error::Disconnected)
        ));
        assert!(matches!(
            route(
                g(),
                &[5., 5., 5., 5., 1., 5., 5., 5., 4.],
                Policy {
                    max_fill_m: 1.,
                    ..p()
                },
                || false
            ),
            Err(Error::FillLimit)
        ));
    }
    #[test]
    fn strict_descent_preserves_sink() {
        let q = route(
            g(),
            &[5., 5., 5., 5., 1., 5., 5., 5., 5.],
            Policy {
                fill_depressions: false,
                ..p()
            },
            || false,
        )
        .unwrap();
        assert_eq!(q.direction[4], 254);
        assert_eq!(q.accumulation[4], 9);
        assert_eq!(q.outlets, 1);
        assert!(watershed(g(), &q, 4).unwrap().iter().all(|v| *v));
        let corner = watershed(g(), &q, 0).unwrap();
        assert_eq!(corner.iter().filter(|v| **v).count(), 1);
        assert!(corner[0]);
        assert_eq!(watershed(g(), &q, 9).unwrap_err(), Error::Invalid);
    }
    #[test]
    fn nodata_may_drain_a_clipped_island() {
        let mut z = [f32::NAN; 9];
        z[4] = 1.;
        let policy = Policy {
            nodata_drains: true,
            ..p()
        };
        let q = route(g(), &z, policy, || false).unwrap();
        assert_eq!((q.outlets, q.direction[4], q.accumulation[4]), (1, 254, 1));
        assert!(!watershed(g(), &q, 4).unwrap()[0]);
    }
}
