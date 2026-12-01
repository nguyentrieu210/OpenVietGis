//! Trusted Windows PDAL conversion of the verified native LAS 1.2 RGB lane.
//! Provider/DLL licensing, immutable dependencies, offline ACLs and hard
//! aggregate disk quotas are still host responsibilities. No IPC registration.
use super::{
    export_worker::CloudFormat,
    local_worker::{ApprovedPack, Limits},
    windows_worker,
};
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::atomic::AtomicBool};

pub struct Request<'a> {
    pub las: &'a Path,
    pub las_sha256: &'a str,
    pub expected_points: u64,
    pub epsg: u16,
    pub vertical_datum: &'a str,
    pub runtime: &'a Path,
    pub pack: &'a ApprovedPack,
    pub output: &'a Path,
    pub format: CloudFormat,
    pub limits: Limits,
    /// Scratch budget includes input, compressed output and readback.
    pub max_total_bytes: u64,
}
#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Timeout,
    Unsupported,
    Io(std::io::Error),
    Worker(windows_worker::Error),
    Header(super::export_worker::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
impl From<windows_worker::Error> for Error {
    fn from(e: windows_worker::Error) -> Self {
        Self::Worker(e)
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub version: u32,
    pub format: String,
    pub filename: String,
    pub las_sha256: String,
    pub provider_sha256: String,
    pub sha256: String,
    pub bytes: u64,
    pub points: u64,
    pub epsg: u16,
    pub vertical_datum: String,
    pub scale: [f64; 3],
    pub offset: [f64; 3],
    /// Order-independent fingerprint of all point records, not survey accuracy.
    pub point_fingerprint: String,
}
pub fn compress(r: Request<'_>, cancel: &AtomicBool) -> Result<Receipt, Error> {
    if !r.las.is_absolute()
        || !r.output.is_absolute()
        || !r.runtime.is_absolute()
        || !r.pack.binary.is_absolute()
        || !super::digest(r.las_sha256)
        || !super::digest(&r.pack.sha256)
        || r.expected_points == 0
        || r.expected_points > u32::MAX as u64
        || !((32601..=32660).contains(&r.epsg) || (32701..=32760).contains(&r.epsg))
        || r.vertical_datum.trim().is_empty()
        || r.vertical_datum.len() > 128
        || r.vertical_datum.chars().any(char::is_control)
        || !super::local_worker::valid_limits(r.limits)
    {
        return Err(Error::Invalid);
    }
    let cap = r
        .expected_points
        .checked_mul(26)
        .and_then(|n| n.checked_add(1 << 20))
        .ok_or(Error::Limit)?;
    if cap > r.limits.max_file_bytes
        || cap > r.limits.input_bytes
        || cap
            .checked_mul(2)
            .and_then(|v| v.checked_add(r.limits.max_file_bytes))
            .is_none_or(|v| v > r.max_total_bytes)
    {
        return Err(Error::Limit);
    }
    #[cfg(windows)]
    {
        native::compress(r, cancel)
    }
    #[cfg(not(windows))]
    {
        let _ = (r, cancel);
        Err(Error::Unsupported)
    }
}
#[cfg(windows)]
mod native {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::{
        fs::{self, File, OpenOptions},
        io::{Read, Seek, SeekFrom, Write},
        path::PathBuf,
        sync::atomic::Ordering,
        time::Instant,
    };

    struct Deadline<'a> {
        start: Instant,
        limits: Limits,
        cancel: &'a AtomicBool,
    }
    impl Deadline<'_> {
        fn remaining(&self) -> Result<Limits, Error> {
            if self.cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            let timeout = self
                .limits
                .timeout
                .checked_sub(self.start.elapsed())
                .filter(|v| !v.is_zero())
                .ok_or(Error::Timeout)?;
            Ok(Limits {
                timeout,
                ..self.limits
            })
        }
        fn check(&self) -> Result<(), Error> {
            self.remaining().map(|_| ())
        }
    }
    fn plain_dir(path: &Path) -> Result<PathBuf, Error> {
        let root = path.canonicalize()?;
        windows_worker::plain_path(&root, path, true)?;
        Ok(root)
    }
    fn hash_file(path: &Path, cap: u64, d: &Deadline<'_>) -> Result<(u64, String), Error> {
        d.check()?;
        let root = plain_dir(path.parent().ok_or(Error::Invalid)?)?;
        let m = windows_worker::plain_path(&root, path, false)?;
        if m.len() == 0 || m.len() > cap {
            return Err(Error::Limit);
        }
        let mut f = File::open(path)?;
        let mut sha = Sha256::new();
        let mut count = 0u64;
        let mut b = [0u8; 65536];
        loop {
            d.check()?;
            let n = f.read(&mut b)?;
            if n == 0 {
                break;
            }
            count = count.checked_add(n as u64).ok_or(Error::Limit)?;
            if count > m.len() {
                return Err(Error::Invalid);
            }
            sha.update(&b[..n]);
        }
        if count != m.len() {
            return Err(Error::Invalid);
        }
        Ok((count, format!("{:x}", sha.finalize())))
    }
    fn copy_exact(
        src: &Path,
        dst: &Path,
        size: u64,
        sha: &str,
        d: &Deadline<'_>,
    ) -> Result<(), Error> {
        let mut from = File::open(src)?;
        let mut to = OpenOptions::new().write(true).create_new(true).open(dst)?;
        let mut h = Sha256::new();
        let mut total = 0u64;
        let mut b = [0u8; 65536];
        loop {
            d.check()?;
            let n = from.read(&mut b)?;
            if n == 0 {
                break;
            }
            total = total.checked_add(n as u64).ok_or(Error::Limit)?;
            if total > size {
                return Err(Error::Invalid);
            }
            to.write_all(&b[..n])?;
            h.update(&b[..n]);
        }
        if total != size || format!("{:x}", h.finalize()) != sha {
            return Err(Error::Invalid);
        }
        to.sync_all()?;
        Ok(())
    }
    fn get_u16(b: &[u8], i: usize) -> u16 {
        u16::from_le_bytes(b[i..i + 2].try_into().unwrap())
    }
    fn get_u32(b: &[u8], i: usize) -> u32 {
        u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
    }
    fn get_f64(b: &[u8], i: usize) -> f64 {
        f64::from_le_bytes(b[i..i + 8].try_into().unwrap())
    }
    #[derive(Debug, Clone, PartialEq)]
    struct Points {
        count: u64,
        epsg: u16,
        scale: [f64; 3],
        offset: [f64; 3],
        min: [f64; 3],
        max: [f64; 3],
        fingerprint: String,
    }
    // Read an uncompressed LAS 1.2 RGB file, verify GeoKeys, then hash ALL
    // 26-byte records with a multiplicity-preserving modular sum and XOR.
    // COPC may reorder points; this is an order-independent cryptographic check.
    fn read_points(
        path: &Path,
        expected: u64,
        epsg: u16,
        cap: u64,
        d: &Deadline<'_>,
    ) -> Result<Points, Error> {
        let root = plain_dir(path.parent().ok_or(Error::Invalid)?)?;
        let m = windows_worker::plain_path(&root, path, false)?;
        if m.len() < 227 || m.len() > cap {
            return Err(Error::Limit);
        }
        let mut f = std::io::BufReader::with_capacity(65536, File::open(path)?);
        let mut h = [0u8; 227];
        f.read_exact(&mut h)?;
        let header = u64::from(get_u16(&h, 94));
        let start = u64::from(get_u32(&h, 96));
        let count = u64::from(get_u32(&h, 107));
        let vlrs = get_u32(&h, 100);
        if &h[..4] != b"LASF"
            || h[24] != 1
            || h[25] != 2
            || h[104] != 2
            || get_u16(&h, 105) != 26
            || header != 227
            || start < header
            || start > 1 << 20
            || vlrs > 128
            || count != expected
            || count == 0
            || start
                .checked_add(count.checked_mul(26).ok_or(Error::Limit)?)
                .is_none_or(|v| v != m.len())
        {
            return Err(Error::Invalid);
        }
        let mut found = None;
        for _ in 0..vlrs {
            d.check()?;
            let mut v = [0u8; 54];
            f.read_exact(&mut v)?;
            let len = usize::from(get_u16(&v, 20));
            if f.stream_position()?
                .checked_add(len as u64)
                .is_none_or(|n| n > start)
            {
                return Err(Error::Invalid);
            }
            let mut b = vec![0u8; len];
            f.read_exact(&mut b)?;
            if &v[2..17] == b"LASF_Projection" && get_u16(&v, 18) == 34735 {
                if len < 8 || len % 2 != 0 || get_u16(&b, 0) != 1 {
                    return Err(Error::Invalid);
                }
                let keys = usize::from(get_u16(&b, 6));
                if keys
                    .checked_mul(8)
                    .and_then(|n| n.checked_add(8))
                    .is_none_or(|n| n > len)
                {
                    return Err(Error::Invalid);
                }
                for i in 0..keys {
                    let at = 8 + i * 8;
                    if get_u16(&b, at) == 3072 {
                        if get_u16(&b, at + 2) != 0 || get_u16(&b, at + 4) != 1 || found.is_some() {
                            return Err(Error::Invalid);
                        }
                        found = Some(get_u16(&b, at + 6));
                    }
                }
            }
        }
        if found != Some(epsg) || f.stream_position()? > start {
            return Err(Error::Invalid);
        }
        let scale = std::array::from_fn(|i| get_f64(&h, 131 + i * 8));
        let offset = std::array::from_fn(|i| get_f64(&h, 155 + i * 8));
        if !scale.iter().all(|v| v.is_finite() && *v > 0.) || !offset.iter().all(|v| v.is_finite())
        {
            return Err(Error::Invalid);
        }
        f.seek(SeekFrom::Start(start))?;
        let (mut sum, mut xor) = ([0u64; 4], [0u64; 4]);
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        let mut row = [0u8; 26];
        for i in 0..count {
            if i % 4096 == 0 {
                d.check()?;
            }
            f.read_exact(&mut row)?;
            for k in 0..3 {
                let q = i32::from_le_bytes(row[k * 4..k * 4 + 4].try_into().unwrap());
                let x = f64::from(q) * scale[k] + offset[k];
                if !x.is_finite() {
                    return Err(Error::Invalid);
                }
                lo[k] = lo[k].min(x);
                hi[k] = hi[k].max(x);
            }
            let hash = Sha256::digest(row);
            let mut carry = false;
            for k in 0..4 {
                let n = u64::from_le_bytes(hash[k * 8..k * 8 + 8].try_into().unwrap());
                let (a, c1) = sum[k].overflowing_add(n);
                let (b, c2) = a.overflowing_add(u64::from(carry));
                sum[k] = b;
                carry = c1 || c2;
                xor[k] ^= n;
            }
        }
        let mut extra = [0u8; 1];
        if f.read(&mut extra)? != 0 {
            return Err(Error::Invalid);
        }
        for k in 0..3 {
            let a = get_f64(&h, 187 + k * 16);
            let b = get_f64(&h, 179 + k * 16);
            if !a.is_finite()
                || !b.is_finite()
                || (a - lo[k]).abs() > scale[k] * 0.51
                || (b - hi[k]).abs() > scale[k] * 0.51
            {
                return Err(Error::Invalid);
            }
        }
        let mut digest = Sha256::new();
        digest.update(b"ovg-las-rgb-multiset-v1\0");
        digest.update(count.to_le_bytes());
        digest.update(epsg.to_le_bytes());
        for v in scale.iter().chain(offset.iter()) {
            digest.update(v.to_le_bytes());
        }
        for v in sum.into_iter().chain(xor) {
            digest.update(v.to_le_bytes());
        }
        Ok(Points {
            count,
            epsg,
            scale,
            offset,
            min: lo,
            max: hi,
            fingerprint: format!("{:x}", digest.finalize()),
        })
    }
    fn write_new(path: &Path, b: &[u8]) -> Result<(), Error> {
        let mut f = OpenOptions::new().write(true).create_new(true).open(path)?;
        f.write_all(b)?;
        f.sync_all()?;
        Ok(())
    }
    fn pipeline(format: CloudFormat, decode: bool, p: &Points) -> serde_json::Value {
        use serde_json::json;
        let name = match format {
            CloudFormat::Laz => "cloud.laz",
            CloudFormat::Copc => "cloud.copc.laz",
        };
        let mut writer = if decode {
            json!({"type":"writers.las","filename":"decoded.las","minor_version":2,"dataformat_id":2,"compression":false})
        } else {
            match format {
                CloudFormat::Laz => {
                    json!({"type":"writers.las","filename":name,"minor_version":2,"dataformat_id":2,"compression":true})
                }
                CloudFormat::Copc => {
                    json!({"type":"writers.copc","filename":name,"threads":2,"fixed_seed":true})
                }
            }
        };
        for (k, v) in [
            ("scale_x", p.scale[0]),
            ("scale_y", p.scale[1]),
            ("scale_z", p.scale[2]),
            ("offset_x", p.offset[0]),
            ("offset_y", p.offset[1]),
            ("offset_z", p.offset[2]),
        ] {
            writer[k] = json!(v);
        }
        // Do not override CRS on decode: verify that it was preserved by PDAL.
        let reader = if decode {
            match format {
                CloudFormat::Laz => "readers.las",
                CloudFormat::Copc => "readers.copc",
            }
        } else {
            "readers.las"
        };
        json!({"pipeline":[{"type":reader,"filename":if decode{name}else{"input.las"}},writer]})
    }
    pub(super) fn compress(r: Request<'_>, cancel: &AtomicBool) -> Result<Receipt, Error> {
        let d = Deadline {
            start: Instant::now(),
            limits: r.limits,
            cancel,
        };
        d.check()?;
        let runtime = plain_dir(r.runtime)?;
        let binary =
            super::super::local_worker::verify(r.pack).map_err(windows_worker::Error::Pack)?;
        if binary != runtime.join("bin/pdal.exe").canonicalize()? {
            return Err(Error::Invalid);
        }
        let source = r.las.canonicalize()?;
        windows_worker::plain_path(
            &plain_dir(r.las.parent().ok_or(Error::Invalid)?)?,
            r.las,
            false,
        )?;
        let parent = plain_dir(r.output.parent().ok_or(Error::Invalid)?)?;
        let output = parent.join(r.output.file_name().ok_or(Error::Invalid)?);
        if source.starts_with(&output)
            || output.starts_with(&runtime)
            || runtime.starts_with(&output)
        {
            return Err(Error::Invalid);
        }
        let (size, sha) = hash_file(
            &source,
            r.limits.input_bytes.min(r.limits.max_file_bytes),
            &d,
        )?;
        if sha != r.las_sha256 {
            return Err(Error::Invalid);
        }
        let expected = read_points(&source, r.expected_points, r.epsg, r.limits.input_bytes, &d)?;
        fs::create_dir(&output)?;
        let work = output.join(".worker");
        fs::create_dir(&work)?;
        let work = plain_dir(&work)?;
        copy_exact(&source, &work.join("input.las"), size, &sha, &d)?;
        let compress = serde_json::to_vec(&pipeline(r.format, false, &expected))
            .map_err(|_| Error::Invalid)?;
        write_new(&work.join("compress.json"), &compress)?;
        windows_worker::run_pdal_pipeline(
            &work,
            &binary,
            &runtime,
            false,
            d.remaining()?,
            &mut || d.check().is_err(),
        )?;
        let filename = match r.format {
            CloudFormat::Laz => "cloud.laz",
            CloudFormat::Copc => "cloud.copc.laz",
        };
        let candidate = work.join(filename);
        let (bytes, hash) = hash_file(&candidate, r.limits.max_file_bytes, &d)?;
        super::super::export_worker::validate_cloud(&candidate, r.format, r.expected_points)
            .map_err(Error::Header)?;
        // Bind executable before second process; no inherited user shell.
        if super::super::local_worker::verify(r.pack).map_err(windows_worker::Error::Pack)?
            != binary
        {
            return Err(Error::Invalid);
        }
        write_new(
            &work.join("decode.json"),
            &serde_json::to_vec(&pipeline(r.format, true, &expected))
                .map_err(|_| Error::Invalid)?,
        )?;
        windows_worker::run_pdal_pipeline(
            &work,
            &binary,
            &runtime,
            true,
            d.remaining()?,
            &mut || d.check().is_err(),
        )?;
        let decoded = work.join("decoded.las");
        let actual = read_points(
            &decoded,
            r.expected_points,
            r.epsg,
            r.limits.max_file_bytes,
            &d,
        )?;
        if actual != expected
            || hash_file(&candidate, r.limits.max_file_bytes, &d)? != (bytes, hash.clone())
            || hash_file(&source, r.limits.input_bytes, &d)? != (size, sha.clone())
            || hash_file(&work.join("input.las"), r.limits.input_bytes, &d)? != (size, sha.clone())
        {
            return Err(Error::Invalid);
        }
        let readback = fs::metadata(&decoded)?.len();
        if bytes
            .checked_add(size)
            .and_then(|n| n.checked_add(readback))
            .is_none_or(|v| v > r.max_total_bytes)
        {
            return Err(Error::Limit);
        }
        let receipt = Receipt {
            version: 1,
            format: if matches!(r.format, CloudFormat::Laz) {
                "LAZ"
            } else {
                "COPC"
            }
            .into(),
            filename: filename.into(),
            las_sha256: sha,
            provider_sha256: r.pack.sha256.clone(),
            sha256: hash,
            bytes,
            points: r.expected_points,
            epsg: r.epsg,
            vertical_datum: r.vertical_datum.into(),
            scale: actual.scale,
            offset: actual.offset,
            point_fingerprint: actual.fingerprint,
        };
        d.check()?;
        fs::hard_link(&candidate, output.join(filename))?;
        let json = serde_json::to_vec(&receipt).map_err(|_| Error::Invalid)?;
        write_new(&work.join("receipt.json"), &json)?;
        d.check()?;
        fs::hard_link(
            work.join("receipt.json"),
            output.join("compression-receipt.json"),
        )?;
        // No completion marker is created before readback verification.
        let _ = fs::remove_dir_all(work);
        Ok(receipt)
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::photogrammetry::{depth::Point, las_export};
        struct Temp(PathBuf);
        impl Drop for Temp {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        #[test]
        fn record_fingerprint_preserves_duplicates_color_and_crs() {
            let temp = Temp(
                std::env::temp_dir().join(format!("ovg-pdal-verify-{}", uuid::Uuid::new_v4())),
            );
            fs::create_dir(&temp.0).unwrap();
            let cancel = AtomicBool::new(false);
            let d = Deadline {
                start: Instant::now(),
                limits: Limits {
                    timeout: std::time::Duration::from_secs(5),
                    address_space_bytes: 1 << 30,
                    max_file_bytes: 8 << 20,
                    input_bytes: 8 << 20,
                },
                cancel: &cancel,
            };
            let a = Point {
                xyz: [500001., 1200001., 10.],
                rgb: Some([255, 128, 0]),
                confidence: 1.,
            };
            let b = Point {
                xyz: [499999., 1200002., 11.],
                rgb: Some([10, 20, 30]),
                confidence: 1.,
            };
            let write = |name: &str, points: &[Point]| {
                let p = temp.0.join(name);
                fs::write(
                    &p,
                    las_export::encode(points, 32648, 0.001, [500000., 1200000., 0.], 4096)
                        .unwrap(),
                )
                .unwrap();
                p
            };
            let p = write("a.las", &[a, b, a]);
            let q = write("b.las", &[b, a, a]);
            let pa = read_points(&p, 3, 32648, 4096, &d).unwrap();
            assert_eq!(pa, read_points(&q, 3, 32648, 4096, &d).unwrap());
            let changed = write("c.las", &[a, b, b]);
            assert_ne!(
                pa.fingerprint,
                read_points(&changed, 3, 32648, 4096, &d)
                    .unwrap()
                    .fingerprint
            );
            let mut color = a;
            color.rgb = Some([254, 128, 0]);
            let changed = write("d.las", &[a, b, color]);
            assert_ne!(
                pa.fingerprint,
                read_points(&changed, 3, 32648, 4096, &d)
                    .unwrap()
                    .fingerprint
            );
            assert!(read_points(&p, 3, 32649, 4096, &d).is_err());
            assert!(read_points(&p, 2, 32648, 4096, &d).is_err());
            cancel.store(true, Ordering::Release);
            assert!(read_points(&p, 3, 32648, 4096, &d).is_err());
        }
    }
}
