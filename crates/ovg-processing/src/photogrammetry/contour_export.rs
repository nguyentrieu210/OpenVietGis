//! Contour polylines from a raw f32 elevation raster in row bands, stitched across
//! band boundaries, written as an ESRI Shapefile (PolyLine, field ELEV) and as an
//! optional simplified WGS 84 GeoJSON for project layers (UTM inputs only).
use super::{
    contours::{self, Segment},
    ortho::Grid,
};
use std::{
    collections::HashMap,
    fs::{File, OpenOptions},
    io::{BufWriter, Read, Seek, SeekFrom, Write},
    path::Path,
};

#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Contour(contours::Error),
    Io(std::io::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub elevation: f64,
    pub points: Vec<[f64; 2]>,
}
type Key = (u64, i64, i64);
fn key(elevation: f64, p: [f64; 2]) -> Key {
    // 0.1 mm grid absorbs last-bit differences between neighbouring cells.
    (
        elevation.to_bits(),
        (p[0] * 1e4).round() as i64,
        (p[1] * 1e4).round() as i64,
    )
}
/// Join polylines that share endpoints at the same elevation.
pub fn stitch(parts: Vec<Line>) -> Vec<Line> {
    let mut ends: HashMap<Key, Vec<usize>> = HashMap::new();
    for (i, l) in parts.iter().enumerate() {
        ends.entry(key(l.elevation, l.points[0]))
            .or_default()
            .push(i);
        ends.entry(key(l.elevation, *l.points.last().expect("non-empty")))
            .or_default()
            .push(i);
    }
    let mut used = vec![false; parts.len()];
    let mut out = Vec::new();
    for start in 0..parts.len() {
        if used[start] {
            continue;
        }
        used[start] = true;
        let e = parts[start].elevation;
        let mut pts = parts[start].points.clone();
        for forward in [true, false] {
            loop {
                let tip = if forward {
                    *pts.last().expect("non-empty")
                } else {
                    pts[0]
                };
                let Some(&j) = ends
                    .get(&key(e, tip))
                    .and_then(|v| v.iter().find(|&&j| !used[j]))
                else {
                    break;
                };
                used[j] = true;
                let mut next = parts[j].points.clone();
                if key(e, next[0]) != key(e, tip) {
                    next.reverse();
                }
                if forward {
                    pts.extend_from_slice(&next[1..]);
                } else {
                    next.reverse();
                    next.pop();
                    next.extend_from_slice(&pts);
                    pts = next;
                }
            }
        }
        out.push(Line {
            elevation: e,
            points: pts,
        });
    }
    out
}

/// Extract contours from `dem` (row-major LE f32 raw, `g`) band by band; lines are
/// final only when they do not touch the band's open lower boundary.
pub fn from_raw(
    dem: &Path,
    g: Grid,
    p: contours::Policy,
    sink: impl FnMut(Line) -> Result<(), Error>,
    stop: impl FnMut() -> bool,
) -> Result<u64, Error> {
    bands(
        dem,
        g,
        p,
        (4_000_000 / g.width.max(1)).clamp(2, 4096),
        sink,
        stop,
    )
}
fn bands(
    dem: &Path,
    g: Grid,
    p: contours::Policy,
    band: u32,
    mut sink: impl FnMut(Line) -> Result<(), Error>,
    mut stop: impl FnMut() -> bool,
) -> Result<u64, Error> {
    let row = u64::from(g.width) * 4;
    if g.width < 2 || g.height < 2 || std::fs::metadata(dem)?.len() != row * u64::from(g.height) {
        return Err(Error::Invalid);
    }

    let mut f = File::open(dem)?;
    let mut open: Vec<Line> = Vec::new();
    let mut written = 0u64;
    let mut y0 = 0u32;
    while y0 + 1 < g.height {
        if stop() {
            return Err(Error::Cancelled);
        }
        let rows = (g.height - y0).min(band + 1);
        let mut b = vec![0u8; (row * u64::from(rows)) as usize];
        f.seek(SeekFrom::Start(u64::from(y0) * row))?;
        f.read_exact(&mut b)?;
        let z: Vec<f32> = b
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes(c.try_into().expect("4 bytes")))
            .collect();
        drop(b);
        let sub = Grid {
            origin_y: g.origin_y - f64::from(y0) * g.gsd,
            height: rows,
            ..g
        };
        let mut parts = std::mem::take(&mut open);
        contours::extract(sub, &z, p, &mut stop, |s: Segment| {
            parts.push(Line {
                elevation: s.elevation_m,
                points: vec![s.a, s.b],
            });
            Ok(())
        })
        .map_err(|e| match e {
            contours::Error::Cancelled => Error::Cancelled,
            e => Error::Contour(e),
        })?;
        let last = y0 + rows - 1;
        let boundary = g.origin_y - (f64::from(last) + 0.5) * g.gsd;
        let more = last + 1 < g.height;
        for l in stitch(parts) {
            let touches = |q: &[f64; 2]| (q[1] - boundary).abs() < g.gsd * 1e-3;
            if more && (touches(&l.points[0]) || touches(l.points.last().expect("non-empty"))) {
                open.push(l);
            } else {
                written += 1;
                sink(l)?;
            }
        }
        y0 = last;
    }
    for l in open {
        written += 1;
        sink(l)?;
    }
    Ok(written)
}

