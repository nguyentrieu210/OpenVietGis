//! SPEC 100 slice 2b: write a COLMAP text model (the "Tối ưu camera" output)
//! as the binary `cameras.bin`, `images.bin` and `points3D.bin` that the dense
//! worker reads. Only PINHOLE cameras are accepted: dense stereo assumes the
//! images are already undistorted, so a model with residual distortion would
//! be densified with the wrong geometry.
use super::colmap_model::safe_name;
use std::{
    collections::{BTreeSet, HashSet},
    fs::{self, File},
    io::{BufWriter, Read, Write},
    path::Path,
};

const PINHOLE: i32 = 1;
/// Same caps as the sparse model text reads.
const CAPS: [(&str, u64); 3] = [
    ("cameras.txt", 16 << 20),
    ("images.txt", 128 << 20),
    ("points3D.txt", 256 << 20),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    /// A camera is not PINHOLE: the images would have to be undistorted again.
    Distortion,
    Limit,
    Io,
}
impl From<std::io::Error> for Error {
    fn from(_: std::io::Error) -> Self {
        Self::Io
    }
}

/// What was written: the image names (for the dense worker) and the counts.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub cameras: usize,
    pub images: Vec<String>,
    pub points: usize,
}

fn read(dir: &Path, name: &str, cap: u64) -> Result<String, Error> {
    let path = dir.join(name);
    let m = fs::symlink_metadata(&path)?;
    if !m.file_type().is_file() || m.len() > cap {
        return Err(Error::Limit);
    }
    let mut s = String::new();
    File::open(path)?.take(cap + 1).read_to_string(&mut s)?;
    if s.len() as u64 != m.len() {
        return Err(Error::Invalid);
    }
    Ok(s)
}
fn rows(s: &str) -> impl Iterator<Item = &str> {
    s.lines().filter(|l| !l.starts_with('#'))
}
fn num<T: std::str::FromStr>(w: Option<&str>) -> Result<T, Error> {
    w.ok_or(Error::Invalid)?.parse().map_err(|_| Error::Invalid)
}
fn finite(v: f64) -> Result<f64, Error> {
    v.is_finite().then_some(v).ok_or(Error::Invalid)
}

