//! Host-only Windows COG delivery. Tiled input is staged by verified COPY and
//! converted through a VRT; no full-size raster allocation. GDAL is an explicitly
//! approved external provider, not a sandbox. Host must qualify its dependency
//! pack, ACLs, network isolation and enforced aggregate disk/RAM budgets.
use super::{
    disk_store,
    local_worker::{ApprovedPack, Limits},
    ortho::Grid,
    windows_worker,
};
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::atomic::AtomicBool};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Rgba,
    Elevation,
}

#[derive(Clone, Copy)]
pub enum Source<'a> {
    /// Native canonical single-strip RGBA or Float32 TIFF and host-issued digest.
    Raster {
        path: &'a Path,
        sha256: &'a str,
        kind: Kind,
        vertical_datum: Option<&'a str>,
    },
    /// Host-issued exact revision digest and grid; never an arbitrary VRT path.
    Tiles {
        store: &'a disk_store::Store,
        revision: u64,
        revision_sha256: &'a str,
    },
}
pub struct Request<'a> {
    pub source: Source<'a>,
    pub grid: Grid,
    pub epsg: u16,
    pub output: &'a Path,
    pub runtime: &'a Path,
    pub translate: &'a ApprovedPack,
    pub info: &'a ApprovedPack,
    pub validator: &'a ApprovedPack,
    pub limits: Limits,
    pub max_total_bytes: u64,
    pub block: u16,
    pub threads: u8,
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
    Store(disk_store::Error),
    Mosaic(super::mosaic_export::Error),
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
    pub source_sha256: String,
    pub kind: Kind,
    pub epsg: u16,
    pub vertical_datum: Option<String>,
    pub width: u32,
    pub height: u32,
    pub origin_x: f64,
    pub origin_y: f64,
    pub gsd: f64,
    pub block: u16,
    pub overviews: Vec<[u32; 2]>,
    pub verified_pixels: u64,
    pub checked_window: [u32; 4],
    pub bytes: u64,
    pub sha256: String,
    pub provider_sha256: [String; 3],
    pub elapsed_ms: u64,
    pub convert_ms: u64,
    pub readback_ms: u64,
    pub window_ms: u64,
}
pub fn revision_sha256(store: &disk_store::Store, id: u64) -> Result<String, Error> {
    let revision = store.revision(id).map_err(Error::Store)?;
    let bytes = serde_json::to_vec(&revision).map_err(|_| Error::Invalid)?;
    Ok(disk_store::hash(&bytes))
}
fn raw_len(g: Grid) -> Result<u64, Error> {
    let n = u64::from(g.width) * u64::from(g.height);
    if g.width == 0
        || g.height == 0
        || g.width > 65536
        || g.height > 65536
        || n > 268_435_456
        || !g.gsd.is_finite()
        || g.gsd <= 0.
        || !g.origin_x.is_finite()
        || !g.origin_y.is_finite()
        || !(g.origin_x + f64::from(g.width) * g.gsd).is_finite()
        || !(g.origin_y - f64::from(g.height) * g.gsd).is_finite()
    {
        return Err(Error::Invalid);
    }
    Ok(n * 4)
}
#[cfg_attr(not(windows), allow(dead_code))] // callers are Windows-only
fn source_kind(s: Source<'_>) -> Kind {
    match s {
        Source::Raster { kind, .. } => kind,
        Source::Tiles { .. } => Kind::Rgba,
    }
}
pub fn convert(r: Request<'_>, cancel: &AtomicBool) -> Result<Receipt, Error> {
    let raw = raw_len(r.grid)?;
    if !r.output.is_absolute()
        || !r.runtime.is_absolute()
        || !((32601..=32660).contains(&r.epsg) || (32701..=32760).contains(&r.epsg))
        || !matches!(r.block, 256 | 512 | 1024)
        || !(1..=16).contains(&r.threads)
        || !super::local_worker::valid_limits(r.limits)
        || r.limits.address_space_bytes < 512 << 20
        || [r.translate, r.info, r.validator]
            .iter()
            .any(|p| !p.binary.is_absolute() || !super::digest(&p.sha256))
    {
        return Err(Error::Invalid);
    }
    match r.source {
        Source::Raster {
            path,
            sha256,
            kind,
            vertical_datum,
        } => {
            if !path.is_absolute()
                || !super::digest(sha256)
                || (kind == Kind::Elevation
                    && !vertical_datum.is_some_and(|v| {
                        !v.trim().is_empty() && v.len() <= 128 && !v.chars().any(char::is_control)
                    }))
                || (kind == Kind::Rgba && vertical_datum.is_some())
            {
                return Err(Error::Invalid);
            }
        }
        Source::Tiles {
            revision,
            revision_sha256,
            ..
        } => {
            if revision == 0 || !super::digest(revision_sha256) {
                return Err(Error::Invalid);
            }
        }
    }
    if raw > r.limits.max_file_bytes
        || r.max_total_bytes < raw
        || raw
            .checked_mul(2)
            .and_then(|v| v.checked_add(r.limits.max_file_bytes))
            .and_then(|v| v.checked_add(16 << 20))
            .is_none_or(|v| v > r.max_total_bytes)
    {
        return Err(Error::Limit);
    }
    #[cfg(windows)]
    {
        native::convert(r, cancel)
    }
    #[cfg(not(windows))]
    {
        let _ = (r, cancel);
        Err(Error::Unsupported)
    }
}

