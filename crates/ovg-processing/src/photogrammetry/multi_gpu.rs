//! Multi-GPU screen-space decomposition. Every GPU sees the same complete
//! Gaussian model. Disjoint screen bands avoid incorrect cross-device depth blending.
use super::ortho::Camera;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Worker,
}
#[derive(Debug, Clone, Copy)]
pub struct Band {
    pub y: u32,
    pub height: u32,
    pub width: u32,
    pub camera: Camera,
}
#[derive(Debug)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}
pub fn plan(
    camera: Camera,
    width: u32,
    height: u32,
    devices: usize,
    max_pixels: u64,
) -> Result<Vec<Band>, Error> {
    if !camera.valid()
        || width == 0
        || height == 0
        || width > 8192
        || height > 8192
        || devices == 0
        || devices > 8
        || devices > height as usize
    {
        return Err(Error::Invalid);
    }
    if u64::from(width) * u64::from(height) > max_pixels.min(4194304) {
        return Err(Error::Limit);
    }
    let mut bands = Vec::with_capacity(devices);
    for i in 0..devices {
        let y = (u64::from(height) * i as u64 / devices as u64) as u32;
        let end = (u64::from(height) * (i + 1) as u64 / devices as u64) as u32;
        bands.push(Band {
            y,
            height: end - y,
            width,
            camera: Camera {
                cy: camera.cy - f64::from(y),
                ..camera
            },
        });
    }
    Ok(bands)
}
/// No alpha blend: every pixel belongs to exactly one worker.
pub fn assemble(
    width: u32,
    height: u32,
    parts: &[(Band, Vec<u8>)],
    max_bytes: u64,
) -> Result<Image, Error> {
    let bytes = u64::from(width) * u64::from(height) * 4;
    if width == 0
        || height == 0
        || bytes > max_bytes
        || bytes > 4194304 * 4
        || parts.is_empty()
        || parts.len() > 8
    {
        return Err(Error::Limit);
    }
    let mut out = Vec::with_capacity(bytes as usize);
    let mut y = 0;
    for (b, p) in parts {
        if b.width != width
            || b.y != y
            || b.height == 0
            || b.height > height - y
            || p.len() as u64 != u64::from(width) * u64::from(b.height) * 4
        {
            return Err(Error::Invalid);
        }
        out.extend_from_slice(p);
        y += b.height;
    }
    if y != height || out.len() as u64 != bytes {
        return Err(Error::Invalid);
    }
    Ok(Image {
        width,
        height,
        rgba: out,
    })
}
#[cfg(target_os = "linux")]
pub mod cuda {
    use super::*;
    use crate::photogrammetry::gaussian_session_host as host;
    use std::{
        collections::BTreeSet,
        path::Path,
        sync::atomic::{AtomicBool, Ordering},
    };
    #[derive(Debug)]
    pub enum Failure {
        Plan(Error),
        Host(host::Error),
        Panic,
    }
    pub struct Pool {
        workers: Vec<host::Host>,
        caps: Vec<super::super::gaussian_session::Policy>,
        failed: bool,
        frame_bytes: u64,
    }
    impl Pool {
        /// Caller owns exclusive qualified physical GPU leases, immutable model,
        /// aggregate OS limits and orphan cleanup. Same pinned provider image on all GPUs.
        pub fn open(
            model: &Path,
            digest: &str,
            policies: &[host::Policy],
            host_bytes: u64,
            threads: u32,
            frame_bytes: u64,
            stop: &AtomicBool,
        ) -> Result<Self, Failure> {
            if policies.is_empty()
                || policies.len() > 8
                || frame_bytes == 0
                || frame_bytes > 4194304 * 4
            {
                return Err(Failure::Plan(Error::Invalid));
            }
            let mut ids = BTreeSet::new();
            let (mut ram, mut cpu) = (0u64, 0u32);
            for p in policies {
                if !ids.insert(p.gpu_uuid.to_ascii_lowercase())
                    || p.image_id != policies[0].image_id
                {
                    return Err(Failure::Plan(Error::Invalid));
                }
                ram = ram
                    .checked_add(p.host_bytes)
                    .ok_or(Failure::Plan(Error::Limit))?;
                cpu = cpu
                    .checked_add(u32::from(p.threads))
                    .ok_or(Failure::Plan(Error::Limit))?;
            }
            if ram
                .checked_add(frame_bytes * 3)
                .is_none_or(|n| n > host_bytes)
                || cpu > threads
            {
                return Err(Failure::Plan(Error::Limit));
            }
            let mut workers = Vec::new();
            for p in policies {
                if stop.load(Ordering::Acquire) {
                    return Err(Failure::Plan(Error::Cancelled));
                }
                workers.push(
                    host::Host::open(model, digest, p, || stop.load(Ordering::Acquire))
                        .map_err(Failure::Host)?,
                );
            }
            Ok(Self {
                workers,
                caps: policies.iter().map(|p| p.session).collect(),
                failed: false,
                frame_bytes,
            })
        }
        pub fn render(
            &mut self,
            camera: Camera,
            width: u32,
            height: u32,
            stop: &AtomicBool,
        ) -> Result<Image, Failure> {
            if self.failed {
                return Err(Failure::Plan(Error::Worker));
            }
            let bands = plan(
                camera,
                width,
                height,
                self.workers.len(),
                self.frame_bytes / 4,
            )
            .map_err(Failure::Plan)?;
            for (b, p) in bands.iter().zip(&self.caps) {
                if !p.valid()
                    || u64::from(b.width) * u64::from(b.height) > u64::from(p.max_pixels)
                    || u64::from(b.width.div_ceil(p.tile_side))
                        * u64::from(b.height.div_ceil(p.tile_side))
                        > u64::from(p.max_tiles)
                {
                    return Err(Failure::Plan(Error::Limit));
                }
            }
            let abort = AtomicBool::new(false);
            let result = std::thread::scope(|scope| {
                let mut handles = Vec::new();
                for (worker, band) in self.workers.iter_mut().zip(bands) {
                    let abort = &abort;
                    handles.push(scope.spawn(move || {
                        let f = worker.render(band.camera, band.width, band.height, || {
                            stop.load(Ordering::Acquire) || abort.load(Ordering::Acquire)
                        });
                        if f.is_err() {
                            abort.store(true, Ordering::Release);
                        }
                        f.map(|frame| (band, frame.rgba)).map_err(Failure::Host)
                    }));
                }
                let mut parts = Vec::new();
                let mut error = None;
                for h in handles {
                    match h.join() {
                        Ok(Ok(v)) => parts.push(v),
                        Ok(Err(e)) => {
                            abort.store(true, Ordering::Release);
                            if error.is_none() {
                                error = Some(e);
                            }
                        }
                        Err(_) => {
                            abort.store(true, Ordering::Release);
                            error = Some(Failure::Panic);
                        }
                    }
                }
                if let Some(e) = error {
                    Err(e)
                } else if stop.load(Ordering::Acquire) {
                    Err(Failure::Plan(Error::Cancelled))
                } else {
                    assemble(width, height, &parts, self.frame_bytes).map_err(Failure::Plan)
                }
            });
            if result.is_err() {
                self.failed = true;
                for worker in &mut self.workers {
                    worker.close();
                }
            }
            result
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn camera() -> Camera {
        Camera {
            world_to_camera: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            center: [0.; 3],
            fx: 20.,
            fy: 20.,
            cx: 4.,
            cy: 3.,
        }
    }
    #[test]
    fn odd_height_exact_bands() {
        let p = plan(camera(), 3, 7, 3, 100).unwrap();
        assert_eq!(
            p.iter()
                .map(|b| (b.y, b.height, b.camera.cy))
                .collect::<Vec<_>>(),
            vec![(0, 2, 3.), (2, 2, 1.), (4, 3, -1.)]
        );
        let parts: Vec<_> = p
            .into_iter()
            .enumerate()
            .map(|(i, b)| (b, vec![i as u8; (b.width * b.height * 4) as usize]))
            .collect();
        let a = assemble(3, 7, &parts, 100).unwrap();
        assert_eq!(a.rgba.len(), 84);
        assert_eq!(a.rgba[24], 1);
        assert_eq!(a.rgba[48], 2);
        assert!(assemble(3, 7, &parts[1..], 100).is_err());
    }
    #[test]
    fn limits() {
        assert!(plan(camera(), 4, 3, 4, 100).is_err());
        assert!(plan(camera(), 4, 3, 2, 11).is_err());
    }
}
