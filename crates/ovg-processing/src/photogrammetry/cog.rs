//! Pure-Rust tiled Cloud Optimized GeoTIFF writer and structural reader.
//! Deflate tiles, 2x internal overviews down to one tile, all IFDs before any
//! tile data, overview data before full resolution (GDAL COG layout). Rows are
//! pulled in tile-high bands; memory is one band per pyramid level.
use super::ortho::Grid;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

pub const TILE: u32 = 256;
const MAX_SIDE: u32 = 262_144;

#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Corrupt,
    Io(std::io::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// One Float32 band, NaN nodata.
    Float32,
    /// Four u8 bands, unassociated alpha (0 = no data).
    Rgba,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Receipt {
    pub width: u32,
    pub height: u32,
    pub levels: u8,
    pub bytes: u64,
    pub sha256: String,
    pub big_tiff: bool,
}

fn valid_grid(g: Grid) -> bool {
    g.width > 0
        && g.height > 0
        && g.width <= MAX_SIDE
        && g.height <= MAX_SIDE
        && g.gsd.is_finite()
        && g.gsd > 0.
        && g.origin_x.is_finite()
        && g.origin_y.is_finite()
}
fn level_sizes(w: u32, h: u32) -> Vec<(u32, u32)> {
    let mut v = vec![(w, h)];
    while let Some(&(w, h)) = v.last() {
        if w <= TILE && h <= TILE {
            break;
        }
        v.push((w.div_ceil(2), h.div_ceil(2)));
    }
    v
}
fn tiles(w: u32, h: u32) -> (u32, u32) {
    (w.div_ceil(TILE), h.div_ceil(TILE))
}

/// 2x2 box reduction; Float32 ignores NaN, RGBA averages only alpha>0 pixels.
fn reduce(kind: Kind, src: &[u8], w: usize, rows: usize, out: &mut Vec<u8>) {
    let ow = w.div_ceil(2);
    let oh = rows.div_ceil(2);
    out.clear();
    out.resize(ow * oh * 4, 0);
    for y in 0..oh {
        for x in 0..ow {
            let mut pix = [0usize; 4];
            let mut n = 0;
            for dy in 0..2 {
                for dx in 0..2 {
                    let (sx, sy) = (2 * x + dx, 2 * y + dy);
                    if sx < w && sy < rows {
                        pix[n] = (sy * w + sx) * 4;
                        n += 1;
                    }
                }
            }
            let o = (y * ow + x) * 4;
            match kind {
                Kind::Float32 => {
                    let (mut s, mut c) = (0f64, 0u32);
                    for &i in &pix[..n] {
                        let v = f32::from_le_bytes(src[i..i + 4].try_into().expect("4 bytes"));
                        if v.is_finite() {
                            s += f64::from(v);
                            c += 1;
                        }
                    }
                    let v = if c == 0 {
                        f32::NAN
                    } else {
                        (s / f64::from(c)) as f32
                    };
                    out[o..o + 4].copy_from_slice(&v.to_le_bytes());
                }
                Kind::Rgba => {
                    let (mut s, mut c) = ([0u32; 3], 0u32);
                    for &i in &pix[..n] {
                        if src[i + 3] > 0 {
                            for k in 0..3 {
                                s[k] += u32::from(src[i + k]);
                            }
                            c += 1;
                        }
                    }
                    if c > 0 {
                        for k in 0..3 {
                            out[o + k] = ((s[k] + c / 2) / c) as u8;
                        }
                        out[o + 3] = 255;
                    }
                }
            }
        }
    }
}

struct Level {
    width: u32,
    height: u32,
    file: BufWriter<File>,
    path: PathBuf,
    written: u64,
    /// (offset, length) inside this level's scratch file, row-major tile order.
    tiles: Vec<(u64, u64)>,
    pending: Vec<u8>,
    pending_rows: u32,
    next_row: u32,
}
impl Level {
    /// Cut a full-width band of `rows` (≤ TILE) rows into padded tiles.
    fn emit(&mut self, kind: Kind, band: &[u8], rows: u32) -> Result<(), Error> {
        let w = self.width as usize;
        let (nx, _) = tiles(self.width, self.height);
        let mut tile = vec![0u8; (TILE * TILE * 4) as usize];
        for tx in 0..nx as usize {
            let fill: [u8; 4] = match kind {
                Kind::Float32 => f32::NAN.to_le_bytes(),
                Kind::Rgba => [0; 4],
            };
            for p in tile.chunks_exact_mut(4) {
                p.copy_from_slice(&fill);
            }
            let x0 = tx * TILE as usize;
            let cols = (w - x0).min(TILE as usize);
            for r in 0..rows as usize {
                let s = (r * w + x0) * 4;
                let d = r * TILE as usize * 4;
                tile[d..d + cols * 4].copy_from_slice(&band[s..s + cols * 4]);
            }
            let z = miniz_oxide::deflate::compress_to_vec_zlib(&tile, 6);
            self.file.write_all(&z)?;
            self.tiles.push((self.written, z.len() as u64));
            self.written += z.len() as u64;
        }
        self.next_row += rows;
        Ok(())
    }
}

/// Write `output` (fresh path). `band(y0, rows, buf)` fills `rows` full-width rows
/// starting at `y0` (little-endian samples). `scratch` is a private existing directory.
/// `metadata` items go into GDAL_METADATA (e.g. vertical datum).
pub fn write(
    output: &Path,
    scratch: &Path,
    kind: Kind,
    g: Grid,
    epsg: u16,
    metadata: &[(&str, &str)],
    mut band: impl FnMut(u32, u32, &mut [u8]) -> Result<(), Error>,
    mut stop: impl FnMut() -> bool,
) -> Result<Receipt, Error> {
    if !valid_grid(g)
        || epsg == 0
        || epsg >= 32767
        || output.exists()
        || !scratch.is_dir()
        || metadata.len() > 32
        || metadata
            .iter()
            .any(|(k, v)| k.is_empty() || k.len() > 64 || v.len() > 1024)
    {
        return Err(Error::Invalid);
    }
    let sizes = level_sizes(g.width, g.height);
    let mut levels = Vec::with_capacity(sizes.len());
    for (i, &(width, height)) in sizes.iter().enumerate() {
        let path = scratch.join(format!("cog-level-{i}.bin"));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        levels.push(Level {
            width,
            height,
            file: BufWriter::with_capacity(1 << 20, file),
            path,
            written: 0,
            tiles: Vec::new(),
            pending: Vec::new(),
            pending_rows: 0,
            next_row: 0,
        });
    }
    let result = (|| {
        let w = g.width as usize;
        let mut buf = vec![0u8; w * TILE as usize * 4];
        let mut reduced = Vec::new();
        let mut y0 = 0;
        while y0 < g.height {
            if stop() {
                return Err(Error::Cancelled);
            }
            let rows = (g.height - y0).min(TILE);
            let slice = &mut buf[..w * rows as usize * 4];
            band(y0, rows, slice)?;
            if kind == Kind::Float32
                && slice
                    .chunks_exact(4)
                    .any(|b| f32::from_le_bytes(b.try_into().expect("4 bytes")).is_infinite())
            {
                return Err(Error::Invalid);
            }
            push(kind, &mut levels, 0, slice, rows, &mut reduced)?;
            y0 += rows;
        }
        // Flush partial bands upward; each level's last band may be short.
        for i in 1..levels.len() {
            if levels[i].pending_rows > 0 {
                let rows = levels[i].pending_rows;
                let data = std::mem::take(&mut levels[i].pending);
                levels[i].pending_rows = 0;
                push(kind, &mut levels, i, &data, rows, &mut reduced)?;
            }
        }
        for l in &mut levels {
            l.file.flush()?;
            let (nx, ny) = tiles(l.width, l.height);
            if l.next_row != l.height || l.tiles.len() != (nx * ny) as usize {
                return Err(Error::Corrupt);
            }
        }
        if stop() {
            return Err(Error::Cancelled);
        }
        assemble(output, kind, g, epsg, metadata, &levels)
    })();
    for l in levels {
        drop(l.file);
        let _ = fs::remove_file(&l.path);
    }
    if result.is_err() {
        let _ = fs::remove_file(output);
    }
    result
}

/// Emit a band at level `i` and feed its reduction to level `i + 1`.
fn push(
    kind: Kind,
    levels: &mut [Level],
    i: usize,
    data: &[u8],
    rows: u32,
    scratch: &mut Vec<u8>,
) -> Result<(), Error> {
    levels[i].emit(kind, data, rows)?;
    if i + 1 == levels.len() {
        return Ok(());
    }
    reduce(kind, data, levels[i].width as usize, rows as usize, scratch);
    let half = rows.div_ceil(2);
    let next = &mut levels[i + 1];
    next.pending.extend_from_slice(scratch);
    next.pending_rows += half;
    if next.pending_rows >= TILE {
        let rows = next.pending_rows;
        let data = std::mem::take(&mut next.pending);
        next.pending_rows = 0;
        debug_assert_eq!(rows, TILE);
        let mut s = Vec::new();
        push(kind, levels, i + 1, &data, rows, &mut s)?;
    }
    Ok(())
}

struct Entry {
    tag: u16,
    kind: u16,
    count: u64,
    data: Vec<u8>,
}
fn shorts(tag: u16, v: &[u16]) -> Entry {
    Entry {
        tag,
        kind: 3,
        count: v.len() as u64,
        data: v.iter().flat_map(|x| x.to_le_bytes()).collect(),
    }
}
fn longs(tag: u16, v: &[u64], big: bool) -> Entry {
    if big {
        Entry {
            tag,
            kind: 16,
            count: v.len() as u64,
            data: v.iter().flat_map(|x| x.to_le_bytes()).collect(),
        }
    } else {
        Entry {
            tag,
            kind: 4,
            count: v.len() as u64,
            data: v.iter().flat_map(|x| (*x as u32).to_le_bytes()).collect(),
        }
    }
}
fn doubles(tag: u16, v: &[f64]) -> Entry {
    Entry {
        tag,
        kind: 12,
        count: v.len() as u64,
        data: v.iter().flat_map(|x| x.to_le_bytes()).collect(),
    }
}
fn ascii(tag: u16, s: &str) -> Entry {
    let mut data = s.as_bytes().to_vec();
    data.push(0);
    Entry {
        tag,
        kind: 2,
        count: data.len() as u64,
        data,
    }
}
fn xml_escape(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '&' => "&amp;".into(),
            '<' => "&lt;".into(),
            '>' => "&gt;".into(),
            '"' => "&quot;".into(),
            c if c.is_control() => " ".into(),
            c => c.to_string(),
        })
        .collect()
}
fn entries(
    kind: Kind,
    g: Grid,
    epsg: u16,
    metadata: &[(&str, &str)],
    level: usize,
    l: &Level,
    offsets: &[u64],
    big: bool,
) -> Vec<Entry> {
    let spp: u16 = match kind {
        Kind::Float32 => 1,
        Kind::Rgba => 4,
    };
    let mut e = Vec::new();
    if level > 0 {
        e.push(longs(254, &[1], false));
    }
    e.push(longs(256, &[u64::from(l.width)], false));
    e.push(longs(257, &[u64::from(l.height)], false));
    e.push(shorts(
        258,
        &vec![if kind == Kind::Float32 { 32 } else { 8 }; spp as usize],
    ));
    e.push(shorts(259, &[8]));
    e.push(shorts(262, &[if kind == Kind::Float32 { 1 } else { 2 }]));
    e.push(shorts(277, &[spp]));
    e.push(shorts(284, &[1]));
    e.push(shorts(322, &[TILE as u16]));
    e.push(shorts(323, &[TILE as u16]));
    e.push(longs(324, offsets, big));
    e.push(longs(
        325,
        &l.tiles.iter().map(|t| t.1).collect::<Vec<_>>(),
        big,
    ));
    if kind == Kind::Rgba {
        e.push(shorts(338, &[2]));
    }
    e.push(shorts(
        339,
        &vec![if kind == Kind::Float32 { 3 } else { 1 }; spp as usize],
    ));
    if level == 0 {
        e.push(doubles(33550, &[g.gsd, g.gsd, 0.]));
        e.push(doubles(33922, &[0., 0., 0., g.origin_x, g.origin_y, 0.]));
        e.push(shorts(
            34735,
            &[
                1, 1, 0, 4, 1024, 0, 1, 1, 1025, 0, 1, 1, 3072, 0, 1, epsg, 3076, 0, 1, 9001,
            ],
        ));
        if !metadata.is_empty() {
            let mut x = String::from("<GDALMetadata>\n");
            for (k, v) in metadata {
                x.push_str(&format!(
                    "  <Item name=\"{}\">{}</Item>\n",
                    xml_escape(k),
                    xml_escape(v)
                ));
            }
            x.push_str("</GDALMetadata>");
            e.push(ascii(42112, &x));
        }
    }
    if kind == Kind::Float32 {
        e.push(ascii(42113, "nan"));
    }
    e
}
/// Serialized IFD length (entries + next pointer + out-of-line values).
fn ifd_len(e: &[Entry], big: bool) -> u64 {
    let (head, entry, inline) = if big { (8, 20, 8) } else { (2, 12, 4) };
    let mut n = head + entry * e.len() as u64 + inline;
    for x in e {
        if x.data.len() as u64 > inline {
            n += (x.data.len() as u64).next_multiple_of(2);
        }
    }
    n
}
fn ifd_bytes(e: &[Entry], start: u64, next: u64, big: bool) -> Vec<u8> {
    let (head, entry, inline) = if big { (8, 20, 8) } else { (2, 12, 4) };
    let mut out = Vec::new();
    let mut extra = Vec::new();
    let mut extra_at = start + head + entry * e.len() as u64 + inline;
    if big {
        out.extend((e.len() as u64).to_le_bytes());
    } else {
        out.extend((e.len() as u16).to_le_bytes());
    }
    for x in e {
        out.extend(x.tag.to_le_bytes());
        out.extend(x.kind.to_le_bytes());
        if big {
            out.extend(x.count.to_le_bytes());
        } else {
            out.extend((x.count as u32).to_le_bytes());
        }
        if x.data.len() as u64 <= inline {
            let mut v = x.data.clone();
            v.resize(inline as usize, 0);
            out.extend(v);
        } else {
            if big {
                out.extend(extra_at.to_le_bytes());
            } else {
                out.extend((extra_at as u32).to_le_bytes());
            }
            let mut v = x.data.clone();
            if v.len() % 2 == 1 {
                v.push(0);
            }
            extra_at += v.len() as u64;
            extra.extend(v);
        }
    }
    if big {
        out.extend(next.to_le_bytes());
    } else {
        out.extend((next as u32).to_le_bytes());
    }
    out.extend(extra);
    out
}
struct Hashing<W> {
    inner: W,
    hash: Sha256,
    n: u64,
}
impl<W: Write> Write for Hashing<W> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let k = self.inner.write(b)?;
        self.hash.update(&b[..k]);
        self.n += k as u64;
        Ok(k)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}
