//! SPEC 098 Flycam 3D model: height-field Build Mesh from the verified DSM,
//! Build Texture from aligned undistorted images, and one package with
//! OBJ+MTL+JPG, GLB, georeference sidecars, a viewer scene, LOD 3D Tiles and
//! a receipt. The caller supplies a fresh private directory and publishes it
//! by rename only after success.
use super::{
    colmap_model, flight, images, jpeg, local_worker,
    mesh::{self, Mesh, Vertex},
    mesh_decimate,
    model_export::{self as export, Artifact, Frame, Out},
    model_texture::{self as texture, Mapping, View},
    ortho::Grid,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub const MIN_FACES: usize = 1_000;
pub const MAX_FACES: usize = 4_000_000;
/// Larger DSM grids are block-averaged before meshing.
pub const MAX_GRID_VERTICES: usize = 2_000_000;
pub const ELLIPSOIDAL: &str = "WGS84 ellipsoidal";
const SCENE_TRIANGLES: usize = 400_000;
const SCENE_TEXTURE: u32 = 4096;
const RECEIPT_BYTES: u64 = 1 << 20;

#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Empty,
    Io(std::io::Error),
    Texture(texture::Error),
    Decimate(mesh_decimate::Error),
    Export(export::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
impl From<export::Error> for Error {
    fn from(e: export::Error) -> Self {
        match e {
            export::Error::Cancelled | export::Error::Decimate(mesh_decimate::Error::Cancelled) => {
                Self::Cancelled
            }
            e => Self::Export(e),
        }
    }
}
impl From<texture::Error> for Error {
    fn from(e: texture::Error) -> Self {
        if e == texture::Error::Cancelled {
            Self::Cancelled
        } else {
            Self::Texture(e)
        }
    }
}
impl From<mesh_decimate::Error> for Error {
    fn from(e: mesh_decimate::Error) -> Self {
        if e == mesh_decimate::Error::Cancelled {
            Self::Cancelled
        } else {
            Self::Decimate(e)
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Mesh,
    Texture,
    Export,
    Tiles,
}
#[derive(Debug, Clone, Copy)]
pub struct Request {
    pub job_id: Uuid,
    pub product_id: Uuid,
    pub target_faces: usize,
    pub atlas_side: u32,
    pub max_hole_cells: usize,
    pub max_work_bytes: u64,
}
pub struct Source<'a> {
    pub grid: Grid,
    pub z: &'a [f32],
    pub epsg: u16,
    pub vertical_datum: &'a str,
    pub views: &'a [View],
    pub images: &'a [PathBuf],
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    /// Longitude, latitude (degrees) and height of the ENU origin.
    pub anchor: [f64; 3],
    pub triangles: usize,
    pub sha256: String,
}
/// Quality and provenance record; also the input of the PDF report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub version: u32,
    pub job_id: Uuid,
    pub product_id: Uuid,
    pub parent_model: Option<Uuid>,
    pub surface: String,
    pub epsg: u16,
    pub vertical_datum: String,
    pub origin: [f64; 3],
    pub target_faces: usize,
    pub triangles: usize,
    pub vertices: usize,
    pub dsm_step: u32,
    pub holes_filled_cells: u64,
    pub max_quadric_error_m: f64,
    pub mapping: Mapping,
    pub texture_mm_per_px: f64,
    pub texels_inside: u64,
    pub texels_covered: u64,
    pub views_used: usize,
    pub views_total: usize,
    pub scene: Option<Scene>,
    pub tiles: usize,
    pub mesh_sha256: String,
    pub files: Vec<Artifact>,
}

fn hash(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
/// Cameras of the qualified alignment in the project CRS, with image paths.
pub fn cameras(
    aligned: &flight::QualifiedAlignment,
    model: &local_worker::Prepared,
) -> Result<(Vec<View>, Vec<PathBuf>), Error> {
    let a = aligned.transform();
    let mut views = Vec::with_capacity(model.views.len());
    let mut paths = Vec::with_capacity(model.views.len());
    for v in &model.views {
        if !colmap_model::safe_name(&v.name) {
            return Err(Error::Invalid);
        }
        views.push(View {
            camera: colmap_model::align(v, a).map_err(|_| Error::Invalid)?,
            width: v.width,
            height: v.height,
        });
        paths.push(model.images.join(&v.name));
    }
    Ok((views, paths))
}
fn read_exact(path: &Path, cap: u64) -> Result<Vec<u8>, Error> {
    let m = fs::symlink_metadata(path)?;
    if !m.file_type().is_file() || m.len() == 0 || m.len() > cap {
        return Err(Error::Limit);
    }
    let mut b = Vec::with_capacity(m.len() as usize);
    File::open(path)?.take(m.len() + 1).read_to_end(&mut b)?;
    if b.len() as u64 != m.len() {
        return Err(Error::Invalid);
    }
    Ok(b)
}
/// Decoded undistorted image whose size must match its calibrated camera.
pub fn load_image(
    path: &Path,
    width: u32,
    height: u32,
    work: u64,
) -> Result<Vec<u8>, texture::Error> {
    let b = read_exact(path, 256 << 20).map_err(|_| texture::Error::Source)?;
    let limits = images::Limits {
        max_header_bytes: 1 << 20,
        max_side: 16384,
        max_pixels: 80_000_000,
    };
    let rgb = jpeg::decode(&b, limits, work).map_err(|_| texture::Error::Source)?;
    if rgb.dimensions != (images::Dimensions { width, height }) {
        return Err(texture::Error::Source);
    }
    Ok(rgb.pixels)
}

/// Fill interior nodata holes up to `max_cells` from their rim inwards;
/// holes touching the grid border or larger than the bound stay open.
fn fill_holes(
    z: &mut [f32],
    w: usize,
    h: usize,
    max_cells: usize,
    stop: &mut impl FnMut() -> bool,
) -> Result<u64, Error> {
    let mut seen = vec![false; z.len()];
    let (mut filled, mut comp, mut stack) = (0u64, Vec::new(), Vec::new());
    for start in 0..z.len() {
        if z[start].is_finite() || seen[start] {
            continue;
        }
        if stop() {
            return Err(Error::Cancelled);
        }
        comp.clear();
        seen[start] = true;
        stack.push(start);
        let mut border = false;
        while let Some(i) = stack.pop() {
            comp.push(i);
            let (x, y) = (i % w, i / w);
            border |= x == 0 || y == 0 || x + 1 == w || y + 1 == h;
            for (nx, ny) in [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ] {
                if nx < w && ny < h {
                    let j = ny * w + nx;
                    if !z[j].is_finite() && !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        if border || comp.len() > max_cells {
            continue;
        }
        let mut left = comp.clone();
        while !left.is_empty() {
            let mut layer = Vec::new();
            let mut rest = Vec::new();
            for &i in &left {
                let (x, y) = ((i % w) as isize, (i / w) as isize);
                let (mut sum, mut n) = (0f64, 0u32);
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let (nx, ny) = (x + dx, y + dy);
                        if nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h {
                            let v = z[ny as usize * w + nx as usize];
                            if v.is_finite() {
                                sum += f64::from(v);
                                n += 1;
                            }
                        }
                    }
                }
                if n > 0 {
                    layer.push((i, (sum / f64::from(n)) as f32));
                } else {
                    rest.push(i);
                }
            }
            if layer.is_empty() {
                break;
            }
            for (i, v) in layer {
                z[i] = v;
                filled += 1;
            }
            left = rest;
        }
    }
    Ok(filled)
}
pub struct HeightField {
    pub mesh: Mesh,
    pub step: u32,
    pub filled: u64,
    pub error_m: f64,
}
/// Block-average grids above `MAX_GRID_VERTICES`; a block needs half its cells finite.
fn downsample(grid: Grid, z: Vec<f32>) -> (Grid, Vec<f32>, usize) {
    let (w, h) = (grid.width as usize, grid.height as usize);
    let step = ((w * h) as f64 / MAX_GRID_VERTICES as f64)
        .sqrt()
        .ceil()
        .max(1.) as usize;
    if step == 1 {
        return (grid, z, 1);
    }
    // shortcut: partial edge blocks are centred as full blocks (< step/2 cells off); exact only for divisible grids.
    let (nw, nh) = (w.div_ceil(step), h.div_ceil(step));
    let mut out = vec![f32::NAN; nw * nh];
    for y in 0..nh {
        for x in 0..nw {
            let (mut sum, mut n, mut cells) = (0f64, 0usize, 0usize);
            for yy in y * step..((y + 1) * step).min(h) {
                for xx in x * step..((x + 1) * step).min(w) {
                    cells += 1;
                    let v = z[yy * w + xx];
                    if v.is_finite() {
                        sum += f64::from(v);
                        n += 1;
                    }
                }
            }
            if n > 0 && 2 * n >= cells {
                out[y * nw + x] = (sum / n as f64) as f32;
            }
        }
    }
    let g = Grid {
        gsd: grid.gsd * step as f64,
        width: nw as u32,
        height: nh as u32,
        ..grid
    };
    (g, out, step)
}
/// Closed 2.5D surface on the DSM grid: walls between cells are kept.
pub fn height_field(
    grid: Grid,
    z: &[f32],
    target: usize,
    max_hole_cells: usize,
    work: u64,
    mut stop: impl FnMut() -> bool,
) -> Result<HeightField, Error> {
    let (w, h) = (grid.width as usize, grid.height as usize);
    if w < 2
        || h < 2
        || z.len() != w * h
        || w * h > 64_000_000
        || !(MIN_FACES..=MAX_FACES).contains(&target)
    {
        return Err(Error::Invalid);
    }
    let mut z = z.to_vec();
    let filled = fill_holes(&mut z, w, h, max_hole_cells, &mut stop)?;
    let (grid, z, step) = downsample(grid, z);
    let base = z
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .fold(f32::INFINITY, f32::min);
    if !base.is_finite() {
        return Err(Error::Empty);
    }
    let full = mesh::terrain(grid, &z, f64::from(base).floor(), 4_000_000, 8_000_000, 1e4)
        .map_err(|e| {
            if e == mesh::Error::Limit {
                Error::Limit
            } else {
                Error::Invalid
            }
        })?;
    if full.triangles.is_empty() {
        return Err(Error::Empty);
    }
    drop(z);
    if stop() {
        return Err(Error::Cancelled);
    }
    let (mesh, error_m) = if full.triangles.len() > target {
        let q = mesh_decimate::decimate(&full, decimate_policy(target, work), stop)?;
        (q.mesh, q.max_error_m)
    } else {
        (full, 0.)
    };
    Ok(HeightField {
        mesh,
        step: step as u32,
        filled,
        error_m,
    })
}
fn decimate_policy(target: usize, work: u64) -> mesh_decimate::Policy {
    mesh_decimate::Policy {
        target_triangles: target,
        max_vertices: 4_000_000,
        max_triangles: 8_000_000,
        max_work_bytes: work,
    }
}

pub fn build(
    src: &Source<'_>,
    req: &Request,
    dir: &Path,
    mut stop: impl FnMut() -> bool,
    mut progress: impl FnMut(Stage, u64, u64),
) -> Result<Receipt, Error> {
    if !(64..=8192).contains(&req.atlas_side)
        || src.views.is_empty()
        || src.views.len() != src.images.len()
        || src.vertical_datum.is_empty()
        || src.vertical_datum.len() > 256
    {
        return Err(Error::Invalid);
    }
    progress(Stage::Mesh, 0, 1);
    let hf = height_field(
        src.grid,
        src.z,
        req.target_faces,
        req.max_hole_cells,
        req.max_work_bytes,
        &mut stop,
    )?;
    progress(Stage::Mesh, 1, 1);
    let mut mesh = hf.mesh;
    let mapping = Mapping::new(&mesh, req.atlas_side)?;
    let policy = texture::Policy {
        views_per_face: 4,
        min_cos: 0.1,
        depth_side: 1536,
        max_work_bytes: req.max_work_bytes,
    };
    let baked = texture::bake(
        &mesh,
        &mapping,
        src.views,
        |i| {
            load_image(
                &src.images[i],
                src.views[i].width,
                src.views[i].height,
                req.max_work_bytes,
            )
        },
        policy,
        &mut stop,
        |d, t| progress(Stage::Texture, d, t),
    )?;
    mapping.apply(&mut mesh)?;
    let r = Receipt {
        version: 1,
        job_id: req.job_id,
        product_id: req.product_id,
        parent_model: None,
        surface: "height_field".into(),
        epsg: src.epsg,
        vertical_datum: src.vertical_datum.into(),
        origin: mesh.origin,
        target_faces: req.target_faces,
        triangles: 0,
        vertices: 0,
        dsm_step: hf.step,
        holes_filled_cells: hf.filled,
        max_quadric_error_m: hf.error_m,
        mapping,
        texture_mm_per_px: mapping.texel_m * 1000.,
        texels_inside: baked.texels_inside,
        texels_covered: baked.texels_covered,
        views_used: baked.views_used,
        views_total: src.views.len(),
        scene: None,
        tiles: 0,
        mesh_sha256: String::new(),
        files: Vec::new(),
    };
    package(
        dir,
        &mesh,
        &baked.rgb,
        r,
        req.max_work_bytes,
        stop,
        progress,
    )
}

/// New model from an existing one: same texture, fewer faces.
pub fn decimate_model(
    src_dir: &Path,
    src: &Receipt,
    job_id: Uuid,
    target: usize,
    dir: &Path,
    work: u64,
    mut stop: impl FnMut() -> bool,
    mut progress: impl FnMut(Stage, u64, u64),
) -> Result<Receipt, Error> {
    if target < MIN_FACES || target >= src.triangles {
        return Err(Error::Invalid);
    }
    progress(Stage::Mesh, 0, 1);
    let mesh = read_mesh(&src_dir.join("mesh.bin"), &src.mesh_sha256, src.origin)?;
    let m = src.mapping;
    let image = verified(src_dir, src, "model.jpg", 256 << 20)?;
    let limits = images::Limits {
        max_header_bytes: 1 << 20,
        max_side: 8192,
        max_pixels: 1 << 26,
    };
    let atlas = jpeg::decode(&image, limits, work).map_err(|_| Error::Invalid)?;
    if atlas.dimensions
        != (images::Dimensions {
            width: m.width,
            height: m.height,
        })
    {
        return Err(Error::Invalid);
    }
    let q = mesh_decimate::decimate(&mesh, decimate_policy(target, work), &mut stop)?;
    drop(mesh);
    let mut mesh = q.mesh;
    m.apply(&mut mesh)?;
    progress(Stage::Mesh, 1, 1);
    let r = Receipt {
        job_id,
        parent_model: Some(src.job_id),
        target_faces: target,
        // Both reductions bound distances to their own input planes.
        max_quadric_error_m: src.max_quadric_error_m + q.max_error_m,
        scene: None,
        tiles: 0,
        mesh_sha256: String::new(),
        files: Vec::new(),
        ..src.clone()
    };
    package(dir, &mesh, &atlas.pixels, r, work, stop, progress)
}

fn sidecar(r: &Receipt, frame: Option<&Frame>) -> serde_json::Value {
    serde_json::json!({
        "format": "OpenVietGIS photogrammetry model", "version": 1,
        "crs": {"epsg": r.epsg, "vertical_datum": r.vertical_datum,
            "wkt": export::utm_wkt(r.epsg).map(|_| "model.prj")},
        "units": "metre",
        "offset": r.origin,
        "obj": {"file": "model.obj", "axes": "x east, y north, z up",
            "projected": "vertex + offset"},
        "glb": {"file": "model.glb", "axes": "glTF y-up: (east, up, -north)",
            "projected": "(x, -z, y) + offset; node extras.projectedOrigin = offset"},
        "texture": {"file": "model.jpg", "width": r.mapping.width, "height": r.mapping.height,
            "mm_per_px": r.texture_mm_per_px},
        "enu_origin": frame.map(|f| serde_json::json!({"longitude": f.lon, "latitude": f.lat, "height": f.height})),
        "tileset": (r.tiles > 0).then_some("tileset/tileset.json"),
        "tileset_note": if r.tiles > 0 { "heights are WGS84 ellipsoidal" } else { "3D Tiles need WGS 84 / UTM and WGS84 ellipsoidal heights" },
        "triangles": r.triangles, "vertices": r.vertices,
    })
}
fn package(
    dir: &Path,
    mesh: &Mesh,
    atlas: &[u8],
    mut r: Receipt,
    work: u64,
    mut stop: impl FnMut() -> bool,
    mut progress: impl FnMut(Stage, u64, u64),
) -> Result<Receipt, Error> {
    let m = r.mapping;
    let mut out = Out::new(dir);
    progress(Stage::Export, 0, 3);
    let image = export::jpeg(atlas, m.width, m.height, 90)?;
    out.write("model.jpg", &image)?;
    export::write_obj(&mut out, mesh, &mut stop)?;
    out.write("model.glb", &export::glb(mesh, r.epsg, &image)?)?;
    drop(image);
    progress(Stage::Export, 1, 3);
    r.triangles = mesh.triangles.len();
    r.vertices = mesh.vertices.len();
    // Only WGS 84 / UTM has a geodetic placement here.
    let frame = Frame::new(r.epsg, mesh.origin).ok();
    if let Some(wkt) = export::utm_wkt(r.epsg) {
        out.write("model.prj", wkt.as_bytes())?;
    }
    if let Some(f) = &frame {
        let (glb, n) = export::scene(
            mesh,
            &m,
            atlas,
            f,
            SCENE_TRIANGLES,
            SCENE_TEXTURE,
            work,
            &mut stop,
        )?;
        out.write("scene.glb", &glb)?;
        r.scene = Some(Scene {
            anchor: [f.lon, f.lat, f.height],
            triangles: n,
            sha256: hash(&glb),
        });
        progress(Stage::Export, 2, 3);
        // Orthometric heights would misplace tiles by the geoid undulation.
        if r.vertical_datum == ELLIPSOIDAL {
            progress(Stage::Tiles, 0, 1);
            let p = export::TilePolicy {
                max_depth: 3,
                leaf_triangles: 100_000,
                parent_texture: 1024,
                leaf_texture: 4096,
                max_work_bytes: work,
            };
            r.tiles = export::tileset(&mut out, mesh, &m, atlas, f, p, &mut stop)?;
            progress(Stage::Tiles, 1, 1);
        }
    }
    out.write(
        "model.json",
        &serde_json::to_vec_pretty(&sidecar(&r, frame.as_ref())).map_err(|_| Error::Invalid)?,
    )?;
    if stop() {
        return Err(Error::Cancelled);
    }
    // Project-private input for later decimation; not part of the export.
    let bin = encode_mesh(mesh);
    r.mesh_sha256 = hash(&bin);
    write_new(&dir.join("mesh.bin"), &bin)?;
    r.files = out.files;
    write_new(
        &dir.join("receipt.json"),
        &serde_json::to_vec_pretty(&r).map_err(|_| Error::Invalid)?,
    )?;
    progress(Stage::Export, 3, 3);
    Ok(r)
}
fn write_new(path: &Path, b: &[u8]) -> Result<(), Error> {
    let mut f = File::options().write(true).create_new(true).open(path)?;
    f.write_all(b)?;
    f.sync_all()?;
    Ok(())
}
const MESH_MAGIC: &[u8; 8] = b"OVGMESH1";
fn encode_mesh(m: &Mesh) -> Vec<u8> {
    let mut b = Vec::with_capacity(16 + m.vertices.len() * 12 + m.triangles.len() * 12);
    b.extend(MESH_MAGIC);
    b.extend((m.vertices.len() as u32).to_le_bytes());
    b.extend((m.triangles.len() as u32).to_le_bytes());
    for v in &m.vertices {
        v.xyz.iter().for_each(|x| b.extend(x.to_le_bytes()));
    }
    for t in &m.triangles {
        t.iter().for_each(|x| b.extend(x.to_le_bytes()));
    }
    b
}
fn read_mesh(path: &Path, sha256: &str, origin: [f64; 3]) -> Result<Mesh, Error> {
    let b = read_exact(path, 16 + 12 * 8_000_000 + 12 * 8_000_000)?;
    if hash(&b) != sha256 || b.len() < 16 || &b[..8] != MESH_MAGIC {
        return Err(Error::Invalid);
    }
    let word = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap_or([0; 4]));
    let (nv, nt) = (word(8) as usize, word(12) as usize);
    if nv > 4_000_000 || nt > 8_000_000 || b.len() != 16 + nv * 12 + nt * 12 {
        return Err(Error::Invalid);
    }
    let vertices = (0..nv)
        .map(|i| Vertex {
            xyz: std::array::from_fn(|k| f32::from_bits(word(16 + i * 12 + k * 4))),
            uv: [0.; 2],
        })
        .collect::<Vec<_>>();
    let at = 16 + nv * 12;
    let triangles = (0..nt)
        .map(|i| std::array::from_fn(|k| word(at + i * 12 + k * 4)))
        .collect::<Vec<[u32; 3]>>();
    if vertices
        .iter()
        .any(|v| !v.xyz.iter().all(|x| x.is_finite()))
        || triangles.iter().flatten().any(|&i| i as usize >= nv)
    {
        return Err(Error::Invalid);
    }
    Ok(Mesh {
        origin,
        vertices,
        triangles,
    })
}
fn verified(dir: &Path, r: &Receipt, name: &str, cap: u64) -> Result<Vec<u8>, Error> {
    let a = r
        .files
        .iter()
        .find(|a| a.path == name)
        .ok_or(Error::Invalid)?;
    let b = read_exact(&dir.join(name), cap)?;
    if b.len() as u64 != a.bytes || hash(&b) != a.sha256 {
        return Err(Error::Invalid);
    }
    Ok(b)
}
/// Reopen a published model; every listed file must exist with its size.
pub fn open(dir: &Path, id: Uuid) -> Result<Receipt, Error> {
    let r: Receipt = serde_json::from_slice(&read_exact(&dir.join("receipt.json"), RECEIPT_BYTES)?)
        .map_err(|_| Error::Invalid)?;
    let mut names = std::collections::BTreeSet::new();
    if r.version != 1
        || r.job_id != id
        || !r.mapping.valid()
        || r.triangles == 0
        || !digest(&r.mesh_sha256)
        || r.files.is_empty()
        || r.files.len() > 256
        || r.scene
            .as_ref()
            .is_some_and(|s| !digest(&s.sha256) || !s.anchor.iter().all(|v| v.is_finite()))
        || r.files
            .iter()
            .any(|a| !export::safe_path(&a.path) || !digest(&a.sha256) || !names.insert(&a.path))
    {
        return Err(Error::Invalid);
    }
    for a in &r.files {
        let m = fs::symlink_metadata(dir.join(&a.path))?;
        if !m.file_type().is_file() || m.len() != a.bytes {
            return Err(Error::Invalid);
        }
    }
    Ok(r)
}
/// Verified viewer scene of a published model.
pub fn scene(dir: &Path, r: &Receipt) -> Result<(Scene, Vec<u8>), Error> {
    let s = r.scene.clone().ok_or(Error::Invalid)?;
    let b = verified(dir, r, "scene.glb", 128 << 20)?;
    if hash(&b) != s.sha256 {
        return Err(Error::Invalid);
    }
    Ok((s, b))
}
/// Copy the exported files (not the private mesh) and re-verify each digest.
pub fn copy_package(
    dir: &Path,
    r: &Receipt,
    dest: &Path,
    mut stop: impl FnMut() -> bool,
) -> Result<(), Error> {
    let mut out = Out::new(dest);
    for a in &r.files {
        if stop() {
            return Err(Error::Cancelled);
        }
        let mut f = File::open(dir.join(&a.path))?;
        out.stream(&a.path, |w| {
            std::io::copy(&mut (&mut f).take(a.bytes + 1), w)?;
            Ok(())
        })?;
    }
    for (a, b) in r.files.iter().zip(&out.files) {
        if a != b {
            return Err(Error::Invalid);
        }
    }
    write_new(
        &dest.join("receipt.json"),
        &serde_json::to_vec_pretty(r).map_err(|_| Error::Invalid)?,
    )
}

#[cfg(test)]
mod tests {
    use super::super::{
        model_export::tests::{validate_glb, Temp},
        model_texture::tests::top_image,
        ortho::Camera,
    };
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
    #[test]
    fn fills_small_interior_holes_only() {
        let (w, h) = (40usize, 30usize);
        let mut z = vec![5f32; w * h];
        for i in [10 * w + 10, 10 * w + 11, 11 * w + 10, 11 * w + 11, 3] {
            z[i] = f32::NAN;
        }
        for y in 15..25 {
            for x in 15..25 {
                z[y * w + x] = f32::NAN;
            }
        }
        let q = height_field(grid(40, 30), &z, 1000, 16, 1 << 28, || false).unwrap();
        assert_eq!(q.filled, 4);
        assert_eq!(q.step, 1);
        assert!(q.mesh.triangles.len() <= 1000);
        // The border notch and the 100-cell hole stay open.
        let mut probe = z.clone();
        fill_holes(&mut probe, w, h, 16, &mut || false).unwrap();
        assert!(probe[3].is_nan() && probe[20 * w + 20].is_nan() && probe[10 * w + 10] == 5.);
        let mut big = vec![1f32; 2001 * 1500];
        big[1] = 3.;
        big[2001 + 1] = f32::NAN;
        (big[2001 * 2 + 2], big[2001 * 3 + 2]) = (f32::NAN, f32::NAN);
        big[2001 * 2 + 3] = f32::NAN;
        let (g, d, step) = downsample(grid(2001, 1500), big);
        assert_eq!((step, g.width, g.height, g.gsd), (2, 1001, 750, 1.));
        assert!((d[0] - 5. / 3.).abs() < 1e-6);
        assert!(d[1001 + 1].is_nan() && d.len() == 1001 * 750);
        assert_eq!(d[1000], 1.);
    }
    #[test]
    fn builds_reopens_decimates_and_exports_a_package() {
        let dir = Temp::new();
        let jpg = dir.path().join("top.jpg");
        fs::write(&jpg, export::jpeg(&top_image(), 64, 64, 95).unwrap()).unwrap();
        let view = View {
            camera: Camera {
                world_to_camera: [[1., 0., 0.], [0., -1., 0.], [0., 0., -1.]],
                center: [500015., 1199990., 30.],
                fx: 32.,
                fy: 32.,
                cx: 32.,
                cy: 32.,
            },
            width: 64,
            height: 64,
        };
        let z = vec![2f32; 60 * 40];
        let src = Source {
            grid: grid(60, 40),
            z: &z,
            epsg: 32648,
            vertical_datum: ELLIPSOIDAL,
            views: &[view],
            images: &[jpg],
        };
        let id = Uuid::new_v4();
        let req = Request {
            job_id: id,
            product_id: Uuid::new_v4(),
            target_faces: 3000,
            atlas_side: 128,
            max_hole_cells: 64,
            max_work_bytes: 1 << 28,
        };
        let a = dir.path().join("a");
        fs::create_dir(&a).unwrap();
        let r = build(&src, &req, &a, || false, |_, _, _| {}).unwrap();
        assert!(r.triangles <= 3000 && r.vertices > 0 && r.tiles >= 1);
        assert_eq!(r.texels_covered, r.texels_inside);
        assert!((r.texture_mm_per_px - 29.5 / 124. * 1000.).abs() < 1.);
        let o = open(&a, id).unwrap();
        // serde_json may round f64 by one ulp; files and digests must match exactly.
        assert_eq!(
            (o.files, o.mesh_sha256, o.triangles),
            (r.files.clone(), r.mesh_sha256.clone(), r.triangles)
        );
        validate_glb(&fs::read(a.join("model.glb")).unwrap());
        let (s, glb) = scene(&a, &r).unwrap();
        assert!((s.anchor[0] - 105.).abs() < 0.01 && s.anchor[2] == 2.);
        validate_glb(&glb);
        let side: serde_json::Value =
            serde_json::from_slice(&fs::read(a.join("model.json")).unwrap()).unwrap();
        assert_eq!(side["offset"][0], 500000.);
        assert_eq!(side["tileset"], "tileset/tileset.json");
        // West half of the overhead image is red, east half blue.
        let atlas = jpeg::decode(
            &fs::read(a.join("model.jpg")).unwrap(),
            images::Limits {
                max_header_bytes: 1 << 20,
                max_side: 8192,
                max_pixels: 1 << 26,
            },
            1 << 28,
        )
        .unwrap();
        let px = |x: usize| &atlas.pixels[(40 * r.mapping.width as usize + x) * 3..][..3];
        assert!(px(20)[0] > 200 && px(20)[2] < 60);
        assert!(px(100)[2] > 200 && px(100)[0] < 60);

        let b = dir.path().join("b");
        fs::create_dir(&b).unwrap();
        let id2 = Uuid::new_v4();
        let d = decimate_model(&a, &r, id2, 1500, &b, 1 << 28, || false, |_, _, _| {}).unwrap();
        assert!(d.triangles <= 1500 && d.parent_model == Some(id));
        assert_eq!(d.mapping, r.mapping);
        assert!(decimate_model(
            &a,
            &r,
            id2,
            5000,
            &dir.path().join("c"),
            1 << 28,
            || false,
            |_, _, _| {}
        )
        .is_err());

        let e = dir.path().join("export");
        fs::create_dir(&e).unwrap();
        copy_package(&b, &d, &e, || false).unwrap();
        assert!(e.join("model.obj").is_file() && !e.join("mesh.bin").exists());
        assert_eq!(open(&e, id2).unwrap().files, d.files);
        fs::write(b.join("mesh.bin"), b"tampered").unwrap();
        assert!(decimate_model(
            &b,
            &d,
            Uuid::new_v4(),
            1000,
            &dir.path().join("x"),
            1 << 28,
            || false,
            |_, _, _| {}
        )
        .is_err());
    }
}
