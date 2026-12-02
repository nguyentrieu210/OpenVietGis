//! Direct MLT codec for revision-pinned, clipped Project Store geometry.
//! This path never serializes or reparses an MVT tile.
use crate::Result;
use mlt_core::{
    encoder::{EncoderConfig, Network, Profile, Tessellation},
    geo_types::Geometry,
    PropKind, PropValue, TileLayer,
};
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_TILE_BYTES: usize = 4 * 1024 * 1024;
const MAX_FEATURES: usize = 512;
const EXTENT: u32 = 4096;

/// Receives the canonical Project Store render records, not arbitrary external
/// tiles or source URLs. Stable feature IDs remain string properties.
pub fn encode_local_records(
    records: impl IntoIterator<Item = (String, Geometry<i32>)>,
    cancel: &AtomicBool,
) -> Result<Vec<u8>> {
    let mut builder = TileLayer::builder("local", EXTENT).map_err(|_| "MLT_SCHEMA")?;
    let key = builder.add_property("stable_id", PropKind::Str).map_err(|_| "MLT_SCHEMA")?;
    let mut count = 0;
    for (id, geometry) in records {
        if cancel.load(Ordering::Acquire) { return Err("CANCELLED"); }
        count += 1;
        if count > MAX_FEATURES || id.len() != 36 || !id.bytes().all(|b|b.is_ascii_hexdigit()||b==b'-') {
            return Err("MLT_FEATURE_LIMIT");
        }
        let mut feature = builder.feature(geometry);
        feature.property(key, PropValue::Str(Some(id.into()))).map_err(|_| "MLT_PROPERTY")?;
        feature.finish().map_err(|_| "MLT_FEATURE")?;
    }
    if cancel.load(Ordering::Acquire) { return Err("CANCELLED"); }
    if count == 0 { return Ok(Vec::new()); }
    let cfg = EncoderConfig::from_profile(Profile::Web(Network::Cellular4G))
        .with_spatial_morton_sort(false)
        .with_spatial_hilbert_sort(false)
        .with_id_sort(false)
        .with_tessellation(Tessellation::Off);
    let layer = builder.finish();
    let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(||layer.encode(cfg)))
        .map_err(|_|"MLT_ENCODE")?
        .map_err(|_|"MLT_ENCODE")?;
    if out.len() > MAX_TILE_BYTES { return Err("MLT_OUTPUT_LIMIT"); }
    if cancel.load(Ordering::Acquire) { return Err("CANCELLED"); }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mlt_core::{geo_types::{Coord, LineString, Point, Polygon}, Decoder, Parser};

    fn id(n:u64)->String { format!("00000000-0000-0000-0000-{n:012x}") }
    fn decode(bytes:&[u8])->Vec<TileLayer>{
        let mut parser=Parser::with_max_size(32*1024*1024);
        let mut decoder=Decoder::with_max_size(32*1024*1024);
        parser.parse_layers(bytes).unwrap().into_iter()
            .map(|l|l.into_tile(&mut decoder).unwrap().unwrap()).collect()
    }
    #[test]
    fn mixed_geometry_and_stable_ids_roundtrip(){
        let shell=LineString::from(vec![(100,100),(900,100),(900,900),(100,900),(100,100)]);
        let hole=LineString::from(vec![(200,200),(200,400),(400,400),(400,200),(200,200)]);
        let records=vec![
            (id(1),Geometry::Point(Point::new(20,30))),
            (id(2),Geometry::LineString(LineString(vec![Coord{x:1,y:2},Coord{x:3,y:4}]))),
            (id(3),Geometry::Polygon(Polygon::new(shell,vec![hole]))),
        ];
        let out=encode_local_records(records.clone(),&AtomicBool::new(false)).unwrap();
        let decoded=decode(&out);
        assert_eq!(decoded.len(),1);
        let layer=&decoded[0];
        assert_eq!(layer.extent().get(),EXTENT);
        assert_eq!(layer.property_names(), &["stable_id"]);
        assert_eq!(layer.features().len(),records.len());
        for feature in layer.features(){
            let [PropValue::Str(Some(id))]=feature.properties() else{panic!("missing stable id")};
            let original=records.iter().find(|v|v.0.as_str()==id.as_str()).unwrap();
            assert_eq!(feature.geometry(),&original.1);
        }
    }
    #[test]
    fn empty_cancelled_and_bounded(){
        assert!(encode_local_records([], &AtomicBool::new(false)).unwrap().is_empty());
        assert_eq!(encode_local_records([], &AtomicBool::new(true)),Err("CANCELLED"));
        assert_eq!(encode_local_records((0..513).map(|i|(id(i),Geometry::Point(Point::new(0,0)))),&AtomicBool::new(false)),Err("MLT_FEATURE_LIMIT"));
    }
}
