//! Host-only, receipt-bound native CPU delivery of DSM/DTM, orthomosaic,
//! terrain GLB and optional ECEF 3D Tiles. No IPC or production enablement.
//! All output is a fresh private directory; only a fully checked receipt
//! indicates completion. GeoTIFFs are uncompressed, not COGs.
use super::{
    flight, fused_ply, jpeg_source,
    local_worker::Limits,
    pipeline,
    windows_dense::{DenseReceipt, SnapshotProof, SurfaceReceipt},
    windows_job::JobScope,
    Budget,
};
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::atomic::AtomicBool};

pub struct Request<'a> {
    pub scope: &'a JobScope<'a>,
    pub proof: &'a SnapshotProof,
    pub dense: &'a DenseReceipt,
    pub alignment: &'a flight::QualifiedAlignment,
    pub worker: &'a Path,
    pub surface_dir: &'a Path,
    pub surface: &'a SurfaceReceipt,
    pub output: &'a Path,
    pub cloud_policy: fused_ply::Policy,
    pub limits: Limits,
    pub budget: Budget,
    pub policy: Policy,
}

#[derive(Debug, Clone, Copy)]
pub struct LodPolicy {
    pub steps: u8,
    pub first_cell_m: f64,
    pub max_displacement_m: f64,
    pub max_uv_delta: f64,
    pub max_work_bytes: u64,
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub render: pipeline::Policy,
    pub images: jpeg_source::Policy,
    pub min_ortho_coverage: f64,
    pub max_file_bytes: u64,
    pub max_total_bytes: u64,
    pub max_vertices: usize,
    pub max_triangles: usize,
    pub max_edge_z: f32,
    pub include_3d_tiles: bool,
    /// Drape the exact orthomosaic, including its nodata alpha mask.
    pub texture: bool,
    /// Independent safe-reduction ladder; unsafe candidates are skipped.
    pub lod: Option<LodPolicy>,
    /// LAS coordinate quantization in metres; not a survey accuracy claim.
    pub las_scale_m: Option<f64>,
}

#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Timeout,
    Unsupported,
    Io(std::io::Error),
    Source(super::windows_dense::DenseError),
    Pipeline(pipeline::Error),
    Store(super::disk_store::Error),
    Mosaic(super::mosaic_export::Error),
    Tiff(super::geotiff::Error),
    Mesh(super::mesh::Error),
    Glb(super::glb_export::Error),
    Tiles(super::tileset::Error),
    Texture(super::texture_atlas::Error),
    Lod(super::mesh_lod::Error),
    Las(super::las_export::StreamError),
}
impl From<super::mesh_lod::Error> for Error {
    fn from(e: super::mesh_lod::Error) -> Self {
        Self::Lod(e)
    }
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Verify,
    Elevation,
    Orthomosaic,
    Mesh,
    Lod,
    PointCloud,
    Tiles,
    Complete,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub version: u32,
    pub sparse_id: uuid::Uuid,
    pub model_sha256: String,
    pub surface_sha256: String,
    pub cloud_sha256: String,
    pub alignment_sha256: String,
    pub epsg: u16,
    pub vertical_datum: String,
    pub origin_x: f64,
    pub origin_y: f64,
    pub gsd: f64,
    pub width: u32,
    pub height: u32,
    pub ortho_covered: u64,
    pub ortho_pixels: u64,
    pub mesh_vertices: usize,
    pub mesh_triangles: usize,
    #[serde(default)]
    pub textured: bool,
    #[serde(default)]
    pub lod_levels: usize,
    #[serde(default)]
    pub las_points: Option<u64>,
    #[serde(default)]
    pub las_scale_m: Option<f64>,
    pub artifacts: Vec<Artifact>,
}

