//! Reference LAS 1.2 point format 2 encoder, projected metre coordinates.
//! Uncompressed LAS, not LAZ or COPC. CRS and vertical datum must be host qualified.
use super::depth::Point;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
    CoordinateOverflow,
}
const HEADER: usize = 227;
const VLR: usize = 54 + 40;
const OFFSET: usize = HEADER + VLR;
const RECORD: usize = 26;
fn put(b: &mut [u8], i: usize, v: &[u8]) {
    b[i..i + v.len()].copy_from_slice(v);
}
fn text(b: &mut [u8], i: usize, n: usize, s: &str) {
    let len = n.min(s.len());
    put(b, i, &s.as_bytes()[..len]);
}
fn quantize(x: f64, offset: f64, scale: f64) -> Result<i32, Error> {
    let q = ((x - offset) / scale).round();
    if !q.is_finite() || q < i32::MIN as f64 || q > i32::MAX as f64 {
        return Err(Error::CoordinateOverflow);
    }
    Ok(q as i32)
}
fn header(count: u32, epsg: u16, scale: [f64; 3], offset: [f64; 3]) -> Vec<u8> {
    let mut out = vec![0u8; OFFSET];
    put(&mut out, 0, b"LASF");
    out[24] = 1;
    out[25] = 2;
    text(&mut out, 26, 32, "OpenVietGIS");
    text(&mut out, 58, 32, "OVG Photogrammetry");
    put(&mut out, 94, &(HEADER as u16).to_le_bytes());
    put(&mut out, 96, &(OFFSET as u32).to_le_bytes());
    put(&mut out, 100, &1u32.to_le_bytes());
    out[104] = 2;
    put(&mut out, 105, &(RECORD as u16).to_le_bytes());
    put(&mut out, 107, &count.to_le_bytes());
    put(&mut out, 111, &count.to_le_bytes());
    for i in 0..3 {
        put(&mut out, 131 + i * 8, &scale[i].to_le_bytes());
        put(&mut out, 155 + i * 8, &offset[i].to_le_bytes());
    }
    // GeoTIFF GeoKeyDirectoryTag VLR: projected, PixelIsPoint, EPSG, metres.
    text(&mut out, HEADER + 2, 16, "LASF_Projection");
    put(&mut out, HEADER + 18, &34735u16.to_le_bytes());
    put(&mut out, HEADER + 20, &40u16.to_le_bytes());
    text(&mut out, HEADER + 22, 32, "GeoKeyDirectoryTag");
    for (i, k) in [
        1u16, 1, 0, 4, 1024, 0, 1, 1, 1025, 0, 1, 2, 3072, 0, 1, epsg, 3076, 0, 1, 9001,
    ]
    .into_iter()
    .enumerate()
    {
        put(&mut out, HEADER + 54 + i * 2, &k.to_le_bytes());
    }
    out
}
fn row(
    xyz: [f64; 3],
    rgb: Option<[u8; 3]>,
    scale: [f64; 3],
    offset: [f64; 3],
    lo: &mut [f64; 3],
    hi: &mut [f64; 3],
) -> Result<[u8; RECORD], Error> {
    if !xyz.iter().all(|v| v.is_finite()) {
        return Err(Error::Invalid);
    }
    let mut row = [0u8; RECORD];
    for i in 0..3 {
        let q = quantize(xyz[i], offset[i], scale[i])?;
        let v = f64::from(q) * scale[i] + offset[i];
        if !v.is_finite() {
            return Err(Error::CoordinateOverflow);
        }
        lo[i] = lo[i].min(v);
        hi[i] = hi[i].max(v);
        put(&mut row, i * 4, &q.to_le_bytes());
    }
    // Photogrammetric points: no measured LiDAR return/intensity.
    row[14] = 9;
    row[15] = 1;
    if let Some(rgb) = rgb {
        for (i, v) in rgb.into_iter().enumerate() {
            put(&mut row, 20 + i * 2, &(u16::from(v) * 257).to_le_bytes());
        }
    }
    Ok(row)
}
fn finish_header(out: &mut [u8], lo: [f64; 3], hi: [f64; 3]) {
    for i in 0..3 {
        put(out, 179 + i * 16, &hi[i].to_le_bytes());
        put(out, 187 + i * 16, &lo[i].to_le_bytes());
    }
}

