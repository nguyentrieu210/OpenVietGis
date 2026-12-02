//! Bounded GPU preview candidate for screen-space vector geometry. Not an
//! authoritative CAD or GIS geometry engine. Never rounds stored coordinates.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::time::Duration;

use vello::{
    kurbo::{Affine, BezPath, Circle, Stroke},
    peniko::{Color, Fill},
    AaConfig, RenderParams, Renderer, RendererOptions, Scene,
};

use crate::Result;

const MAX_SIDE: u32 = 2048;
const MAX_VERTICES: usize = 100_000;

pub struct VectorPreview {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub adapter: String,
    pub backend: String,
}

/// One screen-space entity. Its rings share a single even-odd fill.
pub struct Shape {
    pub paths: Vec<Vec<[f64; 2]>>,
    pub rgb: [u8; 3],
    pub fill: bool,
}

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Renderer,
    adapter: String,
    backend: String,
    lost: Arc<AtomicBool>,
}

// Adapter, device and shader setup dominate a frame, so one healthy device is kept.
static GPU: Mutex<Option<Gpu>> = Mutex::new(None);

impl Gpu {
    /// Runtime capability detection: only a hardware adapter is accepted.
    fn open() -> Result<Self> {
        pollster::block_on(async {
            let descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
            #[cfg(target_os = "windows")]
            let descriptor = {
                // The Windows hardware probe succeeded on DX12 and crashed while
                // creating the Vulkan device on Intel UHD 630.
                let mut descriptor = descriptor;
                descriptor.backends = wgpu::Backends::DX12;
                descriptor
            };
            let instance = wgpu::Instance::new(descriptor);
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::LowPower,
                    force_fallback_adapter: false,
                    compatible_surface: None,
                    ..Default::default()
                })
                .await
                .map_err(|_| "GPU_UNAVAILABLE")?;
            let info = adapter.get_info();
            if info.device_type == wgpu::DeviceType::Cpu {
                return Err("GPU_HARDWARE_REQUIRED");
            }
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor::default())
                .await
                .map_err(|_| "GPU_DEVICE")?;
            let lost = Arc::new(AtomicBool::new(false));
            let flag = lost.clone();
            device.set_device_lost_callback(move |_, _| flag.store(true, Ordering::Release));
            // wgpu's default handler panics; retire the device instead.
            let flag = lost.clone();
            device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
                eprintln!("wgpu preview error: {error}");
                flag.store(true, Ordering::Release);
            }));
            let renderer =
                Renderer::new(&device, RendererOptions::default()).map_err(|_| "GPU_RENDERER")?;
            Ok(Self {
                device,
                queue,
                renderer,
                adapter: info.name,
                backend: format!("{:?}", info.backend),
                lost,
            })
        })
    }

    fn render(&mut self, scene: &Scene, width: u32, height: u32) -> Result<Vec<u8>> {
        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("OVG candidate vector preview"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        self.renderer
            .render_to_texture(
                &self.device,
                &self.queue,
                scene,
                &texture.create_view(&wgpu::TextureViewDescriptor::default()),
                &RenderParams {
                    base_color: Color::from_rgb8(0xf1, 0xf5, 0xf6),
                    width,
                    height,
                    antialiasing_method: AaConfig::Msaa8,
                },
            )
            .map_err(|_| "GPU_RENDER")?;
        let stride = (width * 4).div_ceil(256) * 256;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("OVG bounded preview readback"),
            size: u64::from(stride) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: Some(height),
                },
            },
            extent,
        );
        let submission = self.queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        let (sender, receiver) = mpsc::sync_channel(1);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(Duration::from_secs(10)),
            })
            .map_err(|_| "GPU_TIMEOUT")?;
        receiver
            .recv_timeout(Duration::from_secs(1))
            .map_err(|_| "GPU_READBACK_TIMEOUT")?
            .map_err(|_| "GPU_READBACK")?;
        let mapped = slice.get_mapped_range().map_err(|_| "GPU_READBACK_RANGE")?;
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for row in mapped.chunks_exact(stride as usize) {
            rgba.extend_from_slice(&row[..(width * 4) as usize]);
        }
        drop(mapped);
        buffer.unmap();
        Ok(rgba)
    }
}

