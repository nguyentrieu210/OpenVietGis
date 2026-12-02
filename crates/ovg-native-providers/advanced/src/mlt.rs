//! Candidate conversion of already authorized, canonically generated MVT.
//! Never accept an arbitrary external tile URL or bypass the source ACL.
use mlt_core::{
    encoder::{EncoderConfig, Network, Profile, Tessellation},
    mvt::{mvt_to_feature_collection, mvt_to_tile_layers, tile_layers_to_mvt},
    Decoder, Parser,
};

use crate::Result;

const MAX_TILE_BYTES: usize = 4 * 1024 * 1024;
const MAX_FEATURES: usize = 10_000;
const DECODE_BYTES: u32 = 32 * 1024 * 1024;

/// Strict V1 MLT candidate. Fails closed if the encoding changes IDs,
/// geometry order or values (including integer-to-float coercion).
/// Caller retains the original MVT when this provider is not qualified.
pub fn transcode_generated_mvt(input: &[u8]) -> Result<Vec<u8>> {
    if input.len() > MAX_TILE_BYTES {
        return Err("MLT_INPUT_LIMIT");
    }
    if input.is_empty() {
        return Ok(Vec::new());
    }
    let original = mvt_to_feature_collection(input).map_err(|_| "MLT_INVALID_MVT")?;
    if original.features.len() > MAX_FEATURES {
        return Err("MLT_FEATURE_LIMIT");
    }
    let layers = mvt_to_tile_layers(input).map_err(|_| "MLT_INVALID_MVT")?;
    // A non-empty MVT with an empty layer has observable layer metadata;
    // the candidate encoder omits empty layers, so reject it.
    if layers.len() > 16 || layers.iter().any(|l| l.features().is_empty()) {
        return Err("MLT_LAYER_PROFILE");
    }
    let cfg = EncoderConfig::from_profile(Profile::Web(Network::Cellular4G))
        .with_spatial_morton_sort(false)
        .with_spatial_hilbert_sort(false)
        .with_id_sort(false)
        .with_tessellation(Tessellation::Off);
    let mut out = Vec::new();
    for layer in &layers {
        let bytes = layer.encode(cfg).map_err(|_| "MLT_ENCODE")?;
        if out.len().saturating_add(bytes.len()) > MAX_TILE_BYTES {
            return Err("MLT_OUTPUT_LIMIT");
        }
        out.extend(bytes);
    }
    let mut parser = Parser::with_max_size(DECODE_BYTES);
    let mut decoder = Decoder::with_max_size(DECODE_BYTES);
    let decoded = parser.parse_layers(&out).map_err(|_| "MLT_DECODE")?;
    let mut roundtrip = Vec::new();
    for layer in decoded {
        let layer = layer
            .into_tile(&mut decoder)
            .map_err(|_| "MLT_DECODE")?
            .ok_or("MLT_UNKNOWN_LAYER")?;
        roundtrip.push(layer);
    }
    let mvt = tile_layers_to_mvt(&roundtrip).map_err(|_| "MLT_ROUNDTRIP")?;
    let check = mvt_to_feature_collection(&mvt).map_err(|_| "MLT_ROUNDTRIP")?;
    if original != check {
        return Err("MLT_PARITY_MISMATCH");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mlt_core::fast_mvt::{MvtGeomType, MvtTileBuilder, MvtValueRef};

    #[test]
    fn preserves_canonical_point_tile() {
        let mut tile = MvtTileBuilder::new();
        let mut layer = tile.layer("features").unwrap();
        for i in 0..512_u64 {
            let mut f = layer.feature_of(MvtGeomType::Point);
            f.points([mlt_core::geo_types::Coord {
                x: i as i32,
                y: i as i32,
            }])
            .unwrap();
            f.id(Some(i));
            f.tag_ref("stable_id", MvtValueRef::String("stable"))
                .unwrap();
            layer = f.end();
        }
        tile = layer.end();
        let mvt = tile.encode();
        let mlt = transcode_generated_mvt(&mvt).unwrap();
        assert!(!mlt.is_empty());
        eprintln!("512 point fixture: MVT={} B MLT={} B", mvt.len(), mlt.len());
    }

    #[test]
    fn bounded_invalid_and_empty() {
        assert_eq!(transcode_generated_mvt(&[]).unwrap(), Vec::<u8>::new());
        assert!(transcode_generated_mvt(&[0xff; 8]).is_err());
        assert!(transcode_generated_mvt(&vec![0; MAX_TILE_BYTES + 1]).is_err());
    }
}
