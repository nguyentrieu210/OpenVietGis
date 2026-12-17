//! Streaming LAS 1.4 point data record format 7 writer (XYZ, RGB, class) with an
//! OGC WKT coordinate system VLR, plus a header reader for read-back checks.
//! [`compress`] adds a LASzip copy (laz-rs). The caller discards the files on any error.
use std::fs::{File, OpenOptions};
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

const HEADER: usize = 375;
const VLR_HEADER: usize = 54;
const RECORD: usize = 36;
pub const GROUND: u8 = 2;
pub const UNCLASSIFIED: u8 = 1;

#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Coordinate,
    Corrupt,
    Cancelled,
    Io(std::io::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Clone, Copy)]
pub struct Point {
    pub xyz: [f64; 3],
    pub rgb: [u16; 3],
    pub class: u8,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Receipt {
    pub points: u64,
    pub ground: u64,
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub bytes: u64,
}
fn put(b: &mut [u8], i: usize, v: &[u8]) {
    b[i..i + v.len()].copy_from_slice(v);
}
pub struct Writer<W: Write + Seek> {
    out: W,
    head: Vec<u8>,
    scale: f64,
    offset: [f64; 3],
    lo: [f64; 3],
    hi: [f64; 3],
    count: u64,
    ground: u64,
    batch: Vec<u8>,
}
impl<W: Write + Seek> Writer<W> {
    /// `out` must be empty. `wkt` is the horizontal CRS (see `product_crs::wkt`).
    pub fn new(mut out: W, wkt: &str, scale: f64, offset: [f64; 3]) -> Result<Self, Error> {
        if wkt.is_empty()
            || wkt.len() > 8192
            || wkt.bytes().any(|b| b == 0)
            || !scale.is_finite()
            || scale <= 0.
            || !offset.iter().all(|v| v.is_finite())
        {
            return Err(Error::Invalid);
        }
        if out.seek(SeekFrom::End(0))? != 0 {
            return Err(Error::Invalid);
        }
        let payload = wkt.len() + 1;
        let mut head = vec![0u8; HEADER + VLR_HEADER + payload];
        put(&mut head, 0, b"LASF");
        put(&mut head, 6, &16u16.to_le_bytes()); // global encoding: WKT CRS
        head[24] = 1;
        head[25] = 4;
        put(&mut head, 26, b"OpenVietGIS");
        put(&mut head, 58, b"OVG Photogrammetry");
        put(&mut head, 94, &(HEADER as u16).to_le_bytes());
        put(
            &mut head,
            96,
            &((HEADER + VLR_HEADER + payload) as u32).to_le_bytes(),
        );
        put(&mut head, 100, &1u32.to_le_bytes());
        head[104] = 7;
        put(&mut head, 105, &(RECORD as u16).to_le_bytes());
        for i in 0..3 {
            put(&mut head, 131 + i * 8, &scale.to_le_bytes());
            put(&mut head, 155 + i * 8, &offset[i].to_le_bytes());
        }
        let v = HEADER;
        put(&mut head, v + 2, b"LASF_Projection");
        put(&mut head, v + 18, &2112u16.to_le_bytes());
        put(&mut head, v + 20, &(payload as u16).to_le_bytes());
        put(&mut head, v + 22, b"OGC Coordinate System WKT");
        put(&mut head, v + VLR_HEADER, wkt.as_bytes());
        out.write_all(&head)?;
        Ok(Self {
            out,
            head,
            scale,
            offset,
            lo: [f64::INFINITY; 3],
            hi: [f64::NEG_INFINITY; 3],
            count: 0,
            ground: 0,
            batch: Vec::with_capacity(1 << 16),
        })
    }
    pub fn push(&mut self, p: Point) -> Result<(), Error> {
        let mut r = [0u8; RECORD];
        for i in 0..3 {
            let q = ((p.xyz[i] - self.offset[i]) / self.scale).round();
            if !q.is_finite() || q < f64::from(i32::MIN) || q > f64::from(i32::MAX) {
                return Err(Error::Coordinate);
            }
            let v = q * self.scale + self.offset[i];
            self.lo[i] = self.lo[i].min(v);
            self.hi[i] = self.hi[i].max(v);
            put(&mut r, i * 4, &(q as i32).to_le_bytes());
        }
        r[14] = 0x11; // return 1 of 1: photogrammetric surface point
        r[16] = p.class;
        for (i, c) in p.rgb.iter().enumerate() {
            put(&mut r, 30 + i * 2, &c.to_le_bytes());
        }
        self.batch.extend_from_slice(&r);
        if self.batch.len() >= (1 << 16) - RECORD {
            self.out.write_all(&self.batch)?;
            self.batch.clear();
        }
        self.count += 1;
        self.ground += u64::from(p.class == GROUND);
        Ok(())
    }
    pub fn finish(mut self) -> Result<(Receipt, W), Error> {
        if self.count == 0 {
            return Err(Error::Invalid);
        }
        self.out.write_all(&self.batch)?;
        for i in 0..3 {
            put(&mut self.head, 179 + i * 16, &self.hi[i].to_le_bytes());
            put(&mut self.head, 187 + i * 16, &self.lo[i].to_le_bytes());
        }
        put(&mut self.head, 247, &self.count.to_le_bytes());
        put(&mut self.head, 255, &self.count.to_le_bytes());
        let bytes = self.out.stream_position()?;
        self.out.seek(SeekFrom::Start(0))?;
        self.out.write_all(&self.head)?;
        self.out.flush()?;
        Ok((
            Receipt {
                points: self.count,
                ground: self.ground,
                min: self.lo,
                max: self.hi,
                bytes,
            },
            self.out,
        ))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Header {
    pub version: (u8, u8),
    pub format: u8,
    pub record_length: u16,
    pub points: u64,
    pub scale: [f64; 3],
    pub offset: [f64; 3],
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub wkt: String,
}
/// Read-back check of a file written by [`Writer`]: sizes agree with the count.
pub fn inspect(mut r: impl Read + Seek) -> Result<Header, Error> {
    let len = r.seek(SeekFrom::End(0))?;
    r.seek(SeekFrom::Start(0))?;
    let mut h = vec![0u8; HEADER + VLR_HEADER];
    r.read_exact(&mut h).map_err(|_| Error::Corrupt)?;
    let u16at = |i: usize| u16::from_le_bytes([h[i], h[i + 1]]);
    let u32at = |i: usize| u32::from_le_bytes(h[i..i + 4].try_into().expect("4"));
    let u64at = |i: usize| u64::from_le_bytes(h[i..i + 8].try_into().expect("8"));
    let f = |i: usize| f64::from_le_bytes(h[i..i + 8].try_into().expect("8"));
    if &h[..4] != b"LASF" || u16at(94) as usize != HEADER || u32at(100) != 1 {
        return Err(Error::Corrupt);
    }
    let points = u64at(247);
    let offset = u64::from(u32at(96));
    let record = u16at(105);
    if points
        .checked_mul(u64::from(record))
        .and_then(|n| n.checked_add(offset))
        != Some(len)
        || &h[HEADER + 2..HEADER + 17] != b"LASF_Projection"
        || u16at(HEADER + 18) != 2112
    {
        return Err(Error::Corrupt);
    }
    let n = u16at(HEADER + 20) as usize;
    if (HEADER + VLR_HEADER + n) as u64 != offset {
        return Err(Error::Corrupt);
    }
    let mut w = vec![0u8; n];
    r.read_exact(&mut w).map_err(|_| Error::Corrupt)?;
    let wkt = String::from_utf8(w.split(|b| *b == 0).next().unwrap_or(&[]).to_vec())
        .map_err(|_| Error::Corrupt)?;
    Ok(Header {
        version: (h[24], h[25]),
        format: h[104],
        record_length: record,
        points,
        scale: [f(131), f(139), f(147)],
        offset: [f(155), f(163), f(171)],
        min: [f(187), f(203), f(219)],
        max: [f(179), f(195), f(211)],
        wkt,
    })
}

const LAZ_BATCH: usize = 4096;

/// Streams a file written by [`Writer`] into a new LASzip file: the same header and WKT VLR,
/// point format 7 with the compression bit, and a LASzip VLR. Then decompresses it and
/// compares the header and every point with the LAS. Returns the LAZ size in bytes.
pub fn compress(las: &Path, laz: &Path, stop: impl Fn() -> bool) -> Result<u64, Error> {
    let mut src = BufReader::new(File::open(las)?);
    let h = inspect(&mut src)?;
    if h.format != 7 || usize::from(h.record_length) != RECORD || h.points == 0 {
        return Err(Error::Invalid);
    }
    // inspect checked that header + VLR + points * RECORD is the file length.
    let start = src.seek(SeekFrom::End(0))? - h.points * RECORD as u64;
    let mut head = vec![0u8; start as usize];
    src.seek(SeekFrom::Start(0))?;
    src.read_exact(&mut head)?;
    let vlr = laz::LazVlr::from_laz_items(
        laz::LazItemRecordBuilder::default_for_point_format_id(7, 0).map_err(|_| Error::Invalid)?,
    );
    let mut payload = Vec::new();
    vlr.write_to(&mut payload)?;
    let offset = head.len() + VLR_HEADER + payload.len();
    put(&mut head, 96, &(offset as u32).to_le_bytes());
    put(&mut head, 100, &2u32.to_le_bytes());
    head[104] = 7 | 0x80; // LASzip compressed point format 7
    let mut v = [0u8; VLR_HEADER];
    put(&mut v, 2, laz::LazVlr::USER_ID.as_bytes());
    put(&mut v, 18, &laz::LazVlr::RECORD_ID.to_le_bytes());
    put(&mut v, 20, &(payload.len() as u16).to_le_bytes());
    put(&mut v, 22, laz::LazVlr::DESCRIPTION.as_bytes());
    head.extend_from_slice(&v);
    head.extend_from_slice(&payload);

    let mut out = BufWriter::new(OpenOptions::new().write(true).create_new(true).open(laz)?);
    out.write_all(&head)?;
    let mut buf = vec![0u8; LAZ_BATCH * RECORD];
    let mut c = laz::LasZipCompressor::new(&mut out, vlr).map_err(|_| Error::Invalid)?;
    let mut left = h.points;
    while left > 0 {
        if stop() {
            return Err(Error::Cancelled);
        }
        let n = left.min(LAZ_BATCH as u64) as usize;
        src.read_exact(&mut buf[..n * RECORD])?;
        c.compress_many(&buf[..n * RECORD])?;
        left -= n as u64;
    }
    c.done()?;
    drop(c);
    out.into_inner().map_err(|e| e.into_error())?.sync_all()?;

    // Read-back. Only bytes 96..105 of the header (point offset, VLR count, format) may
    // differ from the LAS, so equal bytes prove the counts, bounds and WKT are kept.
    let mut z = BufReader::new(File::open(laz)?);
    let mut got = vec![0u8; offset];
    z.read_exact(&mut got).map_err(|_| Error::Corrupt)?;
    if got != head {
        return Err(Error::Corrupt);
    }
    let vlr = laz::LazVlr::from_buffer(&got[start as usize + VLR_HEADER..])
        .map_err(|_| Error::Corrupt)?;
    let mut d = laz::LasZipDecompressor::new(&mut z, vlr).map_err(|_| Error::Corrupt)?;
    src.seek(SeekFrom::Start(start))?;
    let mut want = vec![0u8; LAZ_BATCH * RECORD];
    let mut left = h.points;
    while left > 0 {
        if stop() {
            return Err(Error::Cancelled);
        }
        let n = (left.min(LAZ_BATCH as u64) as usize) * RECORD;
        src.read_exact(&mut want[..n])?;
        d.decompress_many(&mut buf[..n])
            .map_err(|_| Error::Corrupt)?;
        if buf[..n] != want[..n] {
            return Err(Error::Corrupt);
        }
        left -= (n / RECORD) as u64;
    }
    Ok(std::fs::metadata(laz)?.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    #[test]
    fn las14_round_trip() {
        let wkt = super::super::product_crs::wkt(9210).unwrap();
        let off = [500000., 1200000., 0.];
        let mut w = Writer::new(Cursor::new(Vec::new()), &wkt, 0.001, off).unwrap();
        w.push(Point {
            xyz: [500001.2344, 1200002.5, 10.25],
            rgb: [65535, 0, 257],
            class: GROUND,
        })
        .unwrap();
        w.push(Point {
            xyz: [500003., 1199999., 12.],
            rgb: [1, 2, 3],
            class: UNCLASSIFIED,
        })
        .unwrap();
        let (q, out) = w.finish().unwrap();
        assert_eq!((q.points, q.ground), (2, 1));
        let b = out.into_inner();
        assert_eq!(b.len() as u64, q.bytes);
        let h = inspect(Cursor::new(&b)).unwrap();
        assert_eq!(
            (h.version, h.format, h.record_length, h.points),
            ((1, 4), 7, 36, 2)
        );
        assert_eq!((h.scale, h.offset, h.wkt), ([0.001; 3], off, wkt.clone()));
        let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6);
        assert!(near(h.min, [500001.234, 1199999., 10.25]));
        assert!(near(h.max, [500003., 1200002.5, 12.]));
        assert_eq!(u16::from_le_bytes([b[6], b[7]]), 16);
        assert_eq!(u64::from_le_bytes(b[255..263].try_into().unwrap()), 2); // return 1 count
        let p = &b[b.len() - 72..];
        assert_eq!(i32::from_le_bytes(p[..4].try_into().unwrap()), 1234);
        assert_eq!((p[14], p[16]), (0x11, GROUND));
        assert_eq!(u16::from_le_bytes([p[30], p[31]]), 65535);
        assert_eq!(p[36 + 16], UNCLASSIFIED);
        let mut bad = Writer::new(Cursor::new(Vec::new()), &wkt, 0.001, off).unwrap();
        assert!(matches!(
            bad.push(Point {
                xyz: [1e12, 0., 0.],
                rgb: [0; 3],
                class: 1
            }),
            Err(Error::Coordinate)
        ));
        assert!(Writer::new(Cursor::new(vec![1u8]), &wkt, 0.001, off).is_err());
        assert!(inspect(Cursor::new(&b[..b.len() - 1])).is_err());
    }

    #[test]
    fn las14_laz_round_trip() {
        let dir = std::env::temp_dir().join(format!("ovg-laz-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let (las, laz) = (dir.join("DenseCloud.las"), dir.join("DenseCloud.laz"));
        let wkt = super::super::product_crs::wkt(32648).unwrap();
        let off = [580000., 2320000., 0.];
        let mut w = Writer::new(File::create(&las).unwrap(), &wkt, 0.001, off).unwrap();
        // More than one 50 000-point LASzip chunk and many batches.
        for i in 0..60_001u32 {
            let f = f64::from(i);
            w.push(Point {
                xyz: [
                    off[0] + (f * 0.37) % 250.,
                    off[1] + (f * 0.11) % 180.,
                    5. + f % 7.,
                ],
                rgb: [(i % 65536) as u16, (i * 7 % 65536) as u16, 300],
                class: if i % 3 == 0 { GROUND } else { UNCLASSIFIED },
            })
            .unwrap();
        }
        w.finish().unwrap();
        let bytes = compress(&las, &laz, || false).unwrap();
        let (a, b) = (std::fs::read(&las).unwrap(), std::fs::read(&laz).unwrap());
        assert_eq!(bytes, b.len() as u64);
        assert!(b.len() * 3 < a.len(), "{} vs {}", b.len(), a.len());
        assert_eq!(
            (b[104], u32::from_le_bytes(b[100..104].try_into().unwrap())),
            (0x87, 2)
        );
        let start = a.len() - 60_001 * RECORD;
        assert_eq!((&a[..96], &a[105..start]), (&b[..96], &b[105..start]));
        assert_eq!(&b[start + 2..start + 16], b"laszip encoded");
        // No overwrite; cancel stops before any point is written.
        assert!(matches!(compress(&las, &laz, || false), Err(Error::Io(_))));
        let c = dir.join("c.laz");
        assert!(matches!(compress(&las, &c, || true), Err(Error::Cancelled)));
        assert!(matches!(
            compress(&c, &dir.join("d.laz"), || false),
            Err(Error::Corrupt)
        ));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
