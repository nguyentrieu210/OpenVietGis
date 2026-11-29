//! Rust protocol v2: camera selection and bounded persistent shard requests.
//! Transport supervisor must enforce deadline/cancellation and destroy on error.
use super::{
    gaussian_codec, gaussian_full_lod as lod, gaussian_session as wire, gaussian_shards as shards,
    ortho::Camera,
};
use std::io::{Read, Write};
#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Protocol,
    Shard(shards::Error),
    Lod(lod::Error),
    Io(std::io::Error),
    Wire(wire::Error),
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub session: wire::Policy,
    pub view: shards::ViewPolicy,
    pub cache_bytes: u64,
}
impl Policy {
    pub(super) fn valid(self) -> bool {
        self.session.valid()
            && self.view.max_points > 0
            && self.view.max_points <= 500000
            && self.view.max_shards > 0
            && self.view.max_shards <= 4096
            && self.view.max_decoded_bytes > 0
            && self.view.estimated_gpu_bytes > 0
            && self.cache_bytes > 0
            && self.cache_bytes <= 8 << 30
            && self.view.near.is_finite()
            && self.view.near > 0.
            && self.view.far.is_finite()
            && self.view.far > self.view.near
            && self.view.pad_px.is_finite()
            && self.view.pad_px >= 0.
    }
}
#[derive(serde::Serialize)]
struct View {
    version: u32,
    width: u32,
    height: u32,
    rotation: [[f64; 3]; 3],
    center: [f64; 3],
    #[serde(rename = "K")]
    k: [[f64; 3]; 3],
}
#[derive(serde::Serialize)]
struct Request<'a> {
    version: u32,
    id: u32,
    camera: View,
    shards: &'a [usize],
    #[serde(skip_serializing_if = "slice_empty")]
    prefetch: &'a [usize],
}
fn slice_empty(v: &&[usize]) -> bool {
    v.is_empty()
}
#[derive(Debug)]
pub struct Rendered {
    pub frame: wire::Frame,
    pub selection: shards::Selection,
}
pub struct Session<R, W> {
    reader: R,
    writer: W,
    manifest: shards::Manifest,
    policy: Policy,
    next: u32,
    poisoned: bool,
    hierarchy: Option<(lod::Hierarchy, f64)>,
    previous: Option<Camera>,
}
impl<R: Read, W: Write> Session<R, W> {
    pub fn open(
        mut reader: R,
        writer: W,
        manifest: shards::Manifest,
        policy: Policy,
    ) -> Result<Self, Error> {
        if !policy.valid() {
            return Err(Error::Invalid);
        }
        shards::validate(&manifest).map_err(Error::Shard)?;
        let (m, v) = wire::header(&mut reader).map_err(Error::Wire)?;
        if &m != b"OVSR" || v != [0; 4] {
            return Err(Error::Protocol);
        }
        Ok(Self {
            reader,
            writer,
            manifest,
            policy,
            next: 1,
            poisoned: false,
            hierarchy: None,
            previous: None,
        })
    }
    pub fn open_lod(
        reader: R,
        writer: W,
        manifest: shards::Manifest,
        hierarchy: lod::Hierarchy,
        target_px: f64,
        policy: Policy,
    ) -> Result<Self, Error> {
        if !target_px.is_finite() || target_px <= 0. {
            return Err(Error::Invalid);
        }
        lod::validate(&manifest, &hierarchy).map_err(Error::Lod)?;
        let mut s = Self::open(reader, writer, manifest, policy)?;
        s.hierarchy = Some((hierarchy, target_px));
        Ok(s)
    }
    fn select(
        &self,
        c: Camera,
        width: u32,
        height: u32,
        p: shards::ViewPolicy,
        stop: &mut impl FnMut() -> bool,
    ) -> Result<shards::Selection, Error> {
        if let Some((h, target)) = &self.hierarchy {
            return lod::select(&self.manifest, h, c, width, height, p, *target, stop)
                .map_err(Error::Lod);
        }
        match shards::select(&self.manifest, c, width, height, p, stop) {
            Ok(q) => Ok(q),
            Err(shards::Error::Empty) => Ok(shards::Selection {
                ids: vec![],
                points: 0,
                decoded_bytes: 0,
                estimated_gpu_bytes: 0,
            }),
            Err(e) => Err(Error::Shard(e)),
        }
    }
    pub fn render(
        &mut self,
        c: Camera,
        width: u32,
        height: u32,
        mut stop: impl FnMut() -> bool,
    ) -> Result<Rendered, Error> {
        if self.poisoned {
            return Err(Error::Protocol);
        }
        if !c.valid() || width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err(Error::Invalid);
        }
        let pixels = u64::from(width) * u64::from(height);
        let p = self.policy;
        let tiles = u64::from(width.div_ceil(p.session.tile_side))
            * u64::from(height.div_ceil(p.session.tile_side));
        if self.next > p.session.max_frames
            || pixels > u64::from(p.session.max_pixels)
            || tiles > u64::from(p.session.max_tiles)
        {
            return Err(Error::Limit);
        }
        let selection = self.select(c, width, height, p.view, &mut stop)?;
        let coeff =
            gaussian_codec::coefficients(self.manifest.degree).map_err(|_| Error::Invalid)? as u64;
        let parameter_bytes = selection
            .points
            .checked_mul(4 * (11 + coeff))
            .ok_or(Error::Limit)?;
        // Reserve estimated active raster/concat working set independently of cache.
        if parameter_bytes > p.cache_bytes
            || p.cache_bytes
                .checked_add(selection.estimated_gpu_bytes.max(pixels * 64))
                .is_none_or(|v| v > p.view.estimated_gpu_bytes)
        {
            return Err(Error::Limit);
        }
        if stop() {
            return Err(Error::Shard(shards::Error::Cancelled));
        }
        // Predict a short translation; no orientation extrapolation. Prefetch is
        // best-effort, capped at 10% of cache and 16 MiB, only after visible admission.
        let mut prefetch = Vec::new();
        if let Some(prev) = self.previous {
            let delta: [f64; 3] = std::array::from_fn(|i| c.center[i] - prev.center[i]);
            let length = delta.iter().fold(0f64, |a, &v| a.hypot(v));
            if length.is_finite() && length > 0. {
                let distance = (length * 0.5).min(p.view.far * 0.05);
                let predicted = Camera {
                    center: std::array::from_fn(|i| c.center[i] + delta[i] / length * distance),
                    ..c
                };
                if let Ok(future) = self.select(predicted, width, height, p.view, &mut stop) {
                    let mut spare = (p.cache_bytes / 10)
                        .min(16 << 20)
                        .min(p.cache_bytes.saturating_sub(parameter_bytes));
                    for i in future.ids {
                        if selection.ids.binary_search(&i).is_ok() {
                            continue;
                        }
                        let bytes = u64::from(self.manifest.shards[i].count) * 4 * (11 + coeff);
                        if bytes <= spare && prefetch.len() < 16 {
                            prefetch.push(i);
                            spare -= bytes;
                        }
                    }
                }
            }
        }
        if stop() {
            return Err(Error::Shard(shards::Error::Cancelled));
        }
        let id = self.next;
        let q = Request {
            version: 2,
            id,
            camera: View {
                version: 1,
                width,
                height,
                rotation: c.world_to_camera,
                center: c.center,
                k: [[c.fx, 0., c.cx], [0., c.fy, c.cy], [0., 0., 1.]],
            },
            shards: &selection.ids,
            prefetch: &prefetch,
        };
        let mut b = serde_json::to_vec(&q).map_err(|_| Error::Invalid)?;
        b.push(b'\n');
        if b.len() > 65536 {
            return Err(Error::Limit);
        }
        self.poisoned = true;
        self.writer.write_all(&b)?;
        self.writer.flush()?;
        let (m, v) = wire::header(&mut self.reader).map_err(Error::Wire)?;
        let len = (pixels * 4) as u32;
        if &m != b"OVSF" || v != [id, width, height, len] {
            return Err(Error::Protocol);
        }
        let mut rgba = vec![0; len as usize];
        self.reader.read_exact(&mut rgba)?;
        if stop() {
            return Err(Error::Shard(shards::Error::Cancelled));
        }
        self.poisoned = false;
        self.next += 1;
        self.previous = Some(c);
        Ok(Rendered {
            frame: wire::Frame {
                id,
                width,
                height,
                rgba,
            },
            selection,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    fn m() -> shards::Manifest {
        shards::Manifest {
            version: 1,
            model_sha256: "a".repeat(64),
            degree: 0,
            step: 0.001,
            support_sigma: 4.,
            count: 1,
            shards: vec![shards::Shard {
                bucket: [0; 3],
                min: [-1., -1., 9.],
                max: [1., 1., 11.],
                count: 1,
                sha256: "b".repeat(64),
                bytes: 50,
            }],
        }
    }
    fn p() -> Policy {
        Policy {
            session: wire::Policy {
                max_frames: 3,
                max_pixels: 100,
                tile_side: 256,
                max_tiles: 1,
            },
            view: shards::ViewPolicy {
                near: 0.1,
                far: 100.,
                pad_px: 2.,
                max_points: 10,
                max_shards: 4,
                max_decoded_bytes: 4096,
                estimated_gpu_bytes: 1 << 20,
            },
            cache_bytes: 4096,
        }
    }
    fn c() -> Camera {
        Camera {
            world_to_camera: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            center: [0.; 3],
            fx: 10.,
            fy: 10.,
            cx: 5.,
            cy: 5.,
        }
    }
    fn h(b: &mut Vec<u8>, magic: &[u8; 4], v: [u32; 4]) {
        b.extend(magic);
        for x in v {
            b.extend(x.to_le_bytes());
        }
    }
    #[test]
    fn selects_visible_and_empty_frames() {
        let mut b = Vec::new();
        h(&mut b, b"OVSR", [0; 4]);
        h(&mut b, b"OVSF", [1, 10, 10, 400]);
        b.extend([1; 400]);
        h(&mut b, b"OVSF", [2, 10, 10, 400]);
        b.extend([0; 400]);
        let mut s = Session::open(Cursor::new(b), Vec::new(), m(), p()).unwrap();
        assert_eq!(
            s.render(c(), 10, 10, || false).unwrap().selection.ids,
            vec![0]
        );
        let camera = Camera {
            center: [1000., 0., 0.],
            ..c()
        };
        assert!(s
            .render(camera, 10, 10, || false)
            .unwrap()
            .selection
            .ids
            .is_empty());
    }
    #[test]
    fn bad_frame_poisoned() {
        let mut b = Vec::new();
        h(&mut b, b"OVSR", [0; 4]);
        h(&mut b, b"OVSF", [2, 10, 10, 400]);
        let mut s = Session::open(Cursor::new(b), Vec::new(), m(), p()).unwrap();
        assert!(matches!(
            s.render(c(), 10, 10, || false),
            Err(Error::Protocol)
        ));
        assert!(matches!(
            s.render(c(), 10, 10, || false),
            Err(Error::Protocol)
        ));
    }
}