fn assemble(
    output: &Path,
    kind: Kind,
    g: Grid,
    epsg: u16,
    metadata: &[(&str, &str)],
    levels: &[Level],
) -> Result<Receipt, Error> {
    let data: u64 = levels.iter().map(|l| l.written).sum();
    let layout = |big: bool| -> (u64, Vec<u64>, Vec<u64>) {
        let mut at = if big { 16 } else { 8 };
        let mut ifds = Vec::new();
        for (i, l) in levels.iter().enumerate() {
            ifds.push(at);
            let zeros = vec![0; l.tiles.len()];
            at += ifd_len(&entries(kind, g, epsg, metadata, i, l, &zeros, big), big);
        }
        // Data: smallest overview first, full resolution last.
        let mut starts = vec![0; levels.len()];
        for i in (0..levels.len()).rev() {
            starts[i] = at;
            at += levels[i].written;
        }
        (at, ifds, starts)
    };
    let mut big = false;
    let (mut total, mut ifds, mut starts) = layout(false);
    if total > u64::from(u32::MAX) - 1024 {
        big = true;
        (total, ifds, starts) = layout(true);
    }
    debug_assert!(total >= data);
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)?;
    let mut out = Hashing {
        inner: BufWriter::with_capacity(1 << 20, file),
        hash: Sha256::new(),
        n: 0,
    };
    if big {
        out.write_all(b"II")?;
        out.write_all(&43u16.to_le_bytes())?;
        out.write_all(&8u16.to_le_bytes())?;
        out.write_all(&0u16.to_le_bytes())?;
        out.write_all(&ifds[0].to_le_bytes())?;
    } else {
        out.write_all(b"II")?;
        out.write_all(&42u16.to_le_bytes())?;
        out.write_all(&(ifds[0] as u32).to_le_bytes())?;
    }
    for (i, l) in levels.iter().enumerate() {
        let offsets: Vec<u64> = l.tiles.iter().map(|t| starts[i] + t.0).collect();
        let next = ifds.get(i + 1).copied().unwrap_or(0);
        let e = entries(kind, g, epsg, metadata, i, l, &offsets, big);
        if out.n != ifds[i] {
            return Err(Error::Corrupt);
        }
        out.write_all(&ifd_bytes(&e, ifds[i], next, big))?;
    }
    for i in (0..levels.len()).rev() {
        if out.n != starts[i] {
            return Err(Error::Corrupt);
        }
        let mut f = File::open(&levels[i].path)?;
        if std::io::copy(&mut f, &mut out)? != levels[i].written {
            return Err(Error::Corrupt);
        }
    }
    if out.n != total {
        return Err(Error::Corrupt);
    }
    out.flush()?;
    let file = out
        .inner
        .into_inner()
        .map_err(|e| Error::Io(e.into_error()))?;
    file.sync_all()?;
    Ok(Receipt {
        width: g.width,
        height: g.height,
        levels: levels.len() as u8,
        bytes: total,
        sha256: format!("{:x}", out.hash.finalize()),
        big_tiff: big,
    })
}