fn validate(r: &Request<'_>) -> Result<(), Error> {
    let s = r.surface;
    let p = r.policy;
    let n = u64::from(s.width) * u64::from(s.height);
    if !r.worker.is_absolute()
        || !r.surface_dir.is_absolute()
        || !r.output.is_absolute()
        || !r.scope.input.is_absolute()
        || !r.scope.runs.is_absolute()
        || s.sparse_id != r.scope.id
        || s.model_sha256 != r.proof.model_sha256
        || s.snapshot_sha256 != r.proof.snapshot_sha256
        || s.cloud_sha256 != r.dense.cloud_sha256
        || s.model_sha256 != r.alignment.model_sha256()
        || s.epsg != r.alignment.epsg()
        || s.vertical_datum != r.alignment.vertical_datum()
        || !r.alignment.report.passed
        || !((32601..=32660).contains(&s.epsg) || (32701..=32760).contains(&s.epsg))
        || !s.gsd.is_finite()
        || s.gsd <= 0.
        || !s.origin_x.is_finite()
        || !s.origin_y.is_finite()
        || s.width < 2
        || s.height < 2
        || n > 4_000_000
        || !p.min_ortho_coverage.is_finite()
        || !(0. < p.min_ortho_coverage && p.min_ortho_coverage <= 1.)
        || !p.max_edge_z.is_finite()
        || p.max_edge_z <= 0.
        || p.max_vertices == 0
        || p.max_vertices > 4_000_000
        || p.max_triangles == 0
        || p.max_triangles > 8_000_000
        || (p.include_3d_tiles
            && (s.vertical_datum != "WGS84 ellipsoidal" || p.max_vertices > 1_000_000))
    {
        return Err(Error::Invalid);
    }
    // Conservative admission before creating a directory. This is not a hard
    // quota; the trusted host still owns enforced disk/memory containment.
    let host = r.budget.host_bytes / 2;
    let ortho_mem = p
        .render
        .source_bytes
        .checked_add(p.images.cache_bytes)
        .and_then(|v| v.checked_add(p.images.max_decode_bytes))
        .and_then(|v| v.checked_add(p.render.tiles.max_working_bytes))
        .and_then(|v| v.checked_add(p.render.tile_bytes))
        .and_then(|v| v.checked_add(n * 4))
        .ok_or(Error::Limit)?;
    let mesh_mem = (p.max_vertices as u64)
        .checked_mul(160)
        .and_then(|v| v.checked_add(p.max_triangles as u64 * 64))
        .and_then(|v| v.checked_add(n * 8))
        .ok_or(Error::Limit)?;
    if !super::local_worker::valid_limits(r.limits)
        || p.max_file_bytes < 304 + n * 4
        || p.max_file_bytes > r.limits.max_file_bytes
        || p.max_file_bytes > 256 << 20
        || p.max_total_bytes == 0
        || p.max_total_bytes > r.budget.scratch_bytes
        || p.render.output_bytes > p.max_total_bytes
        || p.render
            .output_bytes
            .checked_add(p.max_file_bytes)
            .is_none_or(|v| v > p.max_total_bytes)
        || (p.max_vertices as u64) < n
        || ortho_mem > host
        || n * 12 > host
        || mesh_mem > host
        || p.max_file_bytes > host
    {
        return Err(Error::Limit);
    }
    let texture_work = if p.texture {
        n.checked_mul(24)
            .and_then(|v| v.checked_add(p.max_file_bytes.checked_mul(2)?))
            .ok_or(Error::Limit)?
    } else {
        0
    };
    if mesh_mem.checked_add(texture_work).is_none_or(|v| v > host) {
        return Err(Error::Limit);
    }
    if let Some(lod) = p.lod {
        if !(1..=6).contains(&lod.steps)
            || !lod.first_cell_m.is_finite()
            || lod.first_cell_m <= 0.
            || !lod.max_displacement_m.is_finite()
            || lod.max_displacement_m <= 0.
            || !lod.max_uv_delta.is_finite()
            || !(0. ..=1.).contains(&lod.max_uv_delta)
            || lod.max_work_bytes == 0
            || lod.first_cell_m * 2f64.powi(i32::from(lod.steps) - 1) > 100_000.
        {
            return Err(Error::Invalid);
        }
        if mesh_mem
            .checked_add(texture_work)
            .and_then(|v| v.checked_add(lod.max_work_bytes))
            .is_none_or(|v| v > host)
        {
            return Err(Error::Limit);
        }
    }
    if let Some(scale) = p.las_scale_m {
        if !scale.is_finite() || !(0.000001..=1.).contains(&scale) {
            return Err(Error::Invalid);
        }
        if r.dense.points == 0
            || r.dense.points > u32::MAX as u64
            || r.dense
                .points
                .checked_mul(26)
                .and_then(|v| v.checked_add(321))
                .is_none_or(|v| v > p.max_file_bytes || v > p.max_total_bytes)
        {
            return Err(Error::Limit);
        }
    }
    Ok(())
}

