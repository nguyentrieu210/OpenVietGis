//! Textured model writers (SPEC 098): OBJ+MTL+JPG, GLB with the JPEG atlas
//! embedded, georeference sidecars, a bounded viewer scene and a 3D Tiles 1.1
//! quadtree with LOD. Leaves keep full resolution; parents are decimated with
//! locked borders, so neighbouring tiles share vertices and do not crack.
use super::{
    glb_export,
    mesh::Mesh,
    mesh_decimate,
    model_texture::Mapping,
    preview,
    vector::{dot, sub},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};

#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Io(std::io::Error),
    Encode,
    Decimate(mesh_decimate::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
}
/// Relative package path: lowercase-safe segments only, never `..`.
pub fn safe_path(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 128
        && p.split('/').all(|s| {
            !s.is_empty()
                && !s.starts_with('.')
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        })
}
/// Writes fresh files under one directory and records their digests.
pub struct Out {
    dir: PathBuf,
    pub files: Vec<Artifact>,
}
struct Hashing<W: Write> {
    inner: W,
    hash: Sha256,
    bytes: u64,
}
impl<W: Write> Write for Hashing<W> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let n = self.inner.write(b)?;
        self.hash.update(&b[..n]);
        self.bytes += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}
impl Out {
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_owned(),
            files: Vec::new(),
        }
    }
    fn create(&self, rel: &str) -> Result<File, Error> {
        if !safe_path(rel) {
            return Err(Error::Invalid);
        }
        let path = self.dir.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        Ok(File::options().write(true).create_new(true).open(path)?)
    }
    pub fn stream(
        &mut self,
        rel: &str,
        f: impl FnOnce(&mut dyn Write) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut w = Hashing {
            inner: BufWriter::new(self.create(rel)?),
            hash: Sha256::new(),
            bytes: 0,
        };
        f(&mut w)?;
        w.flush()?;
        let file = w.inner.into_inner().map_err(|e| e.into_error())?;
        file.sync_all()?;
        self.files.push(Artifact {
            path: rel.to_owned(),
            bytes: w.bytes,
            sha256: format!("{:x}", w.hash.finalize()),
        });
        Ok(())
    }
    pub fn write(&mut self, rel: &str, bytes: &[u8]) -> Result<(), Error> {
        self.stream(rel, |w| Ok(w.write_all(bytes)?))
    }
}

pub fn jpeg(rgb: &[u8], width: u32, height: u32, quality: u8) -> Result<Vec<u8>, Error> {
    if width == 0
        || height == 0
        || width > 16384
        || height > 16384
        || rgb.len() as u64 != u64::from(width) * u64::from(height) * 3
    {
        return Err(Error::Invalid);
    }
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, quality)
        .encode(
            rgb,
            width as u16,
            height as u16,
            jpeg_encoder::ColorType::Rgb,
        )
        .map_err(|_| Error::Encode)?;
    Ok(out)
}
/// Area-averaged crop/resize of an RGB raster; `ow`/`oh` ≤ crop size.
pub fn resample(rgb: &[u8], w: u32, rect: [u32; 4], ow: u32, oh: u32) -> Vec<u8> {
    let [x0, y0, cw, ch] = rect.map(|v| v as usize);
    let (w, ow, oh) = (w as usize, ow.max(1) as usize, oh.max(1) as usize);
    let mut out = Vec::with_capacity(ow * oh * 3);
    for oy in 0..oh {
        let (sy0, sy1) = (
            oy * ch / oh,
            ((oy + 1) * ch).div_ceil(oh).max(oy * ch / oh + 1),
        );
        for ox in 0..ow {
            let (sx0, sx1) = (
                ox * cw / ow,
                ((ox + 1) * cw).div_ceil(ow).max(ox * cw / ow + 1),
            );
            let mut sum = [0u64; 3];
            for y in sy0..sy1 {
                for x in sx0..sx1 {
                    let i = ((y0 + y) * w + x0 + x) * 3;
                    for k in 0..3 {
                        sum[k] += u64::from(rgb[i + k]);
                    }
                }
            }
            let n = ((sy1 - sy0) * (sx1 - sx0)) as u64;
            out.extend(sum.map(|s| ((s + n / 2) / n) as u8));
        }
    }
    out
}