/// One parsed IFD of a COG.
#[derive(Debug, Clone)]
pub struct LevelInfo {
    pub width: u32,
    pub height: u32,
    pub offsets: Vec<u64>,
    pub counts: Vec<u64>,
}
#[derive(Debug, Clone)]
pub struct Info {
    pub kind: Kind,
    pub epsg: u16,
    pub origin_x: f64,
    pub origin_y: f64,
    pub gsd: f64,
    pub levels: Vec<LevelInfo>,
    pub metadata: String,
    pub nodata: Option<String>,
}

fn rd<R: Read>(r: &mut R, n: usize) -> Result<Vec<u8>, Error> {
    let mut b = vec![0; n];
    r.read_exact(&mut b).map_err(|_| Error::Corrupt)?;
    Ok(b)
}
fn uint(b: &[u8]) -> u64 {
    let mut v = [0u8; 8];
    v[..b.len()].copy_from_slice(b);
    u64::from_le_bytes(v)
}

/// Structural validation of a file written by [`write`]: IFDs first, overview
/// data before full resolution, tiles inside the file, georeferencing present.
pub fn inspect(path: &Path) -> Result<Info, Error> {
    let len = fs::metadata(path)?.len();
    let mut f = BufReader::new(File::open(path)?);
    let h = rd(&mut f, 8)?;
    if &h[..2] != b"II" {
        return Err(Error::Corrupt);
    }
    let big = match u16::from_le_bytes([h[2], h[3]]) {
        42 => false,
        43 if h[4..8] == [8, 0, 0, 0] => true,
        _ => return Err(Error::Corrupt),
    };
    let mut next = if big {
        uint(&rd(&mut f, 8)?)
    } else {
        uint(&h[4..8])
    };
    let (head, entry, inline) = if big {
        (8, 20, 8usize)
    } else {
        (2, 12, 4usize)
    };
    let mut levels = Vec::new();
    let mut ifd_end = 0u64;
    let mut info: Option<Info> = None;
    while next != 0 {
        if levels.len() > 32 || next >= len {
            return Err(Error::Corrupt);
        }
        f.seek(SeekFrom::Start(next))?;
        let n = uint(&rd(&mut f, head)?);
        if n == 0 || n > 64 {
            return Err(Error::Corrupt);
        }
        let raw = rd(&mut f, entry * n as usize + inline)?;
        let mut tags = std::collections::BTreeMap::new();
        for i in 0..n as usize {
            let e = &raw[i * entry..(i + 1) * entry];
            let tag = u16::from_le_bytes([e[0], e[1]]);
            let kind = u16::from_le_bytes([e[2], e[3]]);
            let count = if big { uint(&e[4..12]) } else { uint(&e[4..8]) };
            let size: u64 = match kind {
                1 | 2 => 1,
                3 => 2,
                4 => 4,
                12 | 16 => 8,
                _ => return Err(Error::Corrupt),
            };
            let bytes = size.checked_mul(count).ok_or(Error::Corrupt)?;
            if bytes > 64 << 20 {
                return Err(Error::Corrupt);
            }
            let value = &e[if big { 12 } else { 8 }..];
            let data = if bytes <= inline as u64 {
                value[..bytes as usize].to_vec()
            } else {
                let at = uint(value);
                if at.checked_add(bytes).is_none_or(|end| end > len) {
                    return Err(Error::Corrupt);
                }
                ifd_end = ifd_end.max(at + bytes);
                let here = f.stream_position()?;
                f.seek(SeekFrom::Start(at))?;
                let d = rd(&mut f, bytes as usize)?;
                f.seek(SeekFrom::Start(here))?;
                d
            };
            let values: Vec<u64> = match kind {
                3 => data.chunks_exact(2).map(uint).collect(),
                4 => data.chunks_exact(4).map(uint).collect(),
                16 => data.chunks_exact(8).map(uint).collect(),
                _ => vec![],
            };
            tags.insert(tag, (kind, data, values));
        }
        ifd_end = ifd_end.max(next + (head + entry * n as usize + inline) as u64);
        next = uint(&raw[entry * n as usize..]);
        let get = |t: u16| tags.get(&t).map(|v| &v.2).ok_or(Error::Corrupt);
        let one = |t: u16| get(t).and_then(|v| v.first().copied().ok_or(Error::Corrupt));
        if one(259)? != 8 || one(322)? != u64::from(TILE) || one(323)? != u64::from(TILE) {
            return Err(Error::Corrupt);
        }
        let l = LevelInfo {
            width: one(256)? as u32,
            height: one(257)? as u32,
            offsets: get(324)?.clone(),
            counts: get(325)?.clone(),
        };
        let (nx, ny) = tiles(l.width, l.height);
        if l.offsets.len() != (nx * ny) as usize || l.counts.len() != l.offsets.len() {
            return Err(Error::Corrupt);
        }
        if levels.is_empty() {
            let kind = match (one(277)?, one(339)?, get(258)?.as_slice()) {
                (1, 3, [32]) => Kind::Float32,
                (4, 1, [8, 8, 8, 8]) => Kind::Rgba,
                _ => return Err(Error::Corrupt),
            };
            let d = |t: u16| -> Result<Vec<f64>, Error> {
                let (k, b, _) = tags.get(&t).ok_or(Error::Corrupt)?;
                if *k != 12 {
                    return Err(Error::Corrupt);
                }
                Ok(b.chunks_exact(8)
                    .map(|c| f64::from_le_bytes(c.try_into().expect("8 bytes")))
                    .collect())
            };
            let scale = d(33550)?;
            let tie = d(33922)?;
            let keys = get(34735)?;
            if scale.len() != 3 || tie.len() != 6 || scale[0] != scale[1] || keys.len() < 4 {
                return Err(Error::Corrupt);
            }
            let epsg = keys[4..]
                .chunks_exact(4)
                .find(|k| k[0] == 3072)
                .map(|k| k[3] as u16)
                .ok_or(Error::Corrupt)?;
            let text = |t: u16| {
                tags.get(&t).map(|v| {
                    String::from_utf8_lossy(&v.1)
                        .trim_end_matches('\0')
                        .to_owned()
                })
            };
            info = Some(Info {
                kind,
                epsg,
                origin_x: tie[3],
                origin_y: tie[4],
                gsd: scale[0],
                levels: vec![],
                metadata: text(42112).unwrap_or_default(),
                nodata: text(42113),
            });
        } else if one(254)? != 1 {
            return Err(Error::Corrupt);
        }
        levels.push(l);
    }
    let mut info = info.ok_or(Error::Corrupt)?;
    // Layout: every IFD byte precedes tile data; level k+1 data precedes level k.
    let mut prev_start = len;
    for (i, l) in levels.iter().enumerate() {
        if i > 0 && (l.width != levels[i - 1].width.div_ceil(2)) {
            return Err(Error::Corrupt);
        }
        let start = *l.offsets.iter().min().ok_or(Error::Corrupt)?;
        for (o, c) in l.offsets.iter().zip(&l.counts) {
            if *c == 0 || o.checked_add(*c).is_none_or(|e| e > prev_start) || *o < ifd_end {
                return Err(Error::Corrupt);
            }
        }
        prev_start = start;
    }
    info.levels = levels;
    Ok(info)
}