/// Douglas-Peucker simplification keeping both ends.
pub fn simplify(points: &[[f64; 2]], tolerance: f64) -> Vec<[f64; 2]> {
    if points.len() < 3 || tolerance <= 0. {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    let mut stack = vec![(0, points.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        let (pa, pb) = (points[a], points[b]);
        let (dx, dy) = (pb[0] - pa[0], pb[1] - pa[1]);
        let len = dx.hypot(dy);
        let mut best = (0., a);
        for i in a + 1..b {
            let q = points[i];
            let d = if len == 0. {
                (q[0] - pa[0]).hypot(q[1] - pa[1])
            } else {
                ((q[0] - pa[0]) * dy - (q[1] - pa[1]) * dx).abs() / len
            };
            if d > best.0 {
                best = (d, i);
            }
        }
        if best.0 > tolerance {
            keep[best.1] = true;
            stack.push((a, best.1));
            stack.push((best.1, b));
        }
    }
    points
        .iter()
        .zip(keep)
        .filter(|(_, k)| *k)
        .map(|(p, _)| *p)
        .collect()
}

/// Streaming Shapefile (PolyLine) writer: `<stem>.shp/.shx/.dbf/.prj/.cpg`.
pub struct Shapefile {
    shp: BufWriter<File>,
    shx: BufWriter<File>,
    dbf: BufWriter<File>,
    words: u64,
    count: u32,
    bbox: [f64; 4],
}
fn header(code_len_words: u64, bbox: [f64; 4]) -> [u8; 100] {
    let mut h = [0u8; 100];
    h[..4].copy_from_slice(&9994i32.to_be_bytes());
    h[24..28].copy_from_slice(&(code_len_words as i32).to_be_bytes());
    h[28..32].copy_from_slice(&1000i32.to_le_bytes());
    h[32..36].copy_from_slice(&3i32.to_le_bytes());
    for (i, v) in bbox.iter().enumerate() {
        h[36 + i * 8..44 + i * 8].copy_from_slice(&v.to_le_bytes());
    }
    h
}
const DBF_HEADER: usize = 32 + 32 + 1;
const DBF_RECORD: usize = 1 + 12;
impl Shapefile {
    /// `dir/stem.*` must not exist. `wkt` goes to `.prj`.
    pub fn create(dir: &Path, stem: &str, wkt: &str) -> Result<Self, Error> {
        if stem.is_empty()
            || !stem
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(Error::Invalid);
        }
        let new = |ext: &str| {
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(dir.join(format!("{stem}.{ext}")))
        };
        new("prj")?.write_all(wkt.as_bytes())?;
        new("cpg")?.write_all(b"UTF-8")?;
        let mut s = Self {
            shp: BufWriter::new(new("shp")?),
            shx: BufWriter::new(new("shx")?),
            dbf: BufWriter::new(new("dbf")?),
            words: 50,
            count: 0,
            bbox: [
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ],
        };
        s.shp.write_all(&[0; 100])?;
        s.shx.write_all(&[0; 100])?;
        s.dbf.write_all(&[0; DBF_HEADER])?;
        Ok(s)
    }
    pub fn push(&mut self, l: &Line) -> Result<(), Error> {
        let n = l.points.len();
        if n < 2 || !l.elevation.is_finite() || l.points.iter().flatten().any(|v| !v.is_finite()) {
            return Err(Error::Invalid);
        }
        let content = 4 + 32 + 4 + 4 + 4 + 16 * n as u64;
        if self.words + 4 + content / 2 > i32::MAX as u64 || self.count == i32::MAX as u32 {
            return Err(Error::Limit);
        }
        let mut b = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for p in &l.points {
            b = [
                b[0].min(p[0]),
                b[1].min(p[1]),
                b[2].max(p[0]),
                b[3].max(p[1]),
            ];
        }
        self.bbox = [
            self.bbox[0].min(b[0]),
            self.bbox[1].min(b[1]),
            self.bbox[2].max(b[2]),
            self.bbox[3].max(b[3]),
        ];
        self.count += 1;
        self.shx.write_all(&(self.words as i32).to_be_bytes())?;
        self.shx.write_all(&((content / 2) as i32).to_be_bytes())?;
        self.shp.write_all(&(self.count as i32).to_be_bytes())?;
        self.shp.write_all(&((content / 2) as i32).to_be_bytes())?;
        self.shp.write_all(&3i32.to_le_bytes())?;
        for v in b {
            self.shp.write_all(&v.to_le_bytes())?;
        }
        self.shp.write_all(&1i32.to_le_bytes())?;
        self.shp.write_all(&(n as i32).to_le_bytes())?;
        self.shp.write_all(&0i32.to_le_bytes())?;
        for p in &l.points {
            self.shp.write_all(&p[0].to_le_bytes())?;
            self.shp.write_all(&p[1].to_le_bytes())?;
        }
        self.words += 4 + content / 2;
        let v = format!("{:>12.3}", l.elevation);
        if v.len() != 12 {
            return Err(Error::Limit);
        }
        self.dbf.write_all(b" ")?;
        self.dbf.write_all(v.as_bytes())?;
        Ok(())
    }
    /// Patch headers; returns the feature count.
    pub fn finish(mut self) -> Result<u32, Error> {
        if self.count == 0 {
            self.bbox = [0.; 4];
        }
        self.dbf.write_all(&[0x1a])?;
        let shx_words = 50 + 4 * u64::from(self.count);
        for (f, words) in [(&mut self.shp, self.words), (&mut self.shx, shx_words)] {
            f.seek(SeekFrom::Start(0))?;
            f.write_all(&header(words, self.bbox))?;
            f.flush()?;
            f.get_ref().sync_all()?;
        }
        let mut h = [0u8; DBF_HEADER];
        h[0] = 3;
        h[1..4].copy_from_slice(&[125, 1, 1]);
        h[4..8].copy_from_slice(&self.count.to_le_bytes());
        h[8..10].copy_from_slice(&(DBF_HEADER as u16).to_le_bytes());
        h[10..12].copy_from_slice(&(DBF_RECORD as u16).to_le_bytes());
        h[32..36].copy_from_slice(b"ELEV");
        h[43] = b'N';
        h[48] = 12;
        h[49] = 3;
        h[64] = 0x0d;
        self.dbf.seek(SeekFrom::Start(0))?;
        self.dbf.write_all(&h)?;
        self.dbf.flush()?;
        self.dbf.get_ref().sync_all()?;
        Ok(self.count)
    }
}

/// WGS 84 GeoJSON FeatureCollection for UTM lines: one MultiLineString feature
/// per elevation (`elevation` property), coordinates rounded to 1e-8 degree.
pub fn geojson_wgs84(lines: &[Line], epsg: u16, tolerance: f64) -> Result<String, Error> {
    let mut levels: Vec<(f64, Vec<Vec<[f64; 2]>>)> = Vec::new();
    for l in lines {
        let pts = simplify(&l.points, tolerance)
            .into_iter()
            .map(|p| {
                super::preview::lonlat(epsg, p[0], p[1])
                    .map(|q| q.map(|v| (v * 1e8).round() / 1e8))
                    .map_err(|_| Error::Invalid)
            })
            .collect::<Result<Vec<_>, _>>()?;
        match levels.iter_mut().find(|(e, _)| *e == l.elevation) {
            Some((_, parts)) => parts.push(pts),
            None => levels.push((l.elevation, vec![pts])),
        }
    }
    levels.sort_by(|a, b| a.0.total_cmp(&b.0));
    let features: Vec<_> = levels
        .into_iter()
        .map(|(e, parts)| {
            serde_json::json!({"type":"Feature","properties":{"elevation":e},
                "geometry":{"type":"MultiLineString","coordinates":parts}})
        })
        .collect();
    Ok(serde_json::json!({"type":"FeatureCollection","features":features}).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tmp() -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("ovg-contour-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&p).unwrap();
        p
    }
    #[test]
    fn cone_is_one_closed_ring_across_bands() {
        let d = tmp();
        let (w, h) = (40u32, 300u32);
        let g = Grid {
            origin_x: 500000.,
            origin_y: 1200000.,
            gsd: 1.,
            width: w,
            height: h,
        };
        let raw: Vec<u8> = (0..h)
            .flat_map(|y| {
                (0..w).map(move |x| 100. - (f64::from(x) - 20.3).hypot(f64::from(y) - 150.4))
            })
            .flat_map(|v| (v as f32).to_le_bytes())
            .collect();
        let dem = d.join("dtm.raw");
        std::fs::write(&dem, raw).unwrap();
        let p = contours::Policy {
            interval_m: 10.,
            base_m: 0.,
            max_cells: 16_000_000,
            max_levels: 100,
            max_segments: 1_000_000,
            max_work: 100_000_000,
        };
        let mut lines = Vec::new();
        // Small bands force the 90 m ring across band boundaries.

        let n = bands(
            &dem,
            g,
            p,
            16,
            |l| {
                lines.push(l);
                Ok(())
            },
            || false,
        )
        .unwrap();
        assert_eq!(n as usize, lines.len());
        let at90: Vec<_> = lines.iter().filter(|l| l.elevation == 90.).collect();
        assert_eq!(at90.len(), 1);
        let ring = &at90[0].points;
        assert_eq!(key(90., ring[0]), key(90., *ring.last().unwrap()));
        assert!(ring.len() > 20);
        let mut shp = Shapefile::create(&d, "contours", "PROJCS[]").unwrap();
        for l in &lines {
            shp.push(l).unwrap();
        }
        assert_eq!(shp.finish().unwrap() as usize, lines.len());
        let shp = std::fs::read(d.join("contours.shp")).unwrap();
        let shx = std::fs::read(d.join("contours.shx")).unwrap();
        let dbf = std::fs::read(d.join("contours.dbf")).unwrap();
        let words = i32::from_be_bytes(shp[24..28].try_into().unwrap()) as usize;
        assert_eq!(words * 2, shp.len());
        assert_eq!(shx.len(), 100 + 8 * lines.len());
        assert_eq!(dbf.len(), DBF_HEADER + DBF_RECORD * lines.len() + 1);
        assert_eq!(
            u32::from_le_bytes(dbf[4..8].try_into().unwrap()) as usize,
            lines.len()
        );
        let geo =
            geojson_wgs84(&at90.into_iter().cloned().collect::<Vec<_>>(), 32648, 0.5).unwrap();
        assert!(geo.contains("\"elevation\":90.0") && geo.contains("MultiLineString"));
        assert!(Shapefile::create(&d, "contours", "x").is_err());
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn stitch_and_simplify() {
        let l = |a: [f64; 2], b: [f64; 2]| Line {
            elevation: 1.,
            points: vec![a, b],
        };
        let s = stitch(vec![
            l([1., 0.], [2., 0.]),
            l([3., 0.], [2., 0.]),
            l([0., 0.], [1., 0.]),
        ]);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].points.len(), 4);
        assert_eq!(simplify(&s[0].points, 0.1).len(), 2);
    }
}