/// OBJ text in local metres (Z up) relative to the sidecar offset.
pub fn write_obj(out: &mut Out, mesh: &Mesh, mut stop: impl FnMut() -> bool) -> Result<(), Error> {
    out.write(
        "model.mtl",
        b"# OpenVietGIS photogrammetry model\nnewmtl textured\nKa 1 1 1\nKd 1 1 1\nKs 0 0 0\nd 1\nillum 1\nmap_Kd model.jpg\n",
    )?;
    out.stream("model.obj", |w| {
        writeln!(w, "# OpenVietGIS photogrammetry model. Metres relative to the offset in model.json; Z up.")?;
        writeln!(w, "mtllib model.mtl\no model")?;
        for (i, v) in mesh.vertices.iter().enumerate() {
            if i % 65536 == 0 && stop() {
                return Err(Error::Cancelled);
            }
            writeln!(w, "v {:.4} {:.4} {:.4}", v.xyz[0], v.xyz[1], v.xyz[2])?;
        }
        for v in &mesh.vertices {
            // OBJ texture rows grow upward; glTF and the atlas grow downward.
            writeln!(w, "vt {:.6} {:.6}", v.uv[0], 1. - v.uv[1])?;
        }
        writeln!(w, "usemtl textured")?;
        for (i, t) in mesh.triangles.iter().enumerate() {
            if i % 65536 == 0 && stop() {
                return Err(Error::Cancelled);
            }
            let [a, b, c] = t.map(|v| v + 1);
            writeln!(w, "f {a}/{a} {b}/{b} {c}/{c}")?;
        }
        Ok(())
    })
}
pub fn utm_wkt(epsg: u16) -> Option<String> {
    let (zone, south) = match epsg {
        32601..=32660 => (epsg - 32600, false),
        32701..=32760 => (epsg - 32700, true),
        _ => return None,
    };
    let meridian = -183 + 6 * i32::from(zone);
    Some(format!(
        "PROJCS[\"WGS 84 / UTM zone {zone}{h}\",GEOGCS[\"WGS 84\",DATUM[\"WGS_1984\",SPHEROID[\"WGS 84\",6378137,298.257223563,AUTHORITY[\"EPSG\",\"7030\"]],AUTHORITY[\"EPSG\",\"6326\"]],PRIMEM[\"Greenwich\",0,AUTHORITY[\"EPSG\",\"8901\"]],UNIT[\"degree\",0.0174532925199433,AUTHORITY[\"EPSG\",\"9122\"]],AUTHORITY[\"EPSG\",\"4326\"]],PROJECTION[\"Transverse_Mercator\"],PARAMETER[\"latitude_of_origin\",0],PARAMETER[\"central_meridian\",{meridian}],PARAMETER[\"scale_factor\",0.9996],PARAMETER[\"false_easting\",500000],PARAMETER[\"false_northing\",{north}],UNIT[\"metre\",1,AUTHORITY[\"EPSG\",\"9001\"]],AXIS[\"Easting\",EAST],AXIS[\"Northing\",NORTH],AUTHORITY[\"EPSG\",\"{epsg}\"]]",
        h = if south { "S" } else { "N" },
        north = if south { 10_000_000 } else { 0 },
    ))
}

