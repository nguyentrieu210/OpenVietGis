//! Bounded GPU preview candidate for screen-space vector geometry. Not an
//! authoritative CAD or GIS geometry engine. Never rounds stored coordinates.
use std::sync::mpsc;
use std::time::Duration;

use vello::{
    kurbo::{Affine, BezPath, Circle, Stroke},
    peniko::Color,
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

/// Render already projected screen-space paths. No host/file/network access.
/// Keep opt-in until actual desktop rendering and device parity are qualified.
pub fn preview_paths(paths: &[Vec<[f64; 2]>], width: u32, height: u32) -> Result<VectorPreview> {
    if width == 0
        || height == 0
        || width > MAX_SIDE
        || height > MAX_SIDE
        || paths.len() > MAX_VERTICES
        || paths
            .iter()
            .try_fold(0usize, |n, p| n.checked_add(p.len()))
            .is_none_or(|n| n > MAX_VERTICES)
        || paths
            .iter()
            .flatten()
            .flatten()
            .any(|v| !v.is_finite() || v.abs() > 1e6)
    {
        return Err("GPU_PREVIEW_LIMIT");
    }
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
        let mut renderer =
            Renderer::new(&device, RendererOptions::default()).map_err(|_| "GPU_RENDERER")?;
        let mut scene = Scene::new();
        for path in paths.iter().filter(|p| !p.is_empty()) {
            if path.len() == 1 {
                scene.fill(vello::peniko::Fill::NonZero, Affine::IDENTITY, Color::from_rgb8(24,100,220), None, &Circle::new((path[0][0],path[0][1]), 2.5));
                continue;
            }
            let mut bez = BezPath::new();
            bez.move_to((path[0][0], path[0][1]));
            for point in &path[1..] {
                bez.line_to((point[0], point[1]));
            }
            scene.stroke(
                &Stroke::new(1.5),
                Affine::IDENTITY,
                Color::from_rgb8(24, 100, 220),
                None,
                &bez,
            );
        }
        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("OVG candidate vector preview"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        renderer
            .render_to_texture(
                &device,
                &queue,
                &scene,
                &texture.create_view(&wgpu::TextureViewDescriptor::default()),
                &RenderParams {
                    base_color: Color::from_rgb8(255, 255, 255),
                    width,
                    height,
                    antialiasing_method: AaConfig::Msaa8,
                },
            )
            .map_err(|_| "GPU_RENDER")?;
        let stride = (width * 4).div_ceil(256) * 256;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("OVG bounded preview readback"),
            size: u64::from(stride) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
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
        let submission = queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        let (sender, receiver) = mpsc::sync_channel(1);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        device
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
        Ok(VectorPreview {
            width,
            height,
            rgba,
            adapter: info.name,
            backend: format!("{:?}", info.backend),
        })
    })
}

/// Fit original CAD XY coordinates using f64 before handing screen-space
/// coordinates to the GPU. This is an outline preview, not a geometry write.
pub fn preview_fitted_paths(paths: &[Vec<[f64; 2]>], width:u32, height:u32) -> Result<VectorPreview> {
    if width < 64 || height < 64 || width > MAX_SIDE || height > MAX_SIDE
        || paths.len() > MAX_VERTICES || paths.iter().try_fold(0usize,|n,p|n.checked_add(p.len())).is_none_or(|n|n>MAX_VERTICES) {
        return Err("GPU_PREVIEW_LIMIT");
    }
    let mut lo=[f64::INFINITY;2]; let mut hi=[f64::NEG_INFINITY;2];
    for p in paths.iter().flatten() {
        for i in 0..2 {
            if !p[i].is_finite() || p[i].abs()>1e12 { return Err("GPU_PREVIEW_LIMIT"); }
            lo[i]=lo[i].min(p[i]);hi[i]=hi[i].max(p[i]);
        }
    }
    if !lo[0].is_finite() { return Err("GPU_PREVIEW_EMPTY"); }
    let center=[(lo[0]+hi[0])/2.,(lo[1]+hi[1])/2.];
    let scale=((f64::from(width)-32.)/(hi[0]-lo[0]).max(1e-9)).min((f64::from(height)-32.)/(hi[1]-lo[1]).max(1e-9));
    let projected:Vec<Vec<[f64;2]>>=paths.iter().map(|p|p.iter().map(|v|[
        f64::from(width)/2.+(v[0]-center[0])*scale,
        f64::from(height)/2.-(v[1]-center[1])*scale,
    ]).collect()).collect();
    preview_paths(&projected,width,height)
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
