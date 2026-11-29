//! Experimental screened Poisson provider adapter for an approved local
//! PoissonRecon executable. Strict oriented cloud and ASCII triangle output.
//! No normal estimation, unseen-surface guarantee or production qualification.
use super::{
    fused_ply,
    local_worker::{ApprovedPack, Limits},
    mesh::{Mesh, Vertex},
};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, BufWriter, Read, Write},
    path::Path,
};
#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Corrupt,
    Unsupported,
    Io(std::io::Error),
    Cloud(fused_ply::Error),
    Worker(super::export_worker::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub cloud: fused_ply::Policy,
    pub depth: u8,
    pub threads: u16,
    pub max_vertices: usize,
    pub max_triangles: usize,
    pub max_work_bytes: u64,
    pub max_mesh_bytes: u64,
    pub limits: Limits,
}
fn line(r: &mut impl BufRead, b: &mut Vec<u8>) -> Result<(), Error> {
    b.clear();
    loop {
        let s = r.fill_buf()?;
        if s.is_empty() {
            return Err(Error::Corrupt);
        }
        let n = s
            .iter()
            .position(|v| *v == b'\n')
            .map_or(s.len(), |i| i + 1);
        if b.len() + n > 4096 {
            return Err(Error::Limit);
        }
        let end = s[n - 1] == b'\n';
        b.extend_from_slice(&s[..n]);
        r.consume(n);
        if end {
            return Ok(());
        }
    }
}
fn txt(b: &[u8]) -> Result<&str, Error> {
    std::str::from_utf8(b)
        .map(str::trim)
        .map_err(|_| Error::Corrupt)
}
/// The qualified pack must emit XYZ-only ASCII PLY with triangular faces.
/// Other schemas are deliberately rejected rather than guessed.
pub fn read_mesh(
    reader: impl Read,
    origin: [f64; 3],
    p: Policy,
    mut stop: impl FnMut() -> bool,
) -> Result<Mesh, Error> {
    if !origin.iter().all(|v| v.is_finite())
        || p.max_vertices == 0
        || p.max_vertices > 4_000_000
        || p.max_triangles == 0
        || p.max_triangles > 8_000_000
        || !p.cloud.max_abs_coordinate.is_finite()
        || p.cloud.max_abs_coordinate <= 0.
    {
        return Err(Error::Invalid);
    }
    let mut r = BufReader::new(reader.take(p.max_mesh_bytes.saturating_add(1)));
    let mut b = vec![];
    let mut header_bytes = 0usize;
    let mut header = Vec::new();
    loop {
        if stop() {
            return Err(Error::Cancelled);
        }
        line(&mut r, &mut b)?;
        header_bytes += b.len();
        if header_bytes > 65536 {
            return Err(Error::Limit);
        }
        let s = txt(&b)?;
        if !s.starts_with("comment ") && !s.starts_with("obj_info ") {
            header.push(s.to_owned());
        }
        if s == "end_header" {
            break;
        }
    }
    if header.len() != 9
        || header[0] != "ply"
        || header[1] != "format ascii 1.0"
        || header[3] != "property float x"
        || header[4] != "property float y"
        || header[5] != "property float z"
        || !matches!(
            header[7].as_str(),
            "property list uchar int vertex_indices" | "property list uchar int vertex_index"
        )
        || header[8] != "end_header"
    {
        return Err(Error::Corrupt);
    }
    let nv = header[2]
        .strip_prefix("element vertex ")
        .and_then(|v| v.parse::<usize>().ok())
        .ok_or(Error::Corrupt)?;
    let nt = header[6]
        .strip_prefix("element face ")
        .and_then(|v| v.parse::<usize>().ok())
        .ok_or(Error::Corrupt)?;
    if nv == 0
        || nt == 0
        || nv > p.max_vertices
        || nt > p.max_triangles
        || nv as u64 * 40 + nt as u64 * 24 + 65536 > p.max_work_bytes
    {
        return Err(Error::Limit);
    }
    let mut bytes = header_bytes as u64;
    let mut mesh = Mesh {
        origin,
        vertices: Vec::with_capacity(nv),
        triangles: Vec::with_capacity(nt),
    };
    for i in 0..nv {
        if i % 4096 == 0 && stop() {
            return Err(Error::Cancelled);
        }
        line(&mut r, &mut b)?;
        bytes += b.len() as u64;
        if bytes > p.max_mesh_bytes {
            return Err(Error::Limit);
        }
        let mut f = txt(&b)?.split_ascii_whitespace();
        let mut xyz = [0f32; 3];
        for v in &mut xyz {
            let q = f
                .next()
                .and_then(|s| s.parse::<f64>().ok())
                .ok_or(Error::Corrupt)?;
            if !q.is_finite() || q.abs() > p.cloud.max_abs_coordinate.min(1e7) {
                return Err(Error::Corrupt);
            }
            *v = q as f32;
        }
        if f.next().is_some() {
            return Err(Error::Corrupt);
        }
        mesh.vertices.push(Vertex { xyz, uv: [0.; 2] });
    }
    for i in 0..nt {
        if i % 4096 == 0 && stop() {
            return Err(Error::Cancelled);
        }
        line(&mut r, &mut b)?;
        bytes += b.len() as u64;
        if bytes > p.max_mesh_bytes {
            return Err(Error::Limit);
        }
        let mut f = txt(&b)?.split_ascii_whitespace();
        if f.next() != Some("3") {
            return Err(Error::Corrupt);
        }
        let mut t = [0u32; 3];
        for v in &mut t {
            *v = f
                .next()
                .and_then(|s| s.parse().ok())
                .filter(|&q: &u32| (q as usize) < nv)
                .ok_or(Error::Corrupt)?;
        }
        if f.next().is_some() || t[0] == t[1] || t[0] == t[2] || t[1] == t[2] {
            return Err(Error::Corrupt);
        }
        let [a, b, c] = t.map(|i| mesh.vertices[i as usize].xyz.map(f64::from));
        let u: [f64; 3] = std::array::from_fn(|i| b[i] - a[i]);
        let v: [f64; 3] = std::array::from_fn(|i| c[i] - a[i]);
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        if n.iter().all(|v| *v == 0.) {
            return Err(Error::Corrupt);
        }
        mesh.triangles.push(t);
    }
    let mut tail = [0];
    if r.read(&mut tail)? != 0 {
        return Err(Error::Corrupt);
    }
    if stop() {
        return Err(Error::Cancelled);
    }
    Ok(mesh)
}
fn hash(path: &Path, cap: u64, stop: &mut impl FnMut() -> bool) -> Result<String, Error> {
    let m = fs::symlink_metadata(path)?;
    if !m.file_type().is_file() || m.len() == 0 || m.len() > cap {
        return Err(Error::Limit);
    }
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut b = [0; 65536];
    let mut n = 0u64;
    loop {
        if stop() {
            return Err(Error::Cancelled);
        }
        let k = f.read(&mut b)?;
        if k == 0 {
            break;
        }
        n += k as u64;
        if n > m.len() {
            return Err(Error::Corrupt);
        }
        h.update(&b[..k]);
    }
    if n != m.len() {
        return Err(Error::Corrupt);
    }
    Ok(format!("{:x}", h.finalize()))
}
/// Copies only normalized oriented XYZ+normal samples to a fixed private
/// input file. Local metric coordinates and consistent orientation are caller
/// obligations. The source digest is checked before and after staging.
pub fn run(
    source: &Path,
    expected: &str,
    work: &Path,
    origin: [f64; 3],
    pack: &ApprovedPack,
    p: Policy,
    mut stop: impl FnMut() -> bool,
) -> Result<Mesh, Error> {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (source, expected, work, origin, pack, p, &mut stop);
        Err(Error::Unsupported)
    }
    #[cfg(target_os = "linux")]
    {
        if !source.is_absolute()
            || !work.is_absolute()
            || work.exists()
            || source.starts_with(work)
            || !super::digest(expected)
            || !(6..=12).contains(&p.depth)
            || !(1..=32).contains(&p.threads)
            || p.max_mesh_bytes == 0
            || p.max_mesh_bytes > p.limits.max_file_bytes
            || p.cloud.max_bytes > p.limits.input_bytes
            || !super::local_worker::valid_limits(p.limits)
            || !origin.iter().all(|v| v.is_finite())
        {
            return Err(Error::Invalid);
        }
        if hash(source, p.cloud.max_bytes, &mut stop)? != expected {
            return Err(Error::Corrupt);
        }
        fs::create_dir(work)?;
        let input = work.join("input");
        let output = work.join("output");
        fs::create_dir(&input)?;
        fs::create_dir(&output)?;
        let staged = input.join("oriented.bnpts");
        let mut f = BufWriter::new(
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&staged)?,
        );
        let mut bytes = 0u64;
        let q =
            fused_ply::visit_oriented(File::open(source)?, p.cloud, &mut stop, |xyz, normal, _| {
                let n = normal.ok_or(fused_ply::Error::Invalid)?;
                let length = n[0].hypot(n[1]).hypot(n[2]);
                if !length.is_finite() || length < 1e-9 {
                    return Err(fused_ply::Error::Invalid);
                }
                bytes = bytes.checked_add(24).ok_or(fused_ply::Error::Limit)?;
                if bytes > p.limits.input_bytes || bytes > p.limits.max_file_bytes {
                    return Err(fused_ply::Error::Limit);
                }
                for x in xyz.into_iter().chain(n.map(|v| v / length)) {
                    f.write_all(&(x as f32).to_le_bytes())?;
                }
                Ok(())
            })
            .map_err(Error::Cloud)?;
        f.flush()?;
        f.get_ref().sync_all()?;
        drop(f);
        if q.count < 4 || !q.normals || hash(source, p.cloud.max_bytes, &mut stop)? != expected {
            return Err(Error::Corrupt);
        }
        let args: Vec<std::ffi::OsString> = [
            "--in".into(),
            "/input/oriented.bnpts".into(),
            "--out".into(),
            "/output/mesh.ply".into(),
            "--depth".into(),
            p.depth.to_string().into(),
            "--threads".into(),
            p.threads.to_string().into(),
            "--tempDir".into(),
            "/output".into(),
            "--ascii".into(),
        ]
        .into_iter()
        .collect();
        super::export_worker::execute(
            &input,
            &output,
            pack,
            &args,
            p.limits,
            "poisson.log",
            &mut stop,
        )
        .map_err(Error::Worker)?;
        let path = output.join("mesh.ply");
        let before = hash(&path, p.max_mesh_bytes, &mut stop)?;
        let m = read_mesh(File::open(&path)?, origin, p, &mut stop)?;
        if hash(&path, p.max_mesh_bytes, &mut stop)? != before {
            return Err(Error::Corrupt);
        }
        Ok(m)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn p() -> Policy {
        Policy {
            cloud: fused_ply::Policy {
                max_points: 100,
                max_bytes: 4096,
                max_abs_coordinate: 100.,
            },
            depth: 8,
            threads: 2,
            max_vertices: 10,
            max_triangles: 10,
            max_work_bytes: 1 << 20,
            max_mesh_bytes: 4096,
            limits: Limits {
                timeout: std::time::Duration::from_secs(30),
                address_space_bytes: 1 << 30,
                max_file_bytes: 4096,
                input_bytes: 4096,
            },
        }
    }
    #[test]
    fn reads_triangle_and_rejects_bad_index() {
        let a="ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n0 0 0\n1 0 0\n0 1 0\n3 0 1 2\n";
        assert_eq!(
            read_mesh(a.as_bytes(), [0.; 3], p(), || false)
                .unwrap()
                .triangles,
            vec![[0, 1, 2]]
        );
        assert!(read_mesh(
            a.replace("3 0 1 2", "3 0 1 3").as_bytes(),
            [0.; 3],
            p(),
            || false
        )
        .is_err());
    }
}