/// Decode one tile (row-major index) of `level`; TILE×TILE pixels, 4 bytes each.
pub fn read_tile(path: &Path, info: &Info, level: usize, index: usize) -> Result<Vec<u8>, Error> {
    let l = info.levels.get(level).ok_or(Error::Invalid)?;
    let (o, c) = (
        *l.offsets.get(index).ok_or(Error::Invalid)?,
        l.counts[index],
    );
    if c > 16 << 20 {
        return Err(Error::Corrupt);
    }
    let mut f = File::open(path)?;
    f.seek(SeekFrom::Start(o))?;
    let z = rd(&mut f, c as usize)?;
    let t = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&z, (TILE * TILE * 4) as usize)
        .map_err(|_| Error::Corrupt)?;
    if t.len() != (TILE * TILE * 4) as usize {
        return Err(Error::Corrupt);
    }
    Ok(t)
}

/// Decode a whole `level`, row-major, 4 bytes per pixel (at most 64 Mpx).
pub fn read_level(path: &Path, info: &Info, level: usize) -> Result<Vec<u8>, Error> {
    let l = info.levels.get(level).ok_or(Error::Invalid)?;
    let (w, h, t) = (l.width as usize, l.height as usize, TILE as usize);
    if w * h > 64 << 20 {
        return Err(Error::Invalid);
    }
    let across = w.div_ceil(t);
    let mut out = vec![0u8; w * h * 4];
    for i in 0..l.offsets.len() {
        let tile = read_tile(path, info, level, i)?;
        let (x0, y0) = (i % across * t, i / across * t);
        let n = t.min(w.saturating_sub(x0)) * 4;
        for r in 0..t.min(h.saturating_sub(y0)) {
            let o = ((y0 + r) * w + x0) * 4;
            out[o..o + n].copy_from_slice(&tile[r * t * 4..r * t * 4 + n]);
        }
    }
    Ok(out)
}
/// Stream a row-major little-endian f32 raw raster (`dem.raw` layout) as bands.
pub fn raw_f32_bands(
    path: &Path,
    g: Grid,
) -> Result<impl FnMut(u32, u32, &mut [u8]) -> Result<(), Error>, Error> {
    let expected = u64::from(g.width) * u64::from(g.height) * 4;
    let m = fs::symlink_metadata(path)?;
    if !m.file_type().is_file() || m.len() != expected {
        return Err(Error::Corrupt);
    }
    let mut f = BufReader::with_capacity(1 << 20, File::open(path)?);
    let row = u64::from(g.width) * 4;
    Ok(move |y0: u32, rows: u32, buf: &mut [u8]| {
        if buf.len() as u64 != u64::from(rows) * row {
            return Err(Error::Invalid);
        }
        f.seek(SeekFrom::Start(u64::from(y0) * row))?;
        f.read_exact(buf).map_err(|_| Error::Corrupt)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn grid(w: u32, h: u32) -> Grid {
        Grid {
            origin_x: 500000.,
            origin_y: 1200000.,
            gsd: 0.5,
            width: w,
            height: h,
        }
    }
    fn tmp() -> PathBuf {
        let p = std::env::temp_dir().join(format!("ovg-cog-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&p).unwrap();
        p
    }
    #[test]
    fn float_cog_round_trip_with_overviews() {
        let d = tmp();
        let g = grid(600, 300);
        let out = d.join("dsm.tif");
        let value = |x: u32, y: u32| {
            if x == 5 && y == 7 {
                f32::NAN
            } else {
                (x + 1000 * y) as f32
            }
        };
        let r = write(
            &out,
            &d,
            Kind::Float32,
            g,
            9210,
            &[("VERTICAL_DATUM", "Hon Dau <1972>")],
            |y0, rows, buf| {
                for r in 0..rows {
                    for x in 0..g.width {
                        let i = ((r * g.width + x) * 4) as usize;
                        buf[i..i + 4].copy_from_slice(&value(x, y0 + r).to_le_bytes());
                    }
                }
                Ok(())
            },
            || false,
        )
        .unwrap();
        assert_eq!((r.levels, r.big_tiff), (3, false));
        assert_eq!(r.bytes, fs::metadata(&out).unwrap().len());
        let i = inspect(&out).unwrap();
        assert_eq!((i.kind, i.epsg, i.gsd), (Kind::Float32, 9210, 0.5));
        assert_eq!((i.origin_x, i.origin_y), (500000., 1200000.));
        assert_eq!(i.nodata.as_deref(), Some("nan"));
        assert!(i.metadata.contains("Hon Dau &lt;1972&gt;"));
        let dims: Vec<_> = i.levels.iter().map(|l| (l.width, l.height)).collect();
        assert_eq!(dims, [(600, 300), (300, 150), (150, 75)]);
        // Tile (col 2,row 1) of level 0 covers x 512.., y 256..; padded with NaN.
        let t = read_tile(&out, &i, 0, 3 + 2).unwrap();
        let px = |t: &[u8], x: usize, y: usize| {
            f32::from_le_bytes(t[(y * 256 + x) * 4..][..4].try_into().unwrap())
        };
        assert_eq!(px(&t, 3, 4), value(515, 260));
        assert!(px(&t, 100, 4).is_nan());
        assert!(px(&t, 3, 50).is_nan());
        let t0 = read_tile(&out, &i, 0, 0).unwrap();
        assert!(px(&t0, 5, 7).is_nan());
        // Overview ignores NaN: block (4..6, 6..8) has 3 finite values.
        let o = read_tile(&out, &i, 1, 0).unwrap();
        let expect = (value(4, 6) + value(4, 7) + value(5, 6)) / 3.;
        assert!((px(&o, 2, 3) - expect).abs() < 1e-3);
        let all = read_level(&out, &i, 0).unwrap();
        let at = |x: usize, y: usize| {
            f32::from_le_bytes(all[(y * 600 + x) * 4..][..4].try_into().unwrap())
        };
        assert_eq!(all.len(), 600 * 300 * 4);
        assert_eq!(
            (at(515, 260), at(599, 299)),
            (value(515, 260), value(599, 299))
        );
        assert!(at(5, 7).is_nan());
        fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn rgba_cog_and_refusals() {
        let d = tmp();
        let g = grid(257, 2);
        let out = d.join("ortho.tif");
        let r = write(
            &out,
            &d,
            Kind::Rgba,
            g,
            32648,
            &[],
            |_, rows, buf| {
                for (i, p) in buf.chunks_exact_mut(4).enumerate() {
                    p.copy_from_slice(&[i as u8, 2, 3, if i % 2 == 0 { 255 } else { 0 }]);
                }
                assert_eq!(rows, 2);
                Ok(())
            },
            || false,
        )
        .unwrap();
        assert_eq!(r.levels, 2);
        let i = inspect(&out).unwrap();
        assert_eq!((i.kind, i.epsg, i.levels.len()), (Kind::Rgba, 32648, 2));
        let o = read_tile(&out, &i, 1, 0).unwrap();
        // 2x2 block: valid (0,0) with R=0 and (1,1) with R=258 as u8 = 2.
        assert_eq!(&o[..4], &[1, 2, 3, 255]);
        // Existing output and cancellation are refused; scratch is cleaned.
        assert!(matches!(
            write(
                &out,
                &d,
                Kind::Rgba,
                g,
                32648,
                &[],
                |_, _, _| Ok(()),
                || false
            ),
            Err(Error::Invalid)
        ));
        let other = d.join("cancel.tif");
        assert!(matches!(
            write(
                &other,
                &d,
                Kind::Rgba,
                g,
                32648,
                &[],
                |_, _, _| Ok(()),
                || true
            ),
            Err(Error::Cancelled)
        ));
        assert!(!other.exists());
        let left: Vec<_> = fs::read_dir(&d).unwrap().collect();
        assert_eq!(left.len(), 1);
        // A truncated file fails structural validation.
        let bytes = fs::read(&out).unwrap();
        let cut = d.join("cut.tif");
        fs::write(&cut, &bytes[..bytes.len() - 10]).unwrap();
        assert!(inspect(&cut).is_err());
        fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn raw_bands_reader_checks_size() {
        let d = tmp();
        let p = d.join("dem.raw");
        let g = grid(3, 2);
        fs::write(
            &p,
            (0..6)
                .flat_map(|v| (v as f32).to_le_bytes())
                .collect::<Vec<_>>(),
        )
        .unwrap();
        let mut b = raw_f32_bands(&p, g).unwrap();
        let mut buf = vec![0; 12];
        b(1, 1, &mut buf).unwrap();
        assert_eq!(f32::from_le_bytes(buf[..4].try_into().unwrap()), 3.);
        assert!(raw_f32_bands(&p, grid(4, 2)).is_err());
        fs::remove_dir_all(d).unwrap();
    }
}