/// Converts `text/{cameras,images,points3D}.txt` into `out/*.bin`. `out` must be
/// an existing empty directory; on error it may hold partial files.
pub fn text_to_binary(text: &Path, out: &Path) -> Result<Summary, Error> {
    let [cameras, images, points] = CAPS.map(|(n, cap)| read(text, n, cap));
    let (cameras, images, points) = (cameras?, images?, points?);
    if fs::read_dir(out)?.next().is_some() {
        return Err(Error::Invalid);
    }

    let mut ids = HashSet::new();
    let mut b = Vec::new();
    for l in rows(&cameras).filter(|l| !l.trim().is_empty()) {
        let mut w = l.split_ascii_whitespace();
        let id: u32 = num(w.next())?;
        if w.next() != Some("PINHOLE") {
            return Err(Error::Distortion);
        }
        let (width, height): (u64, u64) = (num(w.next())?, num(w.next())?);
        let p: Vec<f64> = w
            .map(|v| num(Some(v)).and_then(finite))
            .collect::<Result<_, _>>()?;
        if !ids.insert(id) || width == 0 || height == 0 || p.len() != 4 {
            return Err(Error::Invalid);
        }
        b.extend(id.to_le_bytes());
        b.extend(PINHOLE.to_le_bytes());
        b.extend(width.to_le_bytes());
        b.extend(height.to_le_bytes());
        p.iter().for_each(|v| b.extend(v.to_le_bytes()));
    }
    write(out, "cameras.bin", ids.len(), &b)?;

    // Two lines per image; the second (observations) may be empty.
    let lines: Vec<&str> = rows(&images).collect();
    let lines = match lines.last() {
        Some(l) if l.is_empty() && lines.len() % 2 == 1 => &lines[..lines.len() - 1],
        _ => &lines[..],
    };
    if lines.len() % 2 != 0 {
        return Err(Error::Invalid);
    }
    let (mut b, mut names, mut image_ids) = (Vec::new(), Vec::new(), BTreeSet::new());
    let mut observations = Vec::new();
    for pair in lines.chunks_exact(2) {
        let mut w = pair[0].split_ascii_whitespace();
        let id: u32 = num(w.next())?;
        let pose: Vec<f64> = (0..7)
            .map(|_| num(w.next()).and_then(finite))
            .collect::<Result<_, _>>()?;
        let camera: u32 = num(w.next())?;
        let name = w.next().ok_or(Error::Invalid)?;
        if w.next().is_some() || !ids.contains(&camera) || !safe_name(name) || !image_ids.insert(id)
        {
            return Err(Error::Invalid);
        }
        let obs: Vec<&str> = pair[1].split_ascii_whitespace().collect();
        if obs.len() % 3 != 0 {
            return Err(Error::Invalid);
        }
        b.extend(id.to_le_bytes());
        pose.iter().for_each(|v| b.extend(v.to_le_bytes()));
        b.extend(camera.to_le_bytes());
        b.extend(name.as_bytes());
        b.push(0);
        b.extend((obs.len() as u64 / 3).to_le_bytes());
        let mut seen = Vec::with_capacity(obs.len() / 3);
        for o in obs.chunks_exact(3) {
            let (x, y) = (finite(num(Some(o[0]))?)?, finite(num(Some(o[1]))?)?);
            let p: i64 = num(Some(o[2]))?;
            b.extend(x.to_le_bytes());
            b.extend(y.to_le_bytes());
            // COLMAP text writes -1 for "no 3D point"; the binary form is u64::MAX.
            b.extend((if p < 0 { u64::MAX } else { p as u64 }).to_le_bytes());
            seen.push(p);
        }
        observations.push((id, seen));
        names.push(name.to_owned());
    }
    if names.iter().collect::<HashSet<_>>().len() != names.len() {
        return Err(Error::Invalid);
    }
    write(out, "images.bin", names.len(), &b)?;

    let obs: std::collections::HashMap<u32, Vec<i64>> = observations.into_iter().collect();
    let (mut b, mut count) = (Vec::new(), 0usize);
    for l in rows(&points).filter(|l| !l.trim().is_empty()) {
        let w: Vec<&str> = l.split_ascii_whitespace().collect();
        if w.len() < 8 || (w.len() - 8) % 2 != 0 {
            return Err(Error::Invalid);
        }
        let id: u64 = num(Some(w[0]))?;
        b.extend(id.to_le_bytes());
        for v in w[1..4].iter().copied() {
            b.extend(finite(num(Some(v))?)?.to_le_bytes());
        }
        for v in w[4..7].iter().copied() {
            b.push(num::<u8>(Some(v))?);
        }
        b.extend(finite(num(Some(w[7]))?)?.to_le_bytes());
        b.extend(((w.len() - 8) as u64 / 2).to_le_bytes());
        for t in w[8..].chunks_exact(2) {
            let (img, idx): (u32, u32) = (num(Some(t[0]))?, num(Some(t[1]))?);
            // The track must point back at an observation of this point.
            if obs.get(&img).and_then(|o| o.get(idx as usize)) != Some(&(id as i64)) {
                return Err(Error::Invalid);
            }
            b.extend(img.to_le_bytes());
            b.extend(idx.to_le_bytes());
        }
        count += 1;
    }
    write(out, "points3D.bin", count, &b)?;
    Ok(Summary {
        cameras: ids.len(),
        images: names,
        points: count,
    })
}
fn write(out: &Path, name: &str, count: usize, body: &[u8]) -> Result<(), Error> {
    let mut f = BufWriter::new(
        File::options()
            .write(true)
            .create_new(true)
            .open(out.join(name))?,
    );
    f.write_all(&(count as u64).to_le_bytes())?;
    f.write_all(body)?;
    f.into_inner().map_err(|_| Error::Io)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs() -> (std::path::PathBuf, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("ovg-colmap-bin-{}", uuid::Uuid::new_v4()));
        let (text, out) = (root.join("text"), root.join("out"));
        fs::create_dir_all(&text).unwrap();
        fs::create_dir_all(&out).unwrap();
        (text, out)
    }
    fn model(text: &Path, cameras: &str) {
        fs::write(text.join("cameras.txt"), cameras).unwrap();
        fs::write(
            text.join("images.txt"),
            "# header\n1 1 0 0 0 0.5 -1 2 1 a.jpg\n10 20 1 30.5 40 -1\n2 1 0 0 0 1 1 2 1 b.jpg\n\n",
        )
        .unwrap();
        fs::write(text.join("points3D.txt"), "1 3 4 5 10 20 30 0.25 1 0\n").unwrap();
    }

    #[test]
    fn writes_the_colmap_binary_layout() {
        let (text, out) = dirs();
        model(&text, "# c\n1 PINHOLE 4000 3000 3000 3003 2000 1500\n");
        let s = text_to_binary(&text, &out).unwrap();
        assert_eq!(
            s,
            Summary {
                cameras: 1,
                images: vec!["a.jpg".into(), "b.jpg".into()],
                points: 1
            }
        );

        let mut c = 1u64.to_le_bytes().to_vec();
        c.extend(1u32.to_le_bytes());
        c.extend(1i32.to_le_bytes());
        c.extend(4000u64.to_le_bytes());
        c.extend(3000u64.to_le_bytes());
        [3000f64, 3003., 2000., 1500.]
            .iter()
            .for_each(|v| c.extend(v.to_le_bytes()));
        assert_eq!(fs::read(out.join("cameras.bin")).unwrap(), c);

        let mut i = 2u64.to_le_bytes().to_vec();
        i.extend(1u32.to_le_bytes());
        [1f64, 0., 0., 0., 0.5, -1., 2.]
            .iter()
            .for_each(|v| i.extend(v.to_le_bytes()));
        i.extend(1u32.to_le_bytes());
        i.extend(b"a.jpg\0");
        i.extend(2u64.to_le_bytes());
        [10f64, 20.].iter().for_each(|v| i.extend(v.to_le_bytes()));
        i.extend(1u64.to_le_bytes());
        [30.5f64, 40.]
            .iter()
            .for_each(|v| i.extend(v.to_le_bytes()));
        i.extend(u64::MAX.to_le_bytes());
        i.extend(2u32.to_le_bytes());
        [1f64, 0., 0., 0., 1., 1., 2.]
            .iter()
            .for_each(|v| i.extend(v.to_le_bytes()));
        i.extend(1u32.to_le_bytes());
        i.extend(b"b.jpg\0");
        i.extend(0u64.to_le_bytes());
        assert_eq!(fs::read(out.join("images.bin")).unwrap(), i);

        let mut p = 1u64.to_le_bytes().to_vec();
        p.extend(1u64.to_le_bytes());
        [3f64, 4., 5.]
            .iter()
            .for_each(|v| p.extend(v.to_le_bytes()));
        p.extend([10u8, 20, 30]);
        p.extend(0.25f64.to_le_bytes());
        p.extend(1u64.to_le_bytes());
        p.extend(1u32.to_le_bytes());
        p.extend(0u32.to_le_bytes());
        assert_eq!(fs::read(out.join("points3D.bin")).unwrap(), p);
        fs::remove_dir_all(text.parent().unwrap()).unwrap();
    }

    #[test]
    fn refuses_distortion_and_inconsistent_models() {
        let (text, out) = dirs();
        model(&text, "1 OPENCV 4000 3000 3000 3003 2000 1500 0.1 0 0 0\n");
        assert_eq!(text_to_binary(&text, &out), Err(Error::Distortion));
        // A track that names an observation of another point.
        model(&text, "1 PINHOLE 4000 3000 3000 3003 2000 1500\n");
        fs::write(text.join("points3D.txt"), "1 3 4 5 10 20 30 0.25 1 1\n").unwrap();
        assert_eq!(text_to_binary(&text, &out), Err(Error::Invalid));
        // Out must be empty.
        fs::write(text.join("points3D.txt"), "1 3 4 5 10 20 30 0.25 1 0\n").unwrap();
        fs::write(out.join("x"), b"").unwrap();
        assert_eq!(text_to_binary(&text, &out), Err(Error::Invalid));
        fs::remove_dir_all(text.parent().unwrap()).unwrap();
    }
}
