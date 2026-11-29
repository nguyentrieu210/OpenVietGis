//! PMF ground candidate over a disk-backed lower envelope, with exact 2R halo.
//! Input is immutable host-authorized raw f32 raster in a metric grid.
use super::{ortho::Grid, pmf, terrain_analysis::Raster};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
};
#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Corrupt,
    Coverage,
    Filter(pmf::Error),
    Io(std::io::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub filter: pmf::Policy,
    pub tile_side: u32,
    pub max_cells: u64,
    pub max_tiles: u32,
    pub max_work_bytes: u64,
    pub max_output_bytes: u64,
    pub max_cell_passes: u64,
    pub min_coverage: f64,
}
#[derive(Debug)]
pub struct Receipt {
    pub sha256: String,
    pub cells: u64,
    pub covered: u64,
}
fn hash(f: &mut File, bytes: u64, stop: &mut impl FnMut() -> bool) -> Result<String, Error> {
    f.seek(SeekFrom::Start(0))?;
    let mut n = 0u64;
    let mut h = Sha256::new();
    let mut b = [0; 65536];
    loop {
        if stop() {
            return Err(Error::Cancelled);
        }
        let k = f.read(&mut b)?;
        if k == 0 {
            break;
        }
        n += k as u64;
        if n > bytes {
            return Err(Error::Corrupt);
        }
        h.update(&b[..k]);
    }
    if n != bytes {
        return Err(Error::Corrupt);
    }
    Ok(format!("{:x}", h.finalize()))
}
pub fn build(
    input: &Raster<'_>,
    output: &Path,
    p: Policy,
    mut stop: impl FnMut() -> bool,
) -> Result<Receipt, Error> {
    let g = input.grid;
    if !input.path.is_absolute()
        || !output.is_absolute()
        || output.exists()
        || !super::digest(input.sha256)
        || !((32601..=32660).contains(&input.epsg) || (32701..=32760).contains(&input.epsg))
        || input.vertical_datum.trim().is_empty()
        || g.width == 0
        || g.height == 0
        || !g.gsd.is_finite()
        || g.gsd <= 0.
        || !g.origin_x.is_finite()
        || !g.origin_y.is_finite()
        || !(32..=1024).contains(&p.tile_side)
        || p.filter.max_radius == 0
        || p.filter.max_radius > 256
        || !p.min_coverage.is_finite()
        || p.min_coverage <= 0.
        || p.min_coverage > 1.
    {
        return Err(Error::Invalid);
    }
    let n = u64::from(g.width) * u64::from(g.height);
    let bytes = n.checked_mul(4).ok_or(Error::Limit)?;
    let nx = g.width.div_ceil(p.tile_side);
    let ny = g.height.div_ceil(p.tile_side);
    let count = nx.checked_mul(ny).ok_or(Error::Limit)?;
    let halo = u32::from(p.filter.max_radius) * 2;
    let side = u64::from(p.tile_side + 2 * halo);
    let area = side * side;
    let mut radii = 1u64;
    let mut r = 1u16;
    while r < p.filter.max_radius {
        r = (r * 2).min(p.filter.max_radius);
        radii += 1;
    }
    let passes = area
        .checked_mul(4 * radii)
        .and_then(|v| v.checked_mul(u64::from(count)))
        .ok_or(Error::Limit)?;
    if n > p.max_cells
        || n > 1_000_000_000
        || bytes > p.max_output_bytes
        || count > p.max_tiles
        || count > 100_000
        || area * 30 + side * 64 + 512 * 1024 > p.max_work_bytes
        || passes > p.max_cell_passes
    {
        return Err(Error::Limit);
    }
    let m = fs::symlink_metadata(input.path)?;
    if !m.file_type().is_file() || m.len() != bytes {
        return Err(Error::Corrupt);
    }
    let mut src = File::open(input.path)?;
    if hash(&mut src, bytes, &mut stop)? != input.sha256 {
        return Err(Error::Corrupt);
    }
    let parent = output.parent().ok_or(Error::Invalid)?;
    let temp = parent.join(format!(".dtm-{}", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut out = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&temp)?;
        out.set_len(bytes)?;
        let mut covered = 0u64;
        for ty in 0..ny {
            for tx in 0..nx {
                if stop() {
                    return Err(Error::Cancelled);
                }
                let x = tx * p.tile_side;
                let y = ty * p.tile_side;
                let w = p.tile_side.min(g.width - x);
                let h = p.tile_side.min(g.height - y);
                let lx = x.saturating_sub(halo);
                let ly = y.saturating_sub(halo);
                let rx = (x + w).saturating_add(halo).min(g.width);
                let by = (y + h).saturating_add(halo).min(g.height);
                let hw = rx - lx;
                let hh = by - ly;
                let mut lower = Vec::with_capacity((hw * hh) as usize);
                let mut row = vec![0u8; hw as usize * 4];
                for iy in ly..by {
                    if stop() {
                        return Err(Error::Cancelled);
                    }
                    src.seek(SeekFrom::Start(
                        (u64::from(iy) * u64::from(g.width) + u64::from(lx)) * 4,
                    ))?;
                    src.read_exact(&mut row)?;
                    lower.extend(
                        row.chunks_exact(4)
                            .map(|q| f32::from_le_bytes(q.try_into().unwrap())),
                    );
                }
                let sub = Grid {
                    origin_x: g.origin_x + f64::from(lx) * g.gsd,
                    origin_y: g.origin_y - f64::from(ly) * g.gsd,
                    width: hw,
                    height: hh,
                    gsd: g.gsd,
                };
                let q = pmf::filter(sub, &lower, p.filter, &mut stop).map_err(|e| {
                    if e == pmf::Error::Cancelled {
                        Error::Cancelled
                    } else {
                        Error::Filter(e)
                    }
                })?;
                for iy in 0..h {
                    row.clear();
                    let start = ((y - ly + iy) * hw + x - lx) as usize;
                    for v in &q.elevations[start..start + w as usize] {
                        if v.is_finite() {
                            covered += 1;
                        }
                        row.extend(v.to_le_bytes());
                    }
                    out.seek(SeekFrom::Start(
                        (u64::from(y + iy) * u64::from(g.width) + u64::from(x)) * 4,
                    ))?;
                    out.write_all(&row)?;
                }
            }
        }
        if covered == 0 || (covered as f64) / (n as f64) < p.min_coverage {
            return Err(Error::Coverage);
        }
        if hash(&mut src, bytes, &mut stop)? != input.sha256 {
            return Err(Error::Corrupt);
        }
        out.sync_all()?;
        let sha256 = hash(&mut out, bytes, &mut stop)?;
        drop(out);
        if stop() {
            return Err(Error::Cancelled);
        }
        fs::hard_link(&temp, output)?;
        Ok(Receipt {
            sha256,
            cells: n,
            covered,
        })
    })();
    let _ = fs::remove_file(temp);
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tile_halo_matches_monolithic() {
        let dir = std::env::temp_dir().join(format!("ovg-dtm-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let g = Grid {
            origin_x: 500000.,
            origin_y: 1200000.,
            gsd: 1.,
            width: 67,
            height: 65,
        };
        let mut z = vec![10f32; (g.width * g.height) as usize];
        for y in 30..35 {
            for x in 30..35 {
                z[y * 67 + x] = 15.;
            }
        }
        z[10] = f32::NAN;
        let b: Vec<u8> = z.iter().flat_map(|v| v.to_le_bytes()).collect();
        let src = dir.join("lower");
        fs::write(&src, &b).unwrap();
        let sha = format!("{:x}", Sha256::digest(&b));
        let raster = Raster {
            path: &src,
            sha256: &sha,
            grid: g,
            epsg: 32648,
            vertical_datum: "test",
        };
        let filter = pmf::Policy {
            max_radius: 4,
            initial_threshold_m: 0.2,
            slope: 0.1,
            max_threshold_m: 1.,
            max_work_bytes: 2 << 20,
            max_cell_passes: 1000000,
        };
        let out = dir.join("dtm");
        build(
            &raster,
            &out,
            Policy {
                filter,
                tile_side: 32,
                max_cells: 5000,
                max_tiles: 16,
                max_work_bytes: 2 << 20,
                max_output_bytes: 20000,
                max_cell_passes: 1000000,
                min_coverage: 0.5,
            },
            || false,
        )
        .unwrap();
        let expected: Vec<u8> = pmf::filter(g, &z, filter, || false)
            .unwrap()
            .elevations
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        assert_eq!(fs::read(out).unwrap(), expected);
        let _ = fs::remove_dir_all(dir);
    }
}