pub fn run(
    r: Request<'_>,
    cancel: &AtomicBool,
    progress: impl FnMut(Stage, u64, u64),
) -> Result<Receipt, Error> {
    validate(&r)?;
    #[cfg(windows)]
    {
        native::run(r, cancel, progress)
    }
    #[cfg(not(windows))]
    {
        let _ = (r, cancel, progress);
        Err(Error::Unsupported)
    }
}

#[cfg(windows)]
mod native {
    use super::super::{
        disk_store, geotiff, glb_export, las_export, mesh, mesh_lod, mesh_simplify, mosaic_export,
        ortho, texture_atlas, tileset, windows_dense, windows_worker,
    };
    use super::*;
    use std::{
        collections::BTreeMap,
        fs::{self, File, OpenOptions},
        io::{Read, Write},
        path::PathBuf,
        sync::atomic::Ordering,
        time::Instant,
    };

    struct Deadline<'a> {
        start: Instant,
        limits: Limits,
        cancel: &'a AtomicBool,
    }
    impl<'a> Deadline<'a> {
        fn check(&self) -> Result<(), Error> {
            if self.cancel.load(Ordering::Acquire) {
                Err(Error::Cancelled)
            } else if self.start.elapsed() >= self.limits.timeout {
                Err(Error::Timeout)
            } else {
                Ok(())
            }
        }
        fn remaining(&self) -> Result<Limits, Error> {
            self.check()?;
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
    }

    fn root_dir(path: &Path) -> Result<PathBuf, Error> {
        let root = path.canonicalize()?;
        windows_worker::plain_path(&root, path, true).map_err(|_| Error::Invalid)?;
        Ok(root)
    }
    fn checked_bytes(
        root: &Path,
        path: &Path,
        len: u64,
        sha: &str,
        d: &Deadline<'_>,
    ) -> Result<Vec<u8>, Error> {
        d.check()?;
        if len == 0 || len > d.limits.max_file_bytes || !super::super::digest(sha) {
            return Err(Error::Invalid);
        }
        let meta = windows_worker::plain_path(root, path, false).map_err(|_| Error::Invalid)?;
        if meta.len() != len {
            return Err(Error::Invalid);
        }
        let mut data = Vec::with_capacity(len as usize);
        let mut file = File::open(path)?;
        let mut buf = [0u8; 65536];
        loop {
            d.check()?;
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            if (data.len() as u64 + n as u64) > len {
                return Err(Error::Invalid);
            }
            data.extend_from_slice(&buf[..n]);
        }
        if data.len() as u64 != len || disk_store::hash(&data) != sha {
            return Err(Error::Invalid);
        }
        Ok(data)
    }
    fn verify_file(
        root: &Path,
        path: &Path,
        len: u64,
        sha: &str,
        d: &Deadline<'_>,
    ) -> Result<(), Error> {
        use sha2::{Digest, Sha256};
        d.check()?;
        if len == 0 || len > d.limits.max_file_bytes || !super::super::digest(sha) {
            return Err(Error::Invalid);
        }
        let meta = windows_worker::plain_path(root, path, false).map_err(|_| Error::Invalid)?;
        if meta.len() != len {
            return Err(Error::Invalid);
        }
        let mut f = File::open(path)?;
        let mut h = Sha256::new();
        let mut count = 0u64;
        let mut b = [0u8; 65536];
        loop {
            d.check()?;
            let n = f.read(&mut b)?;
            if n == 0 {
                break;
            }
            count = count.checked_add(n as u64).ok_or(Error::Limit)?;
            if count > len {
                return Err(Error::Invalid);
            }
            h.update(&b[..n]);
        }
        if count != len || format!("{:x}", h.finalize()) != sha {
            return Err(Error::Invalid);
        }
        d.check()
    }
    fn read_surface(
        root: &Path,
        name: &str,
        r: &windows_dense::RasterReceipt,
        d: &Deadline<'_>,
    ) -> Result<Vec<f32>, Error> {
        let raw = checked_bytes(
            root,
            &root.join(name),
            r.cells.checked_mul(4).ok_or(Error::Limit)?,
            &r.sha256,
            d,
        )?;
        let mut covered = 0u64;
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        let mut out = Vec::with_capacity(r.cells as usize);
        for (i, v) in raw.chunks_exact(4).enumerate() {
            if i % 65536 == 0 {
                d.check()?;
            }
            let z = f32::from_le_bytes(v.try_into().unwrap());
            if z.is_infinite() {
                return Err(Error::Invalid);
            }
            if z.is_finite() {
                covered += 1;
                lo = lo.min(z);
                hi = hi.max(z);
            }
            out.push(z);
        }
        if covered != r.covered || lo != r.min_z || hi != r.max_z {
            return Err(Error::Invalid);
        }
        Ok(out)
    }

    struct Writer<'a> {
        root: PathBuf,
        policy: Policy,
        bytes: u64,
        artifacts: Vec<Artifact>,
        deadline: &'a Deadline<'a>,
    }
    impl Writer<'_> {
        fn admit(&self, size: u64) -> Result<(), Error> {
            self.deadline.check()?;
            if size == 0
                || size > self.policy.max_file_bytes
                || self
                    .bytes
                    .checked_add(size)
                    .is_none_or(|v| v > self.policy.max_total_bytes)
            {
                return Err(Error::Limit);
            }
            Ok(())
        }
        fn write_las(
            &mut self,
            r: &Request<'_>,
            worker: &Path,
            grid: ortho::Grid,
            scale: f64,
        ) -> Result<u64, Error> {
            let size = r
                .dense
                .points
                .checked_mul(26)
                .and_then(|v| v.checked_add(321))
                .ok_or(Error::Limit)?;
            self.admit(size)?;
            let path = self.root.join("cloud.las");
            let source = worker.join("dense/fused.ply");
            windows_worker::plain_path(worker, &source, false).map_err(|_| Error::Invalid)?;
            let mut file = OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(&path)?;
            let receipt = las_export::write_fused(
                File::open(source)?,
                &mut file,
                r.cloud_policy,
                r.alignment.transform(),
                r.dense.points,
                r.surface.epsg,
                scale,
                [grid.origin_x, grid.origin_y, f64::from(r.surface.dsm.min_z)],
                self.policy.max_file_bytes,
                || self.deadline.check().is_err(),
            )
            .map_err(Error::Las)?;
            file.sync_all()?;
            drop(file);
            if receipt.bytes != size {
                return Err(Error::Invalid);
            }
            self.deadline.check()?;
            let sha = flight::cloud_fingerprint(&path, size, self.deadline.cancel)
                .map_err(|_| Error::Invalid)?;
            verify_file(&self.root, &path, size, &sha, self.deadline)?;
            self.bytes += size;
            self.artifacts.push(Artifact {
                path: "cloud.las".into(),
                bytes: size,
                sha256: sha,
            });
            Ok(receipt.points)
        }
        fn write(&mut self, name: &str, bytes: &[u8]) -> Result<(), Error> {
            self.deadline.check()?;
            let size = bytes.len() as u64;
            if size == 0
                || size > self.policy.max_file_bytes
                || self
                    .bytes
                    .checked_add(size)
                    .is_none_or(|n| n > self.policy.max_total_bytes)
            {
                return Err(Error::Limit);
            }
            let path = self.root.join(name);
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?;
            for chunk in bytes.chunks(65536) {
                self.deadline.check()?;
                file.write_all(chunk)?;
            }
            file.sync_all()?;
            drop(file);
            let sha = disk_store::hash(bytes);
            // Verify on-disk bytes, not just memory.
            verify_file(&self.root, &path, size, &sha, self.deadline)?;
            self.bytes += size;
            self.artifacts.push(Artifact {
                path: name.to_owned(),
                bytes: size,
                sha256: sha,
            });
            Ok(())
        }
    }

    pub(super) fn run(
        r: Request<'_>,
        cancel: &AtomicBool,
        mut progress: impl FnMut(Stage, u64, u64),
    ) -> Result<Receipt, Error> {
        let d = Deadline {
            start: Instant::now(),
            limits: r.limits,
            cancel,
        };
        d.check()?;
        let s = r.surface;
        let p = r.policy;
        let surface = root_dir(r.surface_dir)?;
        let input = root_dir(r.scope.input)?;
        let source = root_dir(r.scope.runs)?.join(r.scope.id.to_string());
        let worker = root_dir(r.worker)?;
        let parent = root_dir(r.output.parent().ok_or(Error::Invalid)?)?;
        let output = parent.join(r.output.file_name().ok_or(Error::Invalid)?);
        for forbidden in [&surface, &input, &source, &worker] {
            if output.starts_with(forbidden) || forbidden.starts_with(&output) {
                return Err(Error::Invalid);
            }
        }
        progress(Stage::Verify, 0, 1);
        let model = windows_dense::verify_export_source(&r, d.remaining()?, cancel)
            .map_err(Error::Source)?;
        let surface_receipt_bytes = serde_json::to_vec(s).map_err(|_| Error::Invalid)?;
        let grid = ortho::Grid {
            origin_x: s.origin_x,
            origin_y: s.origin_y,
            gsd: s.gsd,
            width: s.width,
            height: s.height,
        };
        let dsm = read_surface(&surface, "dsm.raw", &s.dsm, &d)?;
        let dtm = read_surface(&surface, "dtm.raw", &s.dtm, &d)?;
        progress(Stage::Verify, 1, 1);
        d.check()?;
        // All product paths are fixed names in a fresh host-owned directory.
        fs::create_dir(&output)?;
        let output = root_dir(&output)?;
        let mut w = Writer {
            root: output.clone(),
            policy: p,
            bytes: 0,
            artifacts: Vec::new(),
            deadline: &d,
        };
        progress(Stage::Elevation, 0, 2);
        let tif = geotiff::elevation(grid, s.epsg, &dsm, p.max_file_bytes).map_err(Error::Tiff)?;
        w.write("dsm.tif", &tif)?;
        drop(tif);
        progress(Stage::Elevation, 1, 2);
        let tif = geotiff::elevation(grid, s.epsg, &dtm, p.max_file_bytes).map_err(Error::Tiff)?;
        w.write("dtm.tif", &tif)?;
        drop(tif);
        drop(dtm);
        progress(Stage::Elevation, 2, 2);

        let tile_root = output.join(".ortho-work");
        let store = disk_store::Store::open(&tile_root).map_err(Error::Store)?;
        let mut src = jpeg_source::Source::from_model(
            &model.images,
            surface.join("dsm.raw"),
            grid.width,
            grid.height,
            &model.views,
            r.alignment.transform(),
            &BTreeMap::new(),
            p.images,
        )
        .map_err(Error::Pipeline)?;
        progress(Stage::Orthomosaic, 0, 0);
        // Preserve enough scratch for the assembled raster before the renderer writes any tiles.
        let mut render_policy = p.render;
        let reserved = w
            .bytes
            .checked_add(304 + u64::from(grid.width) * u64::from(grid.height) * 4)
            .ok_or(Error::Limit)?;
        let available = p
            .max_total_bytes
            .checked_sub(reserved)
            .filter(|n| *n > 0)
            .ok_or(Error::Limit)?;
        render_policy.output_bytes = render_policy.output_bytes.min(available);
        let rendered = pipeline::run_controlled(
            &mut src,
            &store,
            0,
            "orthomosaic",
            grid,
            s.epsg,
            render_policy,
            || d.check().is_err(),
            |a, b| progress(Stage::Orthomosaic, a as u64, b as u64),
        )
        .map_err(Error::Pipeline)?;
        drop(src);
        d.check()?;
        if rendered.pixels != u64::from(grid.width) * u64::from(grid.height)
            || rendered.covered == 0
            || (rendered.covered as f64 / rendered.pixels as f64) < p.min_ortho_coverage
            || w.bytes
                .checked_add(rendered.written_bytes)
                .and_then(|v| v.checked_add(p.max_file_bytes))
                .is_none_or(|v| v > p.max_total_bytes)
        {
            return Err(Error::Limit);
        }
        let mosaic = mosaic_export::assemble_rgba(
            &store,
            rendered.revision,
            grid,
            s.epsg,
            p.max_file_bytes,
            || d.check().is_err(),
        )
        .map_err(Error::Mosaic)?;
        // Alpha coverage must be consistent with the renderer's reported coverage.
        let covered = mosaic[304..]
            .chunks_exact(4)
            .filter(|px| px[3] != 0)
            .count() as u64;
        if covered != rendered.covered {
            return Err(Error::Invalid);
        }
        w.write("orthomosaic.tif", &mosaic)?;
        let png = if p.texture {
            Some(
                texture_atlas::rgba_png(
                    grid.width,
                    grid.height,
                    &mosaic[304..],
                    p.max_file_bytes,
                    || d.check().is_err(),
                )
                .map_err(Error::Texture)?,
            )
        } else {
            None
        };
        drop(mosaic);
        drop(store);
        // Only remove our own fresh internal scratch after the assembled output is verified.
        fs::remove_dir_all(&tile_root)?;

        d.check()?;
        progress(Stage::Mesh, 0, 1);
        let mesh = mesh::terrain(
            grid,
            &dsm,
            f64::from(s.dsm.min_z),
            p.max_vertices,
            p.max_triangles,
            p.max_edge_z,
        )
        .map_err(Error::Mesh)?;
        let encode_mesh = |m: &mesh::Mesh| {
            match &png {
                Some(image) => glb_export::encode_png_rgba(m, s.epsg, image, p.max_file_bytes),
                None => glb_export::encode(m, s.epsg, p.max_file_bytes),
            }
            .map_err(Error::Glb)
        };
        let glb = encode_mesh(&mesh)?;
        w.write("terrain.glb", &glb)?;
        let base_hash = disk_store::hash(&glb);
        drop(glb);
        progress(Stage::Mesh, 1, 1);
        let mut lod_levels = 0usize;
        if let Some(policy) = p.lod {
            d.check()?;
            progress(Stage::Lod, 0, u64::from(policy.steps) + 1);
            let policies: Vec<_> = (0..policy.steps)
                .map(|i| mesh_simplify::Policy {
                    cell_size: policy.first_cell_m * 2f64.powi(i32::from(i)),
                    max_displacement: policy.max_displacement_m,
                    max_uv_delta: policy.max_uv_delta,
                    min_normal_cos: 0.5,
                    feature_normal_cos: 0.8,
                    max_vertices: p.max_vertices,
                    max_triangles: p.max_triangles,
                    max_work_bytes: policy.max_work_bytes,
                })
                .collect();
            fs::create_dir(output.join("lod"))?;
            fs::create_dir(output.join("lod/objects"))?;
            let mut manifest = mesh_lod::Manifest {
                version: 1,
                input_sha256: base_hash,
                epsg: s.epsg,
                origin: mesh.origin,
                levels: vec![],
            };
            mesh_lod::visit_levels::<Error>(
                &mesh,
                &policies,
                || d.check().is_err(),
                |m, error| {
                    let bytes = encode_mesh(m)?;
                    let sha = disk_store::hash(&bytes);
                    w.write(&format!("lod/objects/{sha}"), &bytes)?;
                    manifest.levels.push(mesh_lod::Level {
                        level: manifest.levels.len() as u32,
                        vertices: m.vertices.len() as u64,
                        triangles: m.triangles.len() as u64,
                        max_displacement: error,
                        sha256: sha,
                        bytes: bytes.len() as u64,
                    });
                    progress(
                        Stage::Lod,
                        manifest.levels.len() as u64,
                        u64::from(policy.steps) + 1,
                    );
                    Ok(())
                },
            )?;
            lod_levels = manifest.levels.len();
            w.write(
                "lod/mesh-lod.json",
                &serde_json::to_vec(&manifest).map_err(|_| Error::Invalid)?,
            )?;
        }
        let las_points = if let Some(scale) = p.las_scale_m {
            progress(Stage::PointCloud, 0, r.dense.points);
            let count = w.write_las(&r, &worker, grid, scale)?;
            progress(Stage::PointCloud, count, r.dense.points);
            Some(count)
        } else {
            None
        };
        if p.include_3d_tiles {
            d.check()?;
            progress(Stage::Tiles, 0, 1);
            let (leaf, glb) = match &png {
                Some(image) => {
                    tileset::terrain_leaf_textured(&mesh, s.epsg, p.max_file_bytes, image)
                }
                None => tileset::terrain_leaf(&mesh, s.epsg, p.max_file_bytes),
            }
            .map_err(Error::Tiles)?;
            let json = tileset::build(
                std::slice::from_ref(&leaf),
                usize::try_from(p.max_file_bytes.min(1 << 20)).map_err(|_| Error::Limit)?,
            )
            .map_err(Error::Tiles)?;
            fs::create_dir(output.join("content"))?;
            w.write(&format!("content/{}.glb", leaf.sha256), &glb)?;
            w.write("tileset.json", &json)?;
            progress(Stage::Tiles, 1, 1);
        }
        let receipt = Receipt {
            version: 1,
            sparse_id: r.scope.id,
            model_sha256: s.model_sha256.clone(),
            surface_sha256: disk_store::hash(&surface_receipt_bytes),
            cloud_sha256: s.cloud_sha256.clone(),
            alignment_sha256: s.alignment_sha256.clone(),
            epsg: s.epsg,
            vertical_datum: s.vertical_datum.clone(),
            origin_x: s.origin_x,
            origin_y: s.origin_y,
            gsd: s.gsd,
            width: s.width,
            height: s.height,
            ortho_covered: rendered.covered,
            ortho_pixels: rendered.pixels,
            mesh_vertices: mesh.vertices.len(),
            mesh_triangles: mesh.triangles.len(),
            textured: p.texture,
            lod_levels,
            las_points,
            las_scale_m: p.las_scale_m,
            artifacts: w.artifacts.clone(),
        };
        drop(mesh);
        drop(dsm);
        drop(model);
        // Recheck every input and output before the sole completion marker.
        windows_dense::verify_export_source(&r, d.remaining()?, cancel).map_err(Error::Source)?;
        for a in &receipt.artifacts {
            verify_file(&output, &output.join(&a.path), a.bytes, &a.sha256, &d)?;
        }
        let json = serde_json::to_vec(&receipt).map_err(|_| Error::Invalid)?;
        if json.len() > 16384
            || w.bytes
                .checked_add(json.len() as u64)
                .is_none_or(|n| n > p.max_total_bytes)
        {
            return Err(Error::Limit);
        }
        d.check()?;
        let tmp = output.join(format!(".export-{}.tmp", uuid::Uuid::new_v4()));
        let published = (|| {
            let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
            f.write_all(&json)?;
            f.sync_all()?;
            drop(f);
            d.check()?;
            fs::hard_link(&tmp, output.join("export-receipt.json"))?;
            Ok::<(), Error>(())
        })();
        let _ = fs::remove_file(tmp);
        published?;
        progress(Stage::Complete, 1, 1);
        Ok(receipt)
    }
}