pub fn encode(
    points: &[Point],
    epsg: u16,
    scale: f64,
    offset: [f64; 3],
    max_bytes: u64,
) -> Result<Vec<u8>, Error> {
    if points.is_empty()
        || epsg == 0
        || epsg >= 32767
        || !scale.is_finite()
        || scale <= 0.
        || !offset.iter().all(|x| x.is_finite())
    {
        return Err(Error::Invalid);
    }
    let len = points
        .len()
        .checked_mul(RECORD)
        .and_then(|n| n.checked_add(OFFSET))
        .ok_or(Error::Limit)?;
    if points.len() > 5_000_000 || len as u64 > max_bytes || len > 256 * 1024 * 1024 {
        return Err(Error::Limit);
    }
    let mut out = header(points.len() as u32, epsg, [scale; 3], offset);
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    out.reserve(len - OFFSET);
    for p in points {
        if !p.xyz.iter().all(|v| v.is_finite())
            || !p.confidence.is_finite()
            || !(0.0..=1.0).contains(&p.confidence)
        {
            return Err(Error::Invalid);
        }
        out.extend(row(p.xyz, p.rgb, [scale; 3], offset, &mut lo, &mut hi)?);
    }
    finish_header(&mut out, lo, hi);
    Ok(out)
}

/// Streaming fused-cloud export. The caller supplies an empty private seekable
/// writer (e.g. create_new file), and must discard it on ANY error. No full
/// point array is allocated; header counts/bounds are back-patched only after
/// every input row passes validation.
#[derive(Debug)]
pub enum StreamError {
    Invalid,
    Limit,
    Cancelled,
    Coordinate(Error),
    Cloud(super::fused_ply::Error),
    Io(std::io::Error),
}
impl From<std::io::Error> for StreamError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StreamReceipt {
    pub points: u64,
    pub bytes: u64,
    pub min: [f64; 3],
    pub max: [f64; 3],
}
pub fn write_fused(
    reader: impl std::io::Read,
    mut output: impl std::io::Write + std::io::Seek,
    cloud: super::fused_ply::Policy,
    alignment: super::colmap_model::Alignment,
    expected_count: u64,
    epsg: u16,
    scale: f64,
    offset: [f64; 3],
    max_bytes: u64,
    mut stop: impl FnMut() -> bool,
) -> Result<StreamReceipt, StreamError> {
    use std::io::SeekFrom;
    if expected_count == 0
        || expected_count > u32::MAX as u64
        || expected_count > cloud.max_points
        || !((32601..=32660).contains(&epsg) || (32701..=32760).contains(&epsg))
        || !scale.is_finite()
        || scale <= 0.
        || !offset.iter().all(|v| v.is_finite())
        || !super::cloud_dsm::valid_alignment(alignment)
    {
        return Err(StreamError::Invalid);
    }
    let bytes = expected_count
        .checked_mul(RECORD as u64)
        .and_then(|n| n.checked_add(OFFSET as u64))
        .filter(|n| *n <= max_bytes)
        .ok_or(StreamError::Limit)?;
    if stop() {
        return Err(StreamError::Cancelled);
    }
    if output.seek(SeekFrom::End(0))? != 0 {
        return Err(StreamError::Invalid);
    }
    let mut head = header(expected_count as u32, epsg, [scale; 3], offset);
    output.write_all(&head)?;
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    let mut count = 0u64;
    let mut deferred = None;
    // Buffer only a fixed number of LAS records for efficient disk IO.
    let mut batch = Vec::with_capacity(64 * 1024);
    let summary = super::fused_ply::visit_rgb(reader, cloud, &mut stop, |xyz, rgb| {
        if count >= expected_count {
            return Err(super::fused_ply::Error::Limit);
        }
        let xyz = std::array::from_fn(|i| {
            alignment.offset[i]
                + alignment.scale
                    * (0..3)
                        .map(|j| alignment.rotation[i][j] * xyz[j])
                        .sum::<f64>()
        });
        let record = match row(xyz, Some(rgb), [scale; 3], offset, &mut lo, &mut hi) {
            Ok(v) => v,
            Err(e) => {
                deferred = Some(StreamError::Coordinate(e));
                return Err(super::fused_ply::Error::Invalid);
            }
        };
        batch.extend(record);
        if batch.len() >= 64 * 1024 - RECORD {
            if let Err(e) = output.write_all(&batch) {
                deferred = Some(StreamError::Io(e));
                return Err(super::fused_ply::Error::Invalid);
            }
            batch.clear();
        }
        count += 1;
        Ok(())
    });
    if let Some(e) = deferred {
        return Err(e);
    }
    let summary = summary.map_err(|e| {
        if matches!(e, super::fused_ply::Error::Cancelled) {
            StreamError::Cancelled
        } else {
            StreamError::Cloud(e)
        }
    })?;
    if count != expected_count || summary.count != expected_count {
        return Err(StreamError::Invalid);
    }
    if stop() {
        return Err(StreamError::Cancelled);
    }
    output.write_all(&batch)?;
    finish_header(&mut head, lo, hi);
    output.seek(SeekFrom::Start(0))?;
    output.write_all(&head)?;
    output.flush()?;
    if output.seek(SeekFrom::End(0))? != bytes {
        return Err(StreamError::Invalid);
    }
    if stop() {
        return Err(StreamError::Cancelled);
    }
    Ok(StreamReceipt {
        points: count,
        bytes,
        min: lo,
        max: hi,
    })
}