#[cfg_attr(not(windows), allow(dead_code))] // callers are Windows-only
fn validate_info(
    v: &serde_json::Value,
    g: Grid,
    epsg: u16,
    kind: Kind,
    block: u16,
) -> Result<Vec<[u32; 2]>, Error> {
    use serde_json::json;
    if v["driverShortName"] != "GTiff"
        || v["size"] != json!([g.width, g.height])
        || v["metadata"]["IMAGE_STRUCTURE"]["LAYOUT"] != "COG"
        || v["metadata"]["IMAGE_STRUCTURE"]["COMPRESSION"] != "DEFLATE"
        || v["metadata"][""]["AREA_OR_POINT"] != "Area"
        || v["stac"]["proj:epsg"].as_u64() != Some(u64::from(epsg))
        || v["stac"]["proj:projjson"]["id"]["authority"] != "EPSG"
        || v["stac"]["proj:projjson"]["id"]["code"].as_u64() != Some(u64::from(epsg))
    {
        return Err(Error::Invalid);
    }
    let gt = v["geoTransform"].as_array().ok_or(Error::Invalid)?;
    if gt.len() != 6
        || gt
            .iter()
            .zip([g.origin_x, g.gsd, 0., g.origin_y, 0., -g.gsd])
            .any(|(a, b)| {
                !a.as_f64()
                    .is_some_and(|x| x.is_finite() && (x - b).abs() <= g.gsd * 1e-6)
            })
    {
        return Err(Error::Invalid);
    }
    let bands = v["bands"].as_array().ok_or(Error::Invalid)?;
    let colors: &[&str] = if kind == Kind::Rgba {
        &["Red", "Green", "Blue", "Alpha"]
    } else {
        &["Gray"]
    };
    if bands.len() != colors.len() {
        return Err(Error::Invalid);
    }
    let mut levels = None;
    for (i, (band, color)) in bands.iter().zip(colors).enumerate() {
        if band["band"].as_u64() != Some(i as u64 + 1)
            || band["type"]
                != if kind == Kind::Rgba {
                    "Byte"
                } else {
                    "Float32"
                }
            || band["colorInterpretation"] != *color
            || band["block"] != json!([block, block])
            || (kind == Kind::Elevation
                && band["noDataValue"]
                    .as_str()
                    .is_none_or(|n| !n.eq_ignore_ascii_case("nan")))
        {
            return Err(Error::Invalid);
        }
        let mut prev = [g.width, g.height];
        let mut sizes = Vec::new();
        if let Some(ovs) = band["overviews"].as_array() {
            if ovs.len() > 16 {
                return Err(Error::Limit);
            }
            for ov in ovs {
                let a = ov["size"]
                    .as_array()
                    .filter(|a| a.len() == 2)
                    .ok_or(Error::Invalid)?;
                let size = [
                    u32::try_from(a[0].as_u64().ok_or(Error::Invalid)?)
                        .map_err(|_| Error::Invalid)?,
                    u32::try_from(a[1].as_u64().ok_or(Error::Invalid)?)
                        .map_err(|_| Error::Invalid)?,
                ];
                if size.contains(&0)
                    || size == prev
                    || (0..2).any(|i| {
                        size[i] > prev[i]
                            || size[i] < (prev[i] / 2).max(1)
                            || size[i] > prev[i].div_ceil(2)
                    })
                {
                    return Err(Error::Invalid);
                }
                sizes.push(size);
                prev = size;
            }
        }
        if g.width.max(g.height) > u32::from(block)
            && (sizes.is_empty() || prev[0].max(prev[1]) > u32::from(block))
        {
            return Err(Error::Invalid);
        }
        if let Some(old) = &levels {
            if *old != sizes {
                return Err(Error::Invalid);
            }
        } else {
            levels = Some(sizes);
        }
    }
    levels.ok_or(Error::Invalid)
}