/// Render already projected screen-space shapes, with the stroke, fill and
/// point sizes of the CAD canvas at its 1.6 device scale. No host/file/network
/// access. Keep opt-in until desktop rendering and device parity are qualified.
/// Callers keep their software renderer for every error returned here.
pub fn preview_shapes(shapes: &[Shape], width: u32, height: u32) -> Result<VectorPreview> {
    if width == 0
        || height == 0
        || width > MAX_SIDE
        || height > MAX_SIDE
        || shapes.len() > MAX_VERTICES
        || shapes
            .iter()
            .flat_map(|s| &s.paths)
            .try_fold(0usize, |n, p| n.checked_add(p.len().max(1)))
            .is_none_or(|n| n > MAX_VERTICES)
        || shapes
            .iter()
            .flat_map(|s| &s.paths)
            .flatten()
            .flatten()
            .any(|v| !v.is_finite() || v.abs() > 1e6)
    {
        return Err("GPU_PREVIEW_LIMIT");
    }
    let mut scene = Scene::new();
    for shape in shapes {
        let [r, g, b] = shape.rgb;
        let color = Color::from_rgb8(r, g, b);
        let mut bez = BezPath::new();
        for path in shape.paths.iter().filter(|p| p.len() > 1) {
            bez.move_to((path[0][0], path[0][1]));
            for point in &path[1..] {
                bez.line_to((point[0], point[1]));
            }
            if shape.fill {
                bez.close_path();
            }
        }
        if shape.fill {
            let tint = Color::from_rgba8(r, g, b, 61);
            scene.fill(Fill::EvenOdd, Affine::IDENTITY, tint, None, &bez);
        }
        scene.stroke(&Stroke::new(3.2), Affine::IDENTITY, color, None, &bez);
        for path in shape.paths.iter().filter(|p| p.len() == 1) {
            let dot = Circle::new((path[0][0], path[0][1]), 6.4);
            scene.fill(Fill::NonZero, Affine::IDENTITY, color, None, &dot);
        }
    }
    // The device is taken out while in use: an error, loss or panic leaves the
    // slot empty and the next call opens a fresh one.
    let mut slot = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let mut gpu = match slot.take() {
        Some(gpu) if !gpu.lost.load(Ordering::Acquire) => gpu,
        _ => Gpu::open()?,
    };
    let rgba = gpu.render(&scene, width, height)?;
    if gpu.lost.load(Ordering::Acquire) {
        return Err("GPU_DEVICE_LOST");
    }
    let preview = VectorPreview {
        width,
        height,
        rgba,
        adapter: gpu.adapter.clone(),
        backend: gpu.backend.clone(),
    };
    *slot = Some(gpu);
    Ok(preview)
}

/// Outline-only form of [`preview_shapes`] for already projected paths.
pub fn preview_paths(paths: &[Vec<[f64; 2]>], width: u32, height: u32) -> Result<VectorPreview> {
    let shapes: Vec<Shape> = paths
        .iter()
        .map(|p| Shape {
            paths: vec![p.clone()],
            rgb: [24, 100, 220],
            fill: false,
        })
        .collect();
    preview_shapes(&shapes, width, height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resource_limits_do_not_touch_gpu() {
        assert!(preview_paths(&[], 2049, 20).is_err());
        assert!(preview_paths(&[vec![[f64::NAN, 0.]]], 20, 20).is_err());
    }

    /// Requires a real hardware GPU. Opt-in separately from portable unit tests.
    #[test]
    #[ignore = "requires qualified native hardware adapter"]
    fn hardware_path_preview() {
        let p = preview_paths(&[vec![[8., 8.], [56., 56.]]], 64, 64).unwrap();
        #[cfg(target_os = "windows")]
        assert_eq!(p.backend, "Dx12");
        assert_eq!(p.rgba.len(), 64 * 64 * 4);
        assert!(p
            .rgba
            .chunks_exact(4)
            .any(|pixel| pixel[0] < 200 && pixel[2] > pixel[0]));
        eprintln!("wgpu/Vello adapter={} backend={}", p.adapter, p.backend);
    }
}