/// A surveyed LiDAR point carried into LAS 1.2 format 2 with its attributes.
#[derive(Debug, Clone, Copy)]
pub struct SurveyPoint {
    pub xyz: [f64; 3],
    pub intensity: u16,
    pub return_number: u8,
    pub returns: u8,
    pub class: u8,
    pub synthetic: bool,
    pub key_point: bool,
    pub withheld: bool,
    pub rgb: Option<[u16; 3]>,
}
/// Streaming writer for surveyed points. Point and per-return counts and
/// bounds are back-patched by `finish`; the caller discards the file on error.
pub struct SurveyWriter<W: std::io::Write + std::io::Seek> {
    out: W,
    head: Vec<u8>,
    scale: [f64; 3],
    offset: [f64; 3],
    lo: [f64; 3],
    hi: [f64; 3],
    count: u64,
    by_return: [u64; 5],
    batch: Vec<u8>,
}
impl<W: std::io::Write + std::io::Seek> SurveyWriter<W> {
    /// Per-axis `scale`/`offset`: pass the source header's so every source point fits i32.
    pub fn new(
        mut out: W,
        epsg: u16,
        scale: [f64; 3],
        offset: [f64; 3],
    ) -> Result<Self, StreamError> {
        if epsg == 0
            || epsg >= 32767
            || !scale.iter().all(|v| v.is_finite() && *v > 0.)
            || !offset.iter().all(|v| v.is_finite())
        {
            return Err(StreamError::Invalid);
        }
        if out.seek(std::io::SeekFrom::End(0))? != 0 {
            return Err(StreamError::Invalid);
        }
        let head = header(0, epsg, scale, offset);
        out.write_all(&head)?;
        Ok(Self {
            out,
            head,
            scale,
            offset,
            lo: [f64::INFINITY; 3],
            hi: [f64::NEG_INFINITY; 3],
            count: 0,
            by_return: [0; 5],
            batch: Vec::with_capacity(64 * 1024),
        })
    }
    pub fn push(&mut self, p: SurveyPoint) -> Result<(), StreamError> {
        // Format 2 has 3-bit return fields and a 5-bit class.
        if p.return_number > 7 || p.returns > 7 || p.class > 31 {
            return Err(StreamError::Invalid);
        }
        if self.count >= u64::from(u32::MAX) {
            return Err(StreamError::Limit);
        }
        let mut r = row(
            p.xyz,
            None,
            self.scale,
            self.offset,
            &mut self.lo,
            &mut self.hi,
        )
        .map_err(StreamError::Coordinate)?;
        put(&mut r, 12, &p.intensity.to_le_bytes());
        r[14] = p.return_number | p.returns << 3;
        // Byte 15: class in bits 0-4, then the synthetic, key-point and withheld flags.
        r[15] = p.class
            | (u8::from(p.synthetic) << 5)
            | (u8::from(p.key_point) << 6)
            | (u8::from(p.withheld) << 7);
        if let Some(rgb) = p.rgb {
            for (i, v) in rgb.into_iter().enumerate() {
                put(&mut r, 20 + i * 2, &v.to_le_bytes());
            }
        }
        if (1..=5).contains(&p.return_number) {
            self.by_return[usize::from(p.return_number) - 1] += 1;
        }
        self.batch.extend(r);
        if self.batch.len() >= 64 * 1024 - RECORD {
            self.out.write_all(&self.batch)?;
            self.batch.clear();
        }
        self.count += 1;
        Ok(())
    }
    pub fn finish(mut self) -> Result<StreamReceipt, StreamError> {
        use std::io::SeekFrom;
        if self.count == 0 {
            return Err(StreamError::Invalid);
        }
        self.out.write_all(&self.batch)?;
        put(&mut self.head, 107, &(self.count as u32).to_le_bytes());
        for (i, n) in self.by_return.into_iter().enumerate() {
            put(&mut self.head, 111 + i * 4, &(n as u32).to_le_bytes());
        }
        finish_header(&mut self.head, self.lo, self.hi);
        self.out.seek(SeekFrom::Start(0))?;
        self.out.write_all(&self.head)?;
        self.out.flush()?;
        let bytes = self.out.seek(SeekFrom::End(0))?;
        if bytes != OFFSET as u64 + self.count * RECORD as u64 {
            return Err(StreamError::Invalid);
        }
        Ok(StreamReceipt {
            points: self.count,
            bytes,
            min: self.lo,
            max: self.hi,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn point() -> Point {
        Point {
            xyz: [500000.012, 1200000.034, 10.],
            rgb: Some([255, 128, 0]),
            confidence: 1.,
        }
    }
    #[test]
    fn header_quantization_and_color() {
        let b = encode(&[point()], 32648, 0.001, [500000., 1200000., 0.], 1024).unwrap();
        assert_eq!(&b[..4], b"LASF");
        assert_eq!(b.len(), OFFSET + RECORD);
        assert_eq!(
            i32::from_le_bytes(b[OFFSET..OFFSET + 4].try_into().unwrap()),
            12
        );
        assert_eq!(
            u16::from_le_bytes(b[OFFSET + 20..OFFSET + 22].try_into().unwrap()),
            65535
        );
        assert_eq!(u32::from_le_bytes(b[107..111].try_into().unwrap()), 1);
    }
    #[test]
    fn rejects_overflow_and_budget() {
        assert_eq!(
            encode(&[point()], 32648, 1e-9, [0.; 3], 1024),
            Err(Error::CoordinateOverflow)
        );
        assert_eq!(
            encode(&[point()], 32648, 0.001, [0.; 3], 100),
            Err(Error::Limit)
        );
    }
    #[test]
    fn streams_exact_projected_cloud_and_rejects_incomplete_inputs() {
        use std::io::Cursor;
        let mut ply=b"ply\nformat binary_little_endian 1.0\nelement vertex 2\nproperty float x\nproperty float y\nproperty float z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nend_header\n".to_vec();
        for (xyz, rgb) in [
            ([1f32, 2., 3.], [255, 0, 128]),
            ([-1., -2., 4.], [10, 20, 30]),
        ] {
            for v in xyz {
                ply.extend(v.to_le_bytes());
            }
            ply.extend(rgb);
        }
        let a = super::super::colmap_model::Alignment {
            scale: 2.,
            rotation: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            offset: [500000., 1200000., 100.],
        };
        let p = super::super::fused_ply::Policy {
            max_points: 10,
            max_bytes: 4096,
            max_abs_coordinate: 100.,
        };
        let mut out = Cursor::new(Vec::new());
        let receipt = write_fused(
            ply.as_slice(),
            &mut out,
            p,
            a,
            2,
            32648,
            0.001,
            a.offset,
            1024,
            || false,
        )
        .unwrap();
        assert_eq!(receipt.min, [499998., 1199996., 106.]);
        assert_eq!(receipt.max, [500002., 1200004., 108.]);
        let expected = encode(
            &[
                Point {
                    xyz: [500002., 1200004., 106.],
                    rgb: Some([255, 0, 128]),
                    confidence: 1.,
                },
                Point {
                    xyz: [499998., 1199996., 108.],
                    rgb: Some([10, 20, 30]),
                    confidence: 1.,
                },
            ],
            32648,
            0.001,
            a.offset,
            1024,
        )
        .unwrap();
        assert_eq!(out.into_inner(), expected);
        assert!(write_fused(
            &ply[..ply.len() - 1],
            Cursor::new(Vec::new()),
            p,
            a,
            2,
            32648,
            0.001,
            a.offset,
            1024,
            || false
        )
        .is_err());
        assert!(write_fused(
            ply.as_slice(),
            Cursor::new(Vec::new()),
            p,
            a,
            3,
            32648,
            0.001,
            a.offset,
            1024,
            || false
        )
        .is_err());
        assert!(matches!(
            write_fused(
                ply.as_slice(),
                Cursor::new(Vec::new()),
                p,
                a,
                2,
                32648,
                0.001,
                a.offset,
                100,
                || false
            ),
            Err(StreamError::Limit)
        ));
        assert!(matches!(
            write_fused(
                ply.as_slice(),
                Cursor::new(Vec::new()),
                p,
                a,
                2,
                32648,
                0.001,
                a.offset,
                1024,
                || true
            ),
            Err(StreamError::Cancelled)
        ));
        assert!(write_fused(
            ply.as_slice(),
            Cursor::new(vec![1]),
            p,
            a,
            2,
            32648,
            0.001,
            a.offset,
            1024,
            || false
        )
        .is_err());
    }
    #[test]
    fn survey_writer_keeps_attributes_and_back_patches_counts() {
        use std::io::Cursor;
        let p = |x: f64, ret: u8, class: u8| SurveyPoint {
            xyz: [500000. + x, 1200000., 5. + x],
            intensity: 300,
            return_number: ret,
            returns: 2,
            class,
            synthetic: false,
            key_point: false,
            withheld: false,
            rgb: Some([1000, 2000, 3000]),
        };
        let mut buf = Cursor::new(Vec::new());
        let mut w = SurveyWriter::new(
            &mut buf,
            32648,
            [0.01, 0.01, 0.001],
            [500000., 1200000., 0.],
        )
        .unwrap();
        let flagged = SurveyPoint {
            withheld: true,
            synthetic: true,
            ..p(2., 1, 6)
        };
        for q in [p(0., 1, 2), p(1., 2, 1), flagged] {
            w.push(q).unwrap();
        }
        assert!(w.push(p(0., 8, 2)).is_err());
        assert!(w.push(p(0., 1, 32)).is_err());
        let receipt = w.finish().unwrap();
        assert_eq!(
            (receipt.points, receipt.bytes),
            (3, (OFFSET + 3 * RECORD) as u64)
        );
        assert_eq!(receipt.max, [500002., 1200000., 7.]);
        let b = buf.into_inner();
        let u32_at = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
        assert_eq!(
            (u32_at(107), u32_at(111), u32_at(115), u32_at(119)),
            (3, 2, 1, 0)
        );
        assert_eq!(f64::from_le_bytes(b[179..187].try_into().unwrap()), 500002.);
        let second = OFFSET + RECORD;
        assert_eq!(
            i32::from_le_bytes(b[second..second + 4].try_into().unwrap()),
            100
        );
        assert_eq!(
            u16::from_le_bytes(b[second + 12..second + 14].try_into().unwrap()),
            300
        );
        assert_eq!((b[second + 14], b[second + 15]), (2 | 2 << 3, 1));
        assert_eq!(
            u16::from_le_bytes(b[second + 22..second + 24].try_into().unwrap()),
            2000
        );
        assert_eq!(b[OFFSET + 2 * RECORD + 15], 6 | (1 << 5) | (1 << 7));
        // Per-axis scale: 1 mm Z beside 1 cm XY.
        assert_eq!(f64::from_le_bytes(b[147..155].try_into().unwrap()), 0.001);
        assert_eq!(
            i32::from_le_bytes(b[second + 8..second + 12].try_into().unwrap()),
            6000
        );
        assert!(SurveyWriter::new(Cursor::new(vec![1]), 32648, [0.01; 3], [0.; 3]).is_err());
        assert!(
            SurveyWriter::new(Cursor::new(Vec::new()), 32648, [0.01, 0., 0.01], [0.; 3]).is_err()
        );
        assert!(
            SurveyWriter::new(Cursor::new(Vec::new()), 32648, [0.01; 3], [0.; 3])
                .unwrap()
                .finish()
                .is_err()
        );
    }
}
