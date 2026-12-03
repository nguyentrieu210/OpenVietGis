//! Bounded shelf-packed RGB texture atlas for already UV-mapped mesh patches.
//! Edge padding prevents immediate bilinear bleed. No automatic UV unwrap,
//! camera visibility optimization, radiometric balancing or mipmap generation.
use super::{
    glb_export,
    mesh::{Mesh, Vertex},
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
    Cancelled,
    Export(glb_export::Error),
}
pub struct Patch<'a> {
    pub mesh: &'a Mesh,
    pub width: u32,
    pub height: u32,
    pub rgb: &'a [u8],
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub width: u32,
    pub max_height: u32,
    pub padding: u32,
    pub max_pixels: u64,
    pub max_vertices: usize,
    pub max_triangles: usize,
    pub max_work_bytes: u64,
}
#[derive(Debug, Clone, Copy)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}
pub struct Atlas {
    pub mesh: Mesh,
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
    pub rects: Vec<Rect>,
}
pub fn build(
    patches: &[Patch<'_>],
    origin: [f64; 3],
    p: Policy,
    mut stop: impl FnMut() -> bool,
) -> Result<Atlas, Error> {
    if patches.is_empty()
        || patches.len() > 4096
        || !origin.iter().all(|v| v.is_finite())
        || p.width == 0
        || p.width > 8192
        || p.max_height == 0
        || p.max_height > 8192
        || !(1..=16).contains(&p.padding)
    {
        return Err(Error::Invalid);
    }
    let mut rects = vec![];
    let (mut x, mut y, mut row) = (0u32, 0u32, 0u32);
    let (mut nv, mut nt) = (0usize, 0usize);
    for a in patches {
        if stop() {
            return Err(Error::Cancelled);
        }
        if a.width == 0
            || a.height == 0
            || a.width > 8192
            || a.height > 8192
            || a.rgb.len() as u64 != u64::from(a.width) * u64::from(a.height) * 3
            || a.mesh.vertices.is_empty()
            || a.mesh.triangles.is_empty()
            || !a.mesh.origin.iter().all(|v| v.is_finite())
        {
            return Err(Error::Invalid);
        }
        nv = nv.checked_add(a.mesh.vertices.len()).ok_or(Error::Limit)?;
        nt = nt.checked_add(a.mesh.triangles.len()).ok_or(Error::Limit)?;
        if nv > p.max_vertices.min(4_000_000) || nt > p.max_triangles.min(8_000_000) {
            return Err(Error::Limit);
        }
        let w = a.width + 2 * p.padding;
        let h = a.height + 2 * p.padding;
        if w > p.width || h > p.max_height {
            return Err(Error::Limit);
        }
        if x + w > p.width {
            x = 0;
            y = y.checked_add(row).ok_or(Error::Limit)?;
            row = 0;
        }
        if y + h > p.max_height {
            return Err(Error::Limit);
        }
        rects.push(Rect {
            x: x + p.padding,
            y: y + p.padding,
            width: a.width,
            height: a.height,
        });
        x += w;
        row = row.max(h);
    }
    let height = y + row;
    let pixels = u64::from(p.width) * u64::from(height);
    if pixels > p.max_pixels.min(32_000_000)
        || pixels * 3 + nv as u64 * 24 + nt as u64 * 12 + 65536 > p.max_work_bytes
    {
        return Err(Error::Limit);
    }
    let mut rgb = vec![0; pixels as usize * 3];
    let mut vertices = Vec::with_capacity(nv);
    let mut triangles = Vec::with_capacity(nt);
    for (a, r) in patches.iter().zip(&rects) {
        for yy in r.y - p.padding..r.y + r.height + p.padding {
            if stop() {
                return Err(Error::Cancelled);
            }
            let sy = yy.saturating_sub(r.y).min(r.height - 1);
            for xx in r.x - p.padding..r.x + r.width + p.padding {
                let sx = xx.saturating_sub(r.x).min(r.width - 1);
                let src = (sy as usize * a.width as usize + sx as usize) * 3;
                let dst = (yy as usize * p.width as usize + xx as usize) * 3;
                rgb[dst..dst + 3].copy_from_slice(&a.rgb[src..src + 3]);
            }
        }
        let base = vertices.len() as u32;
        for (i, v) in a.mesh.vertices.iter().enumerate() {
            if i % 4096 == 0 && stop() {
                return Err(Error::Cancelled);
            }
            if !v.xyz.iter().all(|v| v.is_finite())
                || !v.uv.iter().all(|v| v.is_finite() && (0. ..=1.).contains(v))
            {
                return Err(Error::Invalid);
            }
            let xyz: [f32; 3] = std::array::from_fn(|k| {
                (a.mesh.origin[k] - origin[k] + f64::from(v.xyz[k])) as f32
            });
            if !xyz.iter().all(|v| v.is_finite() && v.abs() <= 1e7) {
                return Err(Error::Invalid);
            }
            // Keep coordinates within the source image's padded rect. Original
            // normalized UVs use pixel-center convention; affine transform preserves it.
            let uv = [
                (r.x as f32 + v.uv[0] * r.width as f32) / p.width as f32,
                (r.y as f32 + v.uv[1] * r.height as f32) / height as f32,
            ];
            vertices.push(Vertex { xyz, uv });
        }
        for (i, t) in a.mesh.triangles.iter().enumerate() {
            if i % 4096 == 0 && stop() {
                return Err(Error::Cancelled);
            }
            if t.iter().any(|&i| i as usize >= a.mesh.vertices.len())
                || t[0] == t[1]
                || t[0] == t[2]
                || t[1] == t[2]
            {
                return Err(Error::Invalid);
            }
            triangles.push(t.map(|v| v + base));
        }
    }
    Ok(Atlas {
        mesh: Mesh {
            origin,
            vertices,
            triangles,
        },
        width: p.width,
        height,
        rgb,
        rects,
    })
}
fn crc32(b: &[u8]) -> u32 {
    let mut c = 0xffffffffu32;
    for &x in b {
        c ^= u32::from(x);
        for _ in 0..8 {
            c = (c >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(c & 1));
        }
    }
    !c
}
fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    let at = out.len();
    out.extend(kind);
    out.extend(data);
    let crc = crc32(&out[at..]);
    out.extend(crc.to_be_bytes());
}
/// Simple lossless PNG writer with filter 0 and stored DEFLATE blocks.
/// No compression benefit; intended as an offline dependency-free baseline.
fn png_pixels(
    width: u32,
    height: u32,
    data: &[u8],
    channels: u32,
    max_bytes: u64,
    mut stop: impl FnMut() -> bool,
) -> Result<Vec<u8>, Error> {
    let pixels = u64::from(width) * u64::from(height);
    if width == 0
        || height == 0
        || width > 8192
        || height > 8192
        || pixels > 32_000_000
        || !matches!(channels, 3 | 4)
        || data.len() as u64 != pixels * u64::from(channels)
    {
        return Err(Error::Invalid);
    }
    let raw = pixels * u64::from(channels) + u64::from(height);
    let cap = raw + raw.div_ceil(65535) * 5 + 128;
    if cap > max_bytes || cap > 128 << 20 {
        return Err(Error::Limit);
    }
    let mut filtered = Vec::with_capacity(raw as usize);
    for row in data.chunks_exact(width as usize * channels as usize) {
        if stop() {
            return Err(Error::Cancelled);
        }
        filtered.push(0);
        filtered.extend(row);
    }
    let mut z = Vec::with_capacity(cap as usize);
    z.extend([0x78, 0x01]);
    let (mut s1, mut s2) = (1u32, 0u32);
    let blocks = filtered.len().div_ceil(65535);
    for (i, b) in filtered.chunks(65535).enumerate() {
        if stop() {
            return Err(Error::Cancelled);
        }
        z.push(u8::from(i + 1 == blocks));
        let n = b.len() as u16;
        z.extend(n.to_le_bytes());
        z.extend((!n).to_le_bytes());
        z.extend(b);
        for &x in b {
            s1 = (s1 + u32::from(x)) % 65521;
            s2 = (s2 + s1) % 65521;
        }
    }
    z.extend(((s2 << 16) | s1).to_be_bytes());
    drop(filtered);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend(width.to_be_bytes());
    ihdr.extend(height.to_be_bytes());
    ihdr.extend([8, if channels == 4 { 6 } else { 2 }, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    if out.len() as u64 > max_bytes {
        return Err(Error::Limit);
    }
    Ok(out)
}
fn png(a: &Atlas, max_bytes: u64, stop: impl FnMut() -> bool) -> Result<Vec<u8>, Error> {
    png_pixels(a.width, a.height, &a.rgb, 3, max_bytes, stop)
}
/// Preserve the orthomosaic's alpha channel. Transparent samples remain nodata.
#[cfg_attr(not(windows), allow(dead_code))] // callers are Windows-only
pub(super) fn rgba_png(
    width: u32,
    height: u32,
    pixels: &[u8],
    max_bytes: u64,
    stop: impl FnMut() -> bool,
) -> Result<Vec<u8>, Error> {
    png_pixels(width, height, pixels, 4, max_bytes, stop)
}
pub fn encode_glb(
    a: &Atlas,
    epsg: u16,
    max_bytes: u64,
    max_work_bytes: u64,
    mut stop: impl FnMut() -> bool,
) -> Result<Vec<u8>, Error> {
    // Account for retained atlas, intermediate PNG buffers and GLB copies.
    let work = (a.rgb.len() as u64)
        .checked_mul(5)
        .and_then(|v| v.checked_add(max_bytes.checked_mul(2)?))
        .and_then(|v| {
            v.checked_add(a.mesh.vertices.len() as u64 * 24 + a.mesh.triangles.len() as u64 * 12)
        })
        .ok_or(Error::Limit)?;
    if work > max_work_bytes {
        return Err(Error::Limit);
    }
    let image = png(a, max_bytes, &mut stop)?;
    if stop() {
        return Err(Error::Cancelled);
    }
    glb_export::encode_png_atlas(&a.mesh, epsg, &image, max_bytes).map_err(Error::Export)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packs_two_images_with_padding_and_embeds_png() {
        let m = Mesh {
            origin: [0.; 3],
            vertices: vec![
                Vertex {
                    xyz: [0., 0., 0.],
                    uv: [0.5, 0.5],
                },
                Vertex {
                    xyz: [1., 0., 0.],
                    uv: [0.5, 0.5],
                },
                Vertex {
                    xyz: [0., 1., 0.],
                    uv: [0.5, 0.5],
                },
            ],
            triangles: vec![[0, 1, 2]],
        };
        let p = Policy {
            width: 6,
            max_height: 3,
            padding: 1,
            max_pixels: 18,
            max_vertices: 6,
            max_triangles: 2,
            max_work_bytes: 1 << 20,
        };
        let a = build(
            &[
                Patch {
                    mesh: &m,
                    width: 1,
                    height: 1,
                    rgb: &[255, 0, 0],
                },
                Patch {
                    mesh: &m,
                    width: 1,
                    height: 1,
                    rgb: &[0, 0, 255],
                },
            ],
            [0.; 3],
            p,
            || false,
        )
        .unwrap();
        assert_eq!(&a.rgb[..9], &[255, 0, 0, 255, 0, 0, 255, 0, 0]);
        assert_eq!(&a.rgb[9..18], &[0, 0, 255, 0, 0, 255, 0, 0, 255]);
        assert_eq!(a.mesh.triangles, vec![[0, 1, 2], [3, 4, 5]]);
        assert_eq!(a.mesh.vertices[0].uv, [0.25, 0.5]);
        assert_eq!(a.mesh.vertices[3].uv, [0.75, 0.5]);
        let b = encode_glb(&a, 32648, 16384, 1 << 20, || false).unwrap();
        let n = u32::from_le_bytes(b[12..16].try_into().unwrap()) as usize;
        let j: serde_json::Value = serde_json::from_slice(&b[20..20 + n]).unwrap();
        assert_eq!(j["images"][0]["mimeType"], "image/png");
        let at = 28 + n + j["bufferViews"][3]["byteOffset"].as_u64().unwrap() as usize;
        assert_eq!(&b[at..at + 8], b"\x89PNG\r\n\x1a\n");
    }
    #[test]
    fn crc_fixture() {
        assert_eq!(crc32(b"123456789"), 0xcbf43926);
    }
    #[test]
    fn rgba_png_preserves_transparency_and_bounds() {
        let rgba = [255, 0, 0, 255, 0, 50, 200, 0];
        let b = rgba_png(2, 1, &rgba, 1024, || false).unwrap();
        assert_eq!(&b[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(b[25], 6);
        let idat = b.windows(4).position(|w| w == b"IDAT").unwrap() + 4;
        // zlib header (2), stored block flag/LEN/NLEN (5), filter byte (1).
        assert_eq!(&b[idat + 8..idat + 16], &rgba);
        assert!(matches!(
            rgba_png(2, 1, &rgba, 100, || false),
            Err(Error::Limit)
        ));
        assert!(matches!(
            rgba_png(2, 1, &rgba[..7], 1024, || false),
            Err(Error::Invalid)
        ));
        assert!(matches!(
            rgba_png(2, 1, &rgba, 1024, || true),
            Err(Error::Cancelled)
        ));
    }
}