fn ecef(lon: f64, lat: f64, h: f64) -> [f64; 3] {
    let (sl, cl) = lon.to_radians().sin_cos();
    let (sp, cp) = lat.to_radians().sin_cos();
    let a = 6378137f64;
    let e2 = 0.0066943799901413165f64;
    let n = a / (1. - e2 * sp * sp).sqrt();
    [
        (n + h) * cp * cl,
        (n + h) * cp * sl,
        (n * (1. - e2) + h) * sp,
    ]
}
/// East-north-up frame at a projected origin; heights as declared.
#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub lon: f64,
    pub lat: f64,
    pub height: f64,
    epsg: u16,
    ecef: [f64; 3],
    axes: [[f64; 3]; 3],
}
impl Frame {
    pub fn new(epsg: u16, origin: [f64; 3]) -> Result<Self, Error> {
        let [lon, lat] = preview::lonlat(epsg, origin[0], origin[1]).map_err(|_| Error::Invalid)?;
        if !origin[2].is_finite() || origin[2].abs() > 10000. || lat.abs() > 85. {
            return Err(Error::Invalid);
        }
        let (sl, cl) = lon.to_radians().sin_cos();
        let (sp, cp) = lat.to_radians().sin_cos();
        Ok(Self {
            lon,
            lat,
            height: origin[2],
            epsg,
            ecef: ecef(lon, lat, origin[2]),
            axes: [
                [-sl, cl, 0.],
                [-sp * cl, -sp * sl, cp],
                [cp * cl, cp * sl, sp],
            ],
        })
    }
    /// Column-major ENU-to-ECEF matrix for a tileset root `transform`.
    pub fn transform(&self) -> [f64; 16] {
        let [e, n, u] = self.axes;
        let t = self.ecef;
        [
            e[0], e[1], e[2], 0., n[0], n[1], n[2], 0., u[0], u[1], u[2], 0., t[0], t[1], t[2], 1.,
        ]
    }
    /// Mesh-local projected vertex to ENU metres and geodetic radians/height.
    fn convert(&self, origin: [f64; 3], p: [f32; 3]) -> Result<([f32; 3], [f64; 3]), Error> {
        let [lon, lat] = preview::lonlat(
            self.epsg,
            origin[0] + f64::from(p[0]),
            origin[1] + f64::from(p[1]),
        )
        .map_err(|_| Error::Invalid)?;
        let h = origin[2] + f64::from(p[2]);
        let d = sub(ecef(lon, lat, h), self.ecef);
        let enu = self.axes.map(|a| dot(a, d) as f32);
        if !h.is_finite() || h.abs() > 10000. || enu.iter().any(|v| !v.is_finite() || v.abs() > 1e5)
        {
            return Err(Error::Limit);
        }
        Ok((enu, [lon.to_radians(), lat.to_radians(), h]))
    }
    /// Returns the mesh in ENU (origin zero) and its region bounding volume.
    fn enu(&self, mesh: &Mesh) -> Result<(Mesh, [f64; 6]), Error> {
        let mut out = mesh.clone();
        out.origin = [0.; 3];
        let mut r = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ];
        for v in &mut out.vertices {
            let (enu, g) = self.convert(mesh.origin, v.xyz)?;
            v.xyz = enu;
            r = [
                r[0].min(g[0]),
                r[1].min(g[1]),
                r[2].max(g[0]),
                r[3].max(g[1]),
                r[4].min(g[2]),
                r[5].max(g[2]),
            ];
        }
        Ok((out, r))
    }
}

