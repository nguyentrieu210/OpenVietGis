//! Reference untextured glTF 2.0 binary terrain export.
//! Converts local projected Z-up to glTF Y-up; retains origin/CRS in extras.
//! Not a georeferenced 3D Tiles tileset; no material texture or atlas.
use super::mesh::Mesh;
use serde_json::json;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
    Serialization,
}
pub fn encode(mesh: &Mesh, epsg: u16, max_bytes: u64) -> Result<Vec<u8>, Error> {
    encode_inner(mesh, epsg, max_bytes, None)
}
/// Texture must be a verified undistorted JPEG corresponding to mesh UVs.
/// Explicit dimensions and decoded buffer admission avoid unbounded images.
/// Unlit material retains photographed color without artificial lighting.
pub fn encode_textured(
    mesh: &Mesh,
    epsg: u16,
    jpeg: &[u8],
    width: u32,
    height: u32,
    max_decode_bytes: u64,
    max_bytes: u64,
) -> Result<Vec<u8>, Error> {
    if jpeg.is_empty()
        || jpeg.len() > 64 * 1024 * 1024
        || width == 0
        || height == 0
        || width > 8192
        || height > 8192
    {
        return Err(Error::Invalid);
    }
    let limits = super::images::Limits {
        max_header_bytes: 1024 * 1024,
        max_side: 8192,
        max_pixels: 32_000_000,
    };
    let decoded =
        super::jpeg::decode(jpeg, limits, max_decode_bytes).map_err(|_| Error::Invalid)?;
    if decoded.dimensions != (super::images::Dimensions { width, height }) {
        return Err(Error::Invalid);
    }
    drop(decoded);
    encode_inner(mesh, epsg, max_bytes, Some((jpeg, "image/jpeg", false)))
}
pub(super) fn encode_png_atlas(
    mesh: &Mesh,
    epsg: u16,
    png: &[u8],
    max_bytes: u64,
) -> Result<Vec<u8>, Error> {
    // Internal only: caller constructs PNG from bounded validated RGB.
    encode_inner(mesh, epsg, max_bytes, Some((png, "image/png", false)))
}
/// Internal: caller encoded this JPEG from its own bounded atlas (SPEC 098).
pub(super) fn encode_jpeg_atlas(
    mesh: &Mesh,
    epsg: u16,
    jpeg: &[u8],
    max_bytes: u64,
) -> Result<Vec<u8>, Error> {
    encode_inner(mesh, epsg, max_bytes, Some((jpeg, "image/jpeg", false)))
}
/// Internal path for the verified, same-grid RGBA orthomosaic PNG.
pub(super) fn encode_png_rgba(
    mesh: &Mesh,
    epsg: u16,
    png: &[u8],
    max_bytes: u64,
) -> Result<Vec<u8>, Error> {
    encode_inner(mesh, epsg, max_bytes, Some((png, "image/png", true)))
}
fn encode_inner(
    mesh: &Mesh,
    epsg: u16,
    max_bytes: u64,
    texture: Option<(&[u8], &str, bool)>,
) -> Result<Vec<u8>, Error> {
    if epsg == 0
        || epsg >= 32767
        || mesh.vertices.is_empty()
        || mesh.triangles.is_empty()
        || !mesh.origin.iter().all(|v| v.is_finite())
    {
        return Err(Error::Invalid);
    }
    if mesh.vertices.len() > 4_000_000 || mesh.triangles.len() > 8_000_000 {
        return Err(Error::Limit);
    }
    let nv = mesh.vertices.len();
    let ni = mesh.triangles.len().checked_mul(3).ok_or(Error::Limit)?;
    let pos = nv.checked_mul(12).ok_or(Error::Limit)?;
    let uv = nv.checked_mul(8).ok_or(Error::Limit)?;
    let idx = ni.checked_mul(4).ok_or(Error::Limit)?;
    let size = pos
        .checked_add(uv)
        .and_then(|n| n.checked_add(idx))
        .ok_or(Error::Limit)?;
    if size as u64 > max_bytes || size > 256 * 1024 * 1024 {
        return Err(Error::Limit);
    }
    let texture_len = texture.map_or(0, |v| v.0.len());
    let full_size = size
        .checked_add(texture_len)
        .and_then(|v| v.checked_add((4 - texture_len % 4) % 4))
        .ok_or(Error::Limit)?;
    if full_size as u64 > max_bytes || full_size > 256 * 1024 * 1024 {
        return Err(Error::Limit);
    }
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    let mut bin = Vec::with_capacity(full_size);
    for v in &mesh.vertices {
        if !v.xyz.iter().chain(v.uv.iter()).all(|x| x.is_finite())
            || v.uv.iter().any(|x| !(0.0..=1.0).contains(x))
        {
            return Err(Error::Invalid);
        }
        let p = [v.xyz[0], v.xyz[2], -v.xyz[1]];
        for i in 0..3 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
            bin.extend(p[i].to_le_bytes());
        }
    }
    for v in &mesh.vertices {
        for x in v.uv {
            bin.extend(x.to_le_bytes());
        }
    }
    for t in &mesh.triangles {
        if t[0] == t[1] || t[1] == t[2] || t[2] == t[0] || t.iter().any(|i| *i as usize >= nv) {
            return Err(Error::Invalid);
        }
        for i in t {
            bin.extend(i.to_le_bytes());
        }
    }
    if let Some((image, _, _)) = texture {
        bin.extend(image);
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
    }
    let mut doc = json!({"asset":{"version":"2.0","generator":"OpenVietGIS Photogrammetry"},
 "scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0,"extras":{"projectedOrigin":mesh.origin,"epsg":epsg,"localAxes":"east,up,-north"}}],
 "meshes":[{"primitives":[{"attributes":{"POSITION":0,"TEXCOORD_0":1},"indices":2,"mode":4}]}],
 "buffers":[{"byteLength":full_size}],
 "bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":pos,"target":34962},
 {"buffer":0,"byteOffset":pos,"byteLength":uv,"target":34962},
 {"buffer":0,"byteOffset":pos+uv,"byteLength":idx,"target":34963}],
 "accessors":[{"bufferView":0,"componentType":5126,"count":nv,"type":"VEC3","min":lo,"max":hi},
 {"bufferView":1,"componentType":5126,"count":nv,"type":"VEC2"},
 {"bufferView":2,"componentType":5125,"count":ni,"type":"SCALAR"}]});
    if let Some((_, mime, masked)) = texture {
        doc["extensionsUsed"] = json!(["KHR_materials_unlit"]);
        doc["extensionsRequired"] = json!(["KHR_materials_unlit"]);
        doc["bufferViews"]
            .as_array_mut()
            .ok_or(Error::Serialization)?
            .push(json!({"buffer":0,"byteOffset":size,"byteLength":texture_len}));
        doc["images"] = json!([{"bufferView":3,"mimeType":mime}]);
        doc["samplers"] = json!([{"magFilter":9729,"minFilter":9729,"wrapS":33071,"wrapT":33071}]);
        doc["textures"] = json!([{"source":0,"sampler":0}]);
        doc["materials"] = json!([{"pbrMetallicRoughness":{"baseColorTexture":{"index":0,"texCoord":0},"metallicFactor":0.,"roughnessFactor":1.},"extensions":{"KHR_materials_unlit":{}}}]);
        if masked {
            doc["materials"][0]["alphaMode"] = json!("MASK");
            doc["materials"][0]["alphaCutoff"] = json!(0.5);
        }
        doc["meshes"][0]["primitives"][0]["material"] = json!(0);
    }
    let mut j = serde_json::to_vec(&doc).map_err(|_| Error::Serialization)?;
    while j.len() % 4 != 0 {
        j.push(b' ');
    }
    let total = 28usize
        .checked_add(j.len())
        .and_then(|n| n.checked_add(bin.len()))
        .ok_or(Error::Limit)?;
    if total as u64 > max_bytes || total > 256 * 1024 * 1024 {
        return Err(Error::Limit);
    }
    let mut out = Vec::with_capacity(total);
    out.extend(b"glTF");
    out.extend(2u32.to_le_bytes());
    out.extend((total as u32).to_le_bytes());
    out.extend((j.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(j);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin);
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::super::{mesh::terrain, ortho::Grid};
    use super::*;
    fn sample() -> Mesh {
        terrain(
            Grid {
                origin_x: 500000.,
                origin_y: 1200000.,
                gsd: 1.,
                width: 2,
                height: 2,
            },
            &[10.; 4],
            10.,
            4,
            2,
            2.,
        )
        .unwrap()
    }
    #[test]
    fn glb_structure_and_coordinate_metadata() {
        let b = encode(&sample(), 32648, 4096).unwrap();
        assert_eq!(&b[..4], b"glTF");
        assert_eq!(
            u32::from_le_bytes(b[8..12].try_into().unwrap()) as usize,
            b.len()
        );
        let n = u32::from_le_bytes(b[12..16].try_into().unwrap()) as usize;
        let j: serde_json::Value = serde_json::from_slice(&b[20..20 + n]).unwrap();
        assert_eq!(j["nodes"][0]["extras"]["epsg"], 32648);
        assert_eq!(j["accessors"][2]["count"], 6);
        assert_eq!(&b[24 + n..28 + n], b"BIN\0");
    }
    #[test]
    fn textured_glb_embeds_exact_jpeg_and_aligned_chunk() {
        let jpeg = super::super::jpeg::tests::fixture();
        let b = encode_textured(&sample(), 32648, &jpeg, 2, 2, 4096, 16384).unwrap();
        let n = u32::from_le_bytes(b[12..16].try_into().unwrap()) as usize;
        let j: serde_json::Value = serde_json::from_slice(&b[20..20 + n]).unwrap();
        assert_eq!(j["images"][0]["mimeType"], "image/jpeg");
        assert_eq!(j["meshes"][0]["primitives"][0]["material"], 0);
        let at = 28 + n + j["bufferViews"][3]["byteOffset"].as_u64().unwrap() as usize;
        assert_eq!(&b[at..at + jpeg.len()], jpeg.as_slice());
        assert_eq!(b.len() % 4, 0);
        assert!(encode_textured(&sample(), 32648, &jpeg, 3, 2, 4096, 16384).is_err());
    }
    #[test]
    fn rejects_invalid_indices_and_budget() {
        let mut m = sample();
        m.triangles[0][0] = 100;
        assert_eq!(encode(&m, 32648, 4096), Err(Error::Invalid));
        assert_eq!(encode(&sample(), 32648, 10), Err(Error::Limit));
    }
}