#[cfg(windows)]
mod native {
    use super::super::{geotiff, mosaic_export, tiles::Window, windows_worker::RasterAction};
    use super::*;
    use sha2::{Digest, Sha256};
    use std::{
        collections::BTreeMap,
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
                .filter(|t| !t.is_zero())
                .ok_or(Error::Timeout)?;
            Ok(Limits {
                timeout,
                ..self.limits
            })
        }
        fn check(&self) -> Result<(), Error> {
            self.remaining().map(|_| ())
        }
        fn elapsed(&self) -> u64 {
            self.start.elapsed().as_millis().min(u64::MAX as u128) as u64
        }
    }
    fn dir(path: &Path) -> Result<PathBuf, Error> {
        let p = path.canonicalize()?;
        windows_worker::plain_path(&p, path, true)?;
        Ok(p)
    }
    fn fingerprint(
        root: &Path,
        path: &Path,
        cap: u64,
        d: &Deadline<'_>,
    ) -> Result<(u64, String), Error> {
        d.check()?;
        let m = windows_worker::plain_path(root, path, false)?;
        if m.len() == 0 || m.len() > cap {
            return Err(Error::Limit);
        }
        let mut f = File::open(path)?;
        let mut b = [0u8; 65536];
        let mut n = 0u64;
        let mut h = Sha256::new();
        loop {
            d.check()?;
            let k = f.read(&mut b)?;
            if k == 0 {
                break;
            }
            n = n.checked_add(k as u64).ok_or(Error::Limit)?;
            if n > m.len() {
                return Err(Error::Invalid);
            }
            h.update(&b[..k]);
        }
        if n != m.len() {
            return Err(Error::Invalid);
        }
        Ok((n, format!("{:x}", h.finalize())))
    }
    fn copy_exact(
        root: &Path,
        src: &Path,
        dst: &Path,
        expected: (u64, &str),
        d: &Deadline<'_>,
    ) -> Result<(), Error> {
        windows_worker::plain_path(root, src, false)?;
        let mut f = File::open(src)?;
        let mut o = OpenOptions::new().write(true).create_new(true).open(dst)?;
        let mut b = [0u8; 65536];
        let mut n = 0u64;
        let mut h = Sha256::new();
        loop {
            d.check()?;
            let k = f.read(&mut b)?;
            if k == 0 {
                break;
            }
            n = n.checked_add(k as u64).ok_or(Error::Limit)?;
            if n > expected.0 {
                return Err(Error::Invalid);
            }
            h.update(&b[..k]);
            o.write_all(&b[..k])?;
        }
        if n != expected.0 || format!("{:x}", h.finalize()) != expected.1 {
            return Err(Error::Invalid);
        }
        o.sync_all()?;
        Ok(())
    }
    fn canonical_header(
        path: &Path,
        g: Grid,
        epsg: u16,
        kind: Kind,
        len: u64,
    ) -> Result<u64, Error> {
        let raw = raw_len(g)?;
        if raw > u32::MAX as u64 {
            return Err(Error::Limit);
        }
        let hdr = if kind == Kind::Rgba { 304 } else { 296 };
        if len != hdr + raw {
            return Err(Error::Invalid);
        }
        let sub = Grid {
            width: 1,
            height: 1,
            ..g
        };
        let mut expect = match kind {
            Kind::Rgba => geotiff::rgba(sub, epsg, &[0; 4], 308),
            Kind::Elevation => geotiff::elevation(sub, epsg, &[0.], 300),
        }
        .map_err(|_| Error::Invalid)?;
        expect[18..22].copy_from_slice(&g.width.to_le_bytes());
        expect[30..34].copy_from_slice(&g.height.to_le_bytes());
        expect[102..106].copy_from_slice(&g.height.to_le_bytes());
        expect[114..118].copy_from_slice(&(raw as u32).to_le_bytes());
        let mut bytes = vec![0; hdr as usize];
        File::open(path)?.read_exact(&mut bytes)?;
        if bytes != expect[..hdr as usize] {
            return Err(Error::Invalid);
        }
        Ok(hdr)
    }
    fn read_small(root: &Path, name: &str, cap: u64, d: &Deadline<'_>) -> Result<Vec<u8>, Error> {
        d.check()?;
        let path = root.join(name);
        let m = windows_worker::plain_path(root, &path, false)?;
        if m.len() == 0 || m.len() > cap {
            return Err(Error::Limit);
        }
        let mut b = Vec::new();
        File::open(path)?.take(cap + 1).read_to_end(&mut b)?;
        if b.len() as u64 != m.len() {
            return Err(Error::Invalid);
        }
        Ok(b)
    }
    fn raw_file(
        root: &Path,
        name: &str,
        g: Grid,
        kind: Kind,
        d: &Deadline<'_>,
    ) -> Result<File, Error> {
        let h = read_small(root, &format!("{name}.hdr"), 65536, d)?;
        let text = std::str::from_utf8(&h).map_err(|_| Error::Invalid)?;
        if !text.starts_with("ENVI") {
            return Err(Error::Invalid);
        }
        let mut keys = BTreeMap::new();
        for line in text.lines() {
            if let Some((k, v)) = line.split_once('=') {
                let k = k.trim();
                if matches!(
                    k,
                    "samples"
                        | "lines"
                        | "bands"
                        | "header offset"
                        | "data type"
                        | "interleave"
                        | "byte order"
                        | "data ignore value"
                ) && keys.insert(k, v.trim()).is_some()
                {
                    return Err(Error::Invalid);
                }
            }
        }
        for (k, v) in [
            ("samples", g.width.to_string()),
            ("lines", g.height.to_string()),
            ("bands", if kind == Kind::Rgba { "4" } else { "1" }.into()),
            ("header offset", "0".into()),
            (
                "data type",
                if kind == Kind::Rgba { "1" } else { "4" }.into(),
            ),
            ("interleave", "bip".into()),
            ("byte order", "0".into()),
        ] {
            if keys.get(k).copied() != Some(v.as_str()) {
                return Err(Error::Invalid);
            }
        }
        if kind == Kind::Elevation
            && keys
                .get("data ignore value")
                .is_none_or(|v| !v.eq_ignore_ascii_case("nan"))
        {
            return Err(Error::Invalid);
        }
        let p = root.join(name);
        let m = windows_worker::plain_path(root, &p, false)?;
        if m.len() != raw_len(g)? {
            return Err(Error::Invalid);
        }
        Ok(File::open(p)?)
    }
    fn equal(a: &[u8], b: &[u8], kind: Kind) -> bool {
        if kind == Kind::Rgba {
            return a == b;
        }
        a.chunks_exact(4).zip(b.chunks_exact(4)).all(|(a, b)| {
            let x = f32::from_le_bytes(a.try_into().unwrap());
            let y = f32::from_le_bytes(b.try_into().unwrap());
            !x.is_infinite() && !y.is_infinite() && (a == b || x.is_nan() && y.is_nan())
        })
    }
    fn compare_rows(
        mut expected: File,
        offset: u64,
        decoded: &mut File,
        g: Grid,
        w: Window,
        kind: Kind,
        d: &Deadline<'_>,
    ) -> Result<(), Error> {
        let n = w.width as usize * 4;
        let mut a = vec![0u8; n];
        let mut b = vec![0u8; n];
        expected.seek(SeekFrom::Start(offset))?;
        for row in w.y..w.y + w.height {
            d.check()?;
            expected.read_exact(&mut a)?;
            decoded.seek(SeekFrom::Start(
                (u64::from(row) * u64::from(g.width) + u64::from(w.x)) * 4,
            ))?;
            decoded.read_exact(&mut b)?;
            if !equal(&a, &b, kind) {
                return Err(Error::Invalid);
            }
        }
        Ok(())
    }
    fn call(
        r: &Request<'_>,
        root: &Path,
        pack: &ApprovedPack,
        action: RasterAction,
        d: &Deadline<'_>,
    ) -> Result<(), Error> {
        d.check()?;
        let binary =
            super::super::local_worker::verify(pack).map_err(windows_worker::Error::Pack)?;
        windows_worker::run_gdal(
            root,
            &binary,
            r.runtime,
            action,
            d.remaining()?,
            &mut || d.check().is_err(),
        )?;
        d.check()
    }
    fn verify_source(r: &Request<'_>, d: &Deadline<'_>) -> Result<(u64, String, PathBuf), Error> {
        match r.source {
            Source::Raster {
                path, sha256, kind, ..
            } => {
                let parent = dir(path.parent().ok_or(Error::Invalid)?)?;
                let (len, sha) = fingerprint(
                    &parent,
                    path,
                    r.limits.input_bytes.min(r.limits.max_file_bytes),
                    d,
                )?;
                if sha != sha256 {
                    return Err(Error::Invalid);
                }
                canonical_header(path, r.grid, r.epsg, kind, len)?;
                Ok((len, sha, path.canonicalize()?))
            }
            Source::Tiles {
                store,
                revision,
                revision_sha256,
            } => {
                if super::revision_sha256(store, revision)? != revision_sha256 {
                    return Err(Error::Invalid);
                }
                let rev = store.revision(revision).map_err(Error::Store)?;
                if rev.epsg != r.epsg {
                    return Err(Error::Invalid);
                }
                let mut total = 0u64;
                let mut source_root = None;
                for t in rev.tiles.values() {
                    d.check()?;
                    total = total
                        .checked_add(t.bytes)
                        .filter(|n| *n <= r.limits.input_bytes)
                        .ok_or(Error::Limit)?;
                    if t.bytes > r.limits.max_file_bytes {
                        return Err(Error::Limit);
                    }
                    let p = store
                        .verified_path(&t.sha256, t.bytes)
                        .map_err(Error::Store)?;
                    let root = dir(p.parent().and_then(Path::parent).ok_or(Error::Invalid)?)?;
                    let (n, sha) = fingerprint(&root, &p, t.bytes, d)?;
                    if n != t.bytes
                        || sha != t.sha256
                        || source_root.as_ref().is_some_and(|old| old != &root)
                    {
                        return Err(Error::Invalid);
                    }
                    source_root = Some(root);
                }
                Ok((
                    total,
                    revision_sha256.into(),
                    source_root.ok_or(Error::Invalid)?,
                ))
            }
        }
    }
    pub(super) fn convert(r: Request<'_>, cancel: &AtomicBool) -> Result<Receipt, Error> {
        let d = Deadline {
            start: Instant::now(),
            limits: r.limits,
            cancel,
        };
        let g = r.grid;
        let kind = source_kind(r.source);
        let (input_bytes, source_sha256, source_path) = verify_source(&r, &d)?;
        let required = input_bytes
            .checked_add(raw_len(g)?)
            .and_then(|v| v.checked_add(r.limits.max_file_bytes))
            .and_then(|v| v.checked_add(32 << 20))
            .ok_or(Error::Limit)?;
        if required > r.max_total_bytes {
            return Err(Error::Limit);
        }
        let parent = dir(r.output.parent().ok_or(Error::Invalid)?)?;
        let output = parent.join(r.output.file_name().ok_or(Error::Invalid)?);
        let runtime = dir(r.runtime)?;
        if output.starts_with(&source_path)
            || source_path.starts_with(&output)
            || output.starts_with(&runtime)
            || runtime.starts_with(&output)
        {
            return Err(Error::Invalid);
        }
        // Verify approved executables BEFORE staging. No executable is obtained from UI.
        for p in [r.translate, r.info, r.validator] {
            super::super::local_worker::verify(p).map_err(windows_worker::Error::Pack)?;
        }
        d.check()?;
        fs::create_dir(&output)?;
        let work = output.join(".worker");
        let tiled = matches!(r.source, Source::Tiles { .. });
        match r.source {
            Source::Raster { path, .. } => {
                fs::create_dir(&work)?;
                let parent = dir(path.parent().ok_or(Error::Invalid)?)?;
                copy_exact(
                    &parent,
                    path,
                    &work.join("input.tif"),
                    (input_bytes, &source_sha256),
                    &d,
                )?;
            }
            Source::Tiles {
                store, revision, ..
            } => {
                mosaic_export::stage_vrt_copy(store, revision, g, &work, 16 << 20, || {
                    d.check().is_err()
                })
                .map_err(Error::Mosaic)?;
            }
        }
        let work = dir(&work)?;
        let start = d.elapsed();
        call(
            &r,
            &work,
            r.translate,
            RasterAction::Convert {
                tiled,
                elevation: kind == Kind::Elevation,
                block: r.block,
                threads: r.threads,
            },
            &d,
        )?;
        let convert_ms = d.elapsed().saturating_sub(start);
        let candidate = work.join("output.cog.tif");
        let (bytes, sha256) = fingerprint(&work, &candidate, r.limits.max_file_bytes, &d)?;
        call(&r, &work, r.info, RasterAction::Info, &d)?;
        let info = serde_json::from_slice(&read_small(&work, "info.json", 4 << 20, &d)?)
            .map_err(|_| Error::Invalid)?;
        let overviews = validate_info(&info, g, r.epsg, kind, r.block)?;
        call(&r, &work, r.validator, RasterAction::Validate, &d)?;
        let check = read_small(&work, "validate.log", 4 << 20, &d)?;
        if !String::from_utf8_lossy(&check).contains("is a valid cloud optimized GeoTIFF") {
            return Err(Error::Invalid);
        }
        let start = d.elapsed();
        call(
            &r,
            &work,
            r.translate,
            RasterAction::Decode {
                elevation: kind == Kind::Elevation,
            },
            &d,
        )?;
        let mut decoded = raw_file(&work, "decoded.raw", g, kind, &d)?;
        match r.source {
            Source::Raster { .. } => {
                let p = work.join("input.tif");
                if fingerprint(&work, &p, input_bytes, &d)? != (input_bytes, source_sha256.clone())
                {
                    return Err(Error::Invalid);
                }
                let offset = canonical_header(&p, g, r.epsg, kind, input_bytes)?;
                compare_rows(
                    File::open(p)?,
                    offset,
                    &mut decoded,
                    g,
                    Window {
                        x: 0,
                        y: 0,
                        width: g.width,
                        height: g.height,
                    },
                    kind,
                    &d,
                )?;
            }
            Source::Tiles {
                store, revision, ..
            } => {
                let rev = store.revision(revision).map_err(Error::Store)?;
                for (i, t) in rev.tiles.values().enumerate() {
                    let p = work.join("tiles").join(format!("{i:06}.tif"));
                    if fingerprint(&work, &p, t.bytes, &d)? != (t.bytes, t.sha256.clone()) {
                        return Err(Error::Invalid);
                    }
                    mosaic_export::header(&p, t.window, g, r.epsg, t.bytes)
                        .map_err(Error::Mosaic)?;
                    compare_rows(File::open(p)?, 304, &mut decoded, g, t.window, kind, &d)?;
                }
            }
        }
        let readback_ms = d.elapsed().saturating_sub(start);
        let x = (u32::from(r.block) - 7).min(g.width - 1);
        let y = (u32::from(r.block) - 7).min(g.height - 1);
        let width = 37.min(g.width - x);
        let height = 29.min(g.height - y);
        let start = d.elapsed();
        call(
            &r,
            &work,
            r.translate,
            RasterAction::Window {
                x,
                y,
                width,
                height,
                elevation: kind == Kind::Elevation,
            },
            &d,
        )?;
        let window = raw_file(&work, "window.raw", Grid { width, height, ..g }, kind, &d)?;
        compare_rows(
            window,
            0,
            &mut decoded,
            g,
            Window {
                x,
                y,
                width,
                height,
            },
            kind,
            &d,
        )?;
        drop(decoded);
        let window_ms = d.elapsed().saturating_sub(start);
        let (n, after, _) = verify_source(&r, &d)?;
        if n != input_bytes
            || after != source_sha256
            || fingerprint(&work, &candidate, r.limits.max_file_bytes, &d)?
                != (bytes, sha256.clone())
        {
            return Err(Error::Invalid);
        }
        let vertical_datum = match r.source {
            Source::Raster { vertical_datum, .. } => vertical_datum.map(str::to_owned),
            _ => None,
        };
        let receipt = Receipt {
            version: 1,
            source_sha256,
            kind,
            epsg: r.epsg,
            vertical_datum,
            width: g.width,
            height: g.height,
            origin_x: g.origin_x,
            origin_y: g.origin_y,
            gsd: g.gsd,
            block: r.block,
            overviews,
            verified_pixels: raw_len(g)? / 4,
            checked_window: [x, y, width, height],
            bytes,
            sha256,
            provider_sha256: [
                r.translate.sha256.clone(),
                r.info.sha256.clone(),
                r.validator.sha256.clone(),
            ],
            elapsed_ms: d.elapsed(),
            convert_ms,
            readback_ms,
            window_ms,
        };
        let json = serde_json::to_vec(&receipt).map_err(|_| Error::Invalid)?;
        if json.len() > 16384 {
            return Err(Error::Limit);
        }
        d.check()?;
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(work.join("receipt.json"))?;
        f.write_all(&json)?;
        f.sync_all()?;
        drop(f);
        fs::hard_link(&candidate, output.join("raster.cog.tif"))?;
        d.check()?;
        fs::hard_link(work.join("receipt.json"), output.join("cog-receipt.json"))?;
        // Only remove this job's own staging directory after completion.
        let _ = fs::remove_dir_all(work);
        Ok(receipt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_grid_metadata_and_overview_chain() {
        let g = Grid {
            width: 512,
            height: 512,
            origin_x: 500000.,
            origin_y: 1200000.,
            gsd: 1.,
        };
        let mut v = serde_json::json!({"driverShortName":"GTiff","size":[512,512],
            "metadata":{"":{"AREA_OR_POINT":"Area"},"IMAGE_STRUCTURE":{"LAYOUT":"COG","COMPRESSION":"DEFLATE"}},
            "stac":{"proj:epsg":32648,"proj:projjson":{"id":{"authority":"EPSG","code":32648}}},
            "geoTransform":[500000.,1.,0.,1200000.,0.,-1.],
            "bands":[{"band":1,"type":"Float32","colorInterpretation":"Gray","block":[256,256],
                "noDataValue":"NaN","overviews":[{"size":[256,256]}]}]});
        assert_eq!(
            validate_info(&v, g, 32648, Kind::Elevation, 256).unwrap(),
            vec![[256, 256]]
        );
        assert!(validate_info(&v, g, 32649, Kind::Elevation, 256).is_err());
        v["bands"][0]["noDataValue"] = serde_json::json!(0);
        assert!(validate_info(&v, g, 32648, Kind::Elevation, 256).is_err());
        v["bands"][0]["noDataValue"] = serde_json::json!("NaN");
        v["bands"][0]["overviews"] = serde_json::json!([]);
        assert!(validate_info(&v, g, 32648, Kind::Elevation, 256).is_err());
    }
}