fn reduce(
    mesh: &Mesh,
    target: usize,
    work: u64,
    stop: impl FnMut() -> bool,
) -> Result<(Mesh, f64), Error> {
    if mesh.triangles.len() <= target {
        return Ok((mesh.clone(), 0.));
    }
    let q = mesh_decimate::decimate(
        mesh,
        mesh_decimate::Policy {
            target_triangles: target,
            max_vertices: 4_000_000,
            max_triangles: 8_000_000,
            max_work_bytes: work,
        },
        stop,
    )
    .map_err(Error::Decimate)?;
    Ok((q.mesh, q.max_error_m))
}
/// Crop the atlas to the mesh's UV bounds, shrink to `max_side`, remap UVs.
fn texture(mesh: &mut Mesh, m: &Mapping, atlas: &[u8], max_side: u32) -> Result<Vec<u8>, Error> {
    let (w, h) = (f64::from(m.width), f64::from(m.height));
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for v in &mesh.vertices {
        let p = [f64::from(v.uv[0]) * w, f64::from(v.uv[1]) * h];
        for i in 0..2 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    let x0 = (lo[0].floor() - 1.).max(0.) as u32;
    let y0 = (lo[1].floor() - 1.).max(0.) as u32;
    let x1 = ((hi[0].ceil() + 1.) as u32).clamp(x0 + 1, m.width);
    let y1 = ((hi[1].ceil() + 1.) as u32).clamp(y0 + 1, m.height);
    let (cw, ch) = (x1 - x0, y1 - y0);
    let s = (f64::from(max_side) / f64::from(cw.max(ch))).min(1.);
    let (ow, oh) = (
        ((f64::from(cw) * s).round() as u32).max(1),
        ((f64::from(ch) * s).round() as u32).max(1),
    );
    for v in &mut mesh.vertices {
        v.uv = [
            ((f64::from(v.uv[0]) * w - f64::from(x0)) / f64::from(cw)).clamp(0., 1.) as f32,
            ((f64::from(v.uv[1]) * h - f64::from(y0)) / f64::from(ch)).clamp(0., 1.) as f32,
        ];
    }
    jpeg(
        &resample(atlas, m.width, [x0, y0, cw, ch], ow, oh),
        ow,
        oh,
        88,
    )
}
/// Bounded viewer scene in the ENU frame of the model origin.
pub fn scene(
    mesh: &Mesh,
    m: &Mapping,
    atlas: &[u8],
    frame: &Frame,
    max_triangles: usize,
    max_side: u32,
    work: u64,
    stop: impl FnMut() -> bool,
) -> Result<(Vec<u8>, usize), Error> {
    let (mut small, _) = reduce(mesh, max_triangles, work, stop)?;
    m.apply(&mut small).map_err(|_| Error::Invalid)?;
    let image = texture(&mut small, m, atlas, max_side)?;
    let (enu, _) = frame.enu(&small)?;
    let glb =
        glb_export::encode_jpeg_atlas(&enu, 4978, &image, 128 << 20).map_err(|_| Error::Limit)?;
    Ok((glb, small.triangles.len()))
}
pub fn glb(mesh: &Mesh, epsg: u16, jpeg: &[u8]) -> Result<Vec<u8>, Error> {
    glb_export::encode_jpeg_atlas(mesh, epsg, jpeg, 256 << 20).map_err(|_| Error::Limit)
}

#[derive(Debug, Clone, Copy)]
pub struct TilePolicy {
    pub max_depth: u8,
    pub leaf_triangles: usize,
    pub parent_texture: u32,
    pub leaf_texture: u32,
    pub max_work_bytes: u64,
}
struct Tiles<'a, S: FnMut() -> bool> {
    mesh: &'a Mesh,
    centroids: Vec<[f32; 2]>,
    mapping: &'a Mapping,
    atlas: &'a [u8],
    frame: &'a Frame,
    p: TilePolicy,
    out: &'a mut Out,
    stop: S,
    count: usize,
}
impl<S: FnMut() -> bool> Tiles<'_, S> {
    fn node(
        &mut self,
        tris: Vec<u32>,
        rect: [f32; 4],
        depth: u8,
        key: [u32; 2],
    ) -> Result<Option<(Value, [f64; 6], f64)>, Error> {
        if tris.is_empty() {
            return Ok(None);
        }
        if (self.stop)() {
            return Err(Error::Cancelled);
        }
        let leaf = depth >= self.p.max_depth || tris.len() <= self.p.leaf_triangles;
        let mut children = Vec::new();
        let (mut region, mut error) = (
            [
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
            ],
            0f64,
        );
        if !leaf {
            let mid = [(rect[0] + rect[2]) * 0.5, (rect[1] + rect[3]) * 0.5];
            let mut parts = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
            for &t in &tris {
                let c = self.centroids[t as usize];
                parts[usize::from(c[0] >= mid[0]) + 2 * usize::from(c[1] < mid[1])].push(t);
            }
            for (q, part) in parts.into_iter().enumerate() {
                let (east, south) = (q % 2 == 1, q >= 2);
                let r = [
                    if east { mid[0] } else { rect[0] },
                    if south { rect[1] } else { mid[1] },
                    if east { rect[2] } else { mid[0] },
                    if south { mid[1] } else { rect[3] },
                ];
                let k = [key[0] * 2 + u32::from(east), key[1] * 2 + u32::from(south)];
                if let Some((json, r, e)) = self.node(part, r, depth + 1, k)? {
                    children.push(json);
                    region = union(region, r);
                    error = error.max(e);
                }
            }
        }
        let mut sub = submesh(self.mesh, &tris);
        if !leaf {
            let stop = &mut self.stop;
            let (reduced, e) = reduce(&sub, self.p.leaf_triangles, self.p.max_work_bytes, || {
                stop()
            })?;
            sub = reduced;
            self.mapping.apply(&mut sub).map_err(|_| Error::Invalid)?;
            error = error.max(e);
        }
        let side = if leaf {
            self.p.leaf_texture
        } else {
            self.p.parent_texture
        };
        let image = texture(&mut sub, self.mapping, self.atlas, side)?;
        if !leaf {
            // Keep each parent texel near one screen pixel at the refine distance.
            let span = f64::from(rect[2] - rect[0]).max(f64::from(rect[3] - rect[1]));
            error = error.max(16. * (span / f64::from(side)).max(self.mapping.texel_m));
        }
        let (enu, r) = self.frame.enu(&sub)?;
        region = union(region, r);
        let glb = glb_export::encode_jpeg_atlas(&enu, 4978, &image, 64 << 20)
            .map_err(|_| Error::Limit)?;
        let uri = format!("tiles/L{depth}_{}_{}.glb", key[0], key[1]);
        self.out.write(&format!("tileset/{uri}"), &glb)?;
        self.count += 1;
        let mut json = json!({"boundingVolume":{"region":region},"geometricError":error,"content":{"uri":uri}});
        if !children.is_empty() {
            json["children"] = Value::Array(children);
        }
        Ok(Some((json, region, error)))
    }
}
fn union(a: [f64; 6], b: [f64; 6]) -> [f64; 6] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
        a[4].min(b[4]),
        a[5].max(b[5]),
    ]
}
fn submesh(mesh: &Mesh, tris: &[u32]) -> Mesh {
    let mut remap = std::collections::HashMap::with_capacity(tris.len());
    let mut out = Mesh {
        origin: mesh.origin,
        vertices: Vec::new(),
        triangles: Vec::with_capacity(tris.len()),
    };
    for &t in tris {
        let t = mesh.triangles[t as usize].map(|v| {
            *remap.entry(v).or_insert_with(|| {
                out.vertices.push(mesh.vertices[v as usize]);
                out.vertices.len() as u32 - 1
            })
        });
        out.triangles.push(t);
    }
    out
}
/// 3D Tiles 1.1, glTF content, REPLACE refinement, region volumes, ENU root
/// transform. Shaped for the Web tileset rules (≤ 128 tiles, depth ≤ 8).
pub fn tileset(
    out: &mut Out,
    mesh: &Mesh,
    mapping: &Mapping,
    atlas: &[u8],
    frame: &Frame,
    p: TilePolicy,
    stop: impl FnMut() -> bool,
) -> Result<usize, Error> {
    if p.max_depth > 3 || p.leaf_triangles == 0 || mesh.triangles.is_empty() {
        return Err(Error::Invalid);
    }
    let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
    let centroids: Vec<[f32; 2]> = mesh
        .triangles
        .iter()
        .map(|t| {
            let c = [0, 1].map(|k| {
                t.iter()
                    .map(|&v| mesh.vertices[v as usize].xyz[k])
                    .sum::<f32>()
                    / 3.
            });
            for k in 0..2 {
                lo[k] = lo[k].min(c[k]);
                hi[k] = hi[k].max(c[k]);
            }
            c
        })
        .collect();
    let mut t = Tiles {
        mesh,
        centroids,
        mapping,
        atlas,
        frame,
        p,
        out,
        stop,
        count: 0,
    };
    let all = (0..mesh.triangles.len() as u32).collect();
    let (mut root, _, error) = t
        .node(all, [lo[0], lo[1], hi[0], hi[1]], 0, [0, 0])?
        .ok_or(Error::Invalid)?;
    root["refine"] = json!("REPLACE");
    root["transform"] = json!(frame.transform());
    let top = (2. * error).max(16. * mapping.texel_m);
    let doc = json!({"asset":{"version":"1.1"},"geometricError":top,"root":root});
    let count = t.count;
    out.write(
        "tileset/tileset.json",
        &serde_json::to_vec(&doc).map_err(|_| Error::Encode)?,
    )?;
    Ok(count)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::{mesh::terrain, ortho::Grid};
    use super::*;
    pub(crate) struct Temp(PathBuf);
    impl Temp {
        pub(crate) fn new() -> Self {
            let p = std::env::temp_dir().join(format!("ovg-model-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        pub(crate) fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    /// Structural glTF 2.0 GLB validation used by SPEC 098 tests.
    pub(crate) fn validate_glb(b: &[u8]) -> Value {
        let u32le = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as usize;
        assert_eq!(&b[..4], b"glTF");
        assert_eq!(u32le(4), 2);
        assert_eq!(u32le(8), b.len());
        let n = u32le(12);
        assert_eq!(&b[16..20], b"JSON");
        assert_eq!(n % 4, 0);
        let j: Value = serde_json::from_slice(&b[20..20 + n]).unwrap();
        let bin_len = u32le(20 + n);
        assert_eq!(&b[24 + n..28 + n], b"BIN\0");
        assert_eq!(bin_len % 4, 0);
        assert_eq!(28 + n + bin_len, b.len());
        let bin = &b[28 + n..];
        let buffer = j["buffers"][0]["byteLength"].as_u64().unwrap() as usize;
        assert!(buffer <= bin_len && bin_len - buffer < 4);
        let views = j["bufferViews"].as_array().unwrap();
        for v in views {
            let end = v["byteOffset"].as_u64().unwrap() + v["byteLength"].as_u64().unwrap();
            assert!(end as usize <= buffer);
        }
        for a in j["accessors"].as_array().unwrap() {
            let v = &views[a["bufferView"].as_u64().unwrap() as usize];
            let size = match a["type"].as_str().unwrap() {
                "VEC3" => 12,
                "VEC2" => 8,
                _ => 4,
            };
            assert!(a["count"].as_u64().unwrap() * size <= v["byteLength"].as_u64().unwrap());
        }
        let p = &j["accessors"][0];
        let off = views[0]["byteOffset"].as_u64().unwrap() as usize;
        let count = p["count"].as_u64().unwrap() as usize;
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for i in 0..count * 3 {
            let x = f32::from_le_bytes(bin[off + i * 4..off + i * 4 + 4].try_into().unwrap());
            lo[i % 3] = lo[i % 3].min(x);
            hi[i % 3] = hi[i % 3].max(x);
        }
        for k in 0..3 {
            assert_eq!(p["min"][k].as_f64().unwrap() as f32, lo[k]);
            assert_eq!(p["max"][k].as_f64().unwrap() as f32, hi[k]);
        }
        let idx = &views[2];
        let (o, l) = (
            idx["byteOffset"].as_u64().unwrap() as usize,
            idx["byteLength"].as_u64().unwrap() as usize,
        );
        assert!(bin[o..o + l]
            .chunks_exact(4)
            .all(|q| (u32::from_le_bytes(q.try_into().unwrap()) as usize) < count));
        if let Some(img) = j["images"][0]["bufferView"].as_u64() {
            let v = &views[img as usize];
            let (o, l) = (
                v["byteOffset"].as_u64().unwrap() as usize,
                v["byteLength"].as_u64().unwrap() as usize,
            );
            let limits = super::super::images::Limits {
                max_header_bytes: 1 << 20,
                max_side: 8192,
                max_pixels: 1 << 26,
            };
            super::super::jpeg::decode(&bin[o..o + l], limits, 1 << 31).unwrap();
        }
        j
    }
    pub(crate) fn model() -> (Mesh, Mapping, Vec<u8>) {
        let g = Grid {
            origin_x: 500000.,
            origin_y: 1200000.,
            gsd: 1.,
            width: 30,
            height: 20,
        };
        let z: Vec<f32> = (0..600)
            .map(|i| ((i % 30) as f32 * 0.4).sin() * 2. + 10.)
            .collect();
        let mut m = terrain(g, &z, 10., 1000, 2000, 1e4).unwrap();
        let map = Mapping::new(&m, 64).unwrap();
        map.apply(&mut m).unwrap();
        let atlas: Vec<u8> = (0..map.width * map.height)
            .flat_map(|i| [(i % 251) as u8, 90, 200])
            .collect();
        (m, map, atlas)
    }
    #[test]
    fn obj_mtl_and_prj_are_consistent() {
        let (m, ..) = model();
        let dir = Temp::new();
        let mut out = Out::new(dir.path());
        write_obj(&mut out, &m, || false).unwrap();
        let obj = fs::read_to_string(dir.path().join("model.obj")).unwrap();
        let mtl = fs::read_to_string(dir.path().join("model.mtl")).unwrap();
        assert!(obj.contains("mtllib model.mtl") && mtl.contains("map_Kd model.jpg"));
        let v = obj.lines().filter(|l| l.starts_with("v ")).count();
        assert_eq!(v, m.vertices.len());
        assert_eq!(obj.lines().filter(|l| l.starts_with("vt ")).count(), v);
        let faces: Vec<_> = obj.lines().filter(|l| l.starts_with("f ")).collect();
        assert_eq!(faces.len(), m.triangles.len());
        for f in faces {
            for c in f.split_whitespace().skip(1) {
                let (a, b) = c.split_once('/').unwrap();
                assert_eq!(a, b);
                assert!((1..=v).contains(&a.parse::<usize>().unwrap()));
            }
        }
        let first: Vec<f64> = obj.lines().find(|l| l.starts_with("v ")).unwrap()[2..]
            .split(' ')
            .map(|s| s.parse().unwrap())
            .collect();
        assert_eq!(
            [first[0] + m.origin[0], first[1] + m.origin[1]],
            [500000.5, 1199999.5]
        );
        assert_eq!(out.files[1].bytes, obj.len() as u64);
        assert!(utm_wkt(32648).unwrap().contains("\"central_meridian\",105"));
        assert!(utm_wkt(4326).is_none());
        assert!(!safe_path("../x") && !safe_path("a//b") && safe_path("tileset/tiles/L0_0_0.glb"));
    }
    #[test]
    fn model_glb_and_scene_are_valid() {
        let (m, map, atlas) = model();
        let image = jpeg(&atlas, map.width, map.height, 90).unwrap();
        let j = validate_glb(&glb(&m, 32648, &image).unwrap());
        assert_eq!(j["nodes"][0]["extras"]["projectedOrigin"][0], 500000.);
        let f = Frame::new(32648, m.origin).unwrap();
        let (b, n) = scene(&m, &map, &atlas, &f, 300, 32, 1 << 28, || false).unwrap();
        assert!(n <= 300);
        validate_glb(&b);
    }
    #[test]
    fn tileset_has_lod_regions_and_enu_root() {
        let (m, map, atlas) = model();
        let f = Frame::new(32648, m.origin).unwrap();
        let dir = Temp::new();
        let mut out = Out::new(dir.path());
        let p = TilePolicy {
            max_depth: 2,
            leaf_triangles: 300,
            parent_texture: 16,
            leaf_texture: 64,
            max_work_bytes: 1 << 28,
        };
        let n = tileset(&mut out, &m, &map, &atlas, &f, p, || false).unwrap();
        assert!(n >= 5);
        let doc: Value =
            serde_json::from_slice(&fs::read(dir.path().join("tileset/tileset.json")).unwrap())
                .unwrap();
        assert_eq!(doc["asset"]["version"], "1.1");
        let root = &doc["root"];
        assert_eq!(root["refine"], "REPLACE");
        let t: Vec<f64> = root["transform"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap())
            .collect();
        assert!(t
            .iter()
            .zip(f.transform())
            .all(|(a, b)| (a - b).abs() <= 1e-9 * b.abs().max(1.)));
        let up = [t[8], t[9], t[10]];
        let pos = [t[12], t[13], t[14]];
        let r = pos.iter().map(|v| v * v).sum::<f64>().sqrt();
        assert!(up.iter().zip(pos).all(|(u, p)| (u - p / r).abs() < 0.01));
        fn walk(n: &Value, parent: &[f64], error: f64, dir: &Path, seen: &mut usize) {
            let r: Vec<f64> = n["boundingVolume"]["region"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect();
            assert!(
                r[0] >= parent[0] && r[1] >= parent[1] && r[2] <= parent[2] && r[3] <= parent[3]
            );
            assert!(r[4] >= parent[4] && r[5] <= parent[5] && r[0] < r[2] && r[1] < r[3]);
            let e = n["geometricError"].as_f64().unwrap();
            assert!(e <= error);
            let uri = n["content"]["uri"].as_str().unwrap();
            validate_glb(&fs::read(dir.join("tileset").join(uri)).unwrap());
            *seen += 1;
            match n["children"].as_array() {
                Some(c) => c.iter().for_each(|c| walk(c, &r, e, dir, seen)),
                None => assert_eq!(e, 0.),
            }
        }
        let mut seen = 0;
        let all = [-4., -2., 4., 2., -1e4, 1e4];
        walk(
            root,
            &all,
            doc["geometricError"].as_f64().unwrap(),
            dir.path(),
            &mut seen,
        );
        assert_eq!(seen, n);
        assert_eq!(out.files.len(), n + 1);
    }
}
