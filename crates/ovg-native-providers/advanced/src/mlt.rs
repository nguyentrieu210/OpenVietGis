//! Direct MLT codec for clipped, quantized tile records: revision-pinned Project
//! Store reads and the server's authorized PostGIS read.
//! This path never serializes or reparses an MVT tile.
use crate::Result;
use mlt_core::{
    encoder::{EncoderConfig, Network, Profile, Tessellation},
    geo_types::{
        Coord, Geometry, LineString, MultiLineString, MultiPoint, MultiPolygon, Point, Polygon,
    },
    PropKind, PropValue, TileLayer,
};
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_TILE_BYTES: usize = 4 * 1024 * 1024;
const MAX_LOCAL_FEATURES: usize = 512;
const EXTENT: u32 = 4096;

fn grid_coord(c: Coord<f64>) -> Coord<i32> {
    Coord {
        x: c.x.round() as i32,
        y: c.y.round() as i32,
    }
}
fn grid_line(line: &LineString<f64>) -> LineString<i32> {
    LineString(line.0.iter().copied().map(grid_coord).collect())
}
fn grid_ring(line: &LineString<f64>, exterior: bool) -> LineString<i32> {
    let mut ring = grid_line(line);
    let area: i64 = ring
        .0
        .windows(2)
        .map(|w| i64::from(w[0].x) * i64::from(w[1].y) - i64::from(w[1].x) * i64::from(w[0].y))
        .sum();
    if (area > 0) != exterior {
        ring.0.reverse();
    }
    ring
}
fn grid_polygon(p: &Polygon<f64>) -> Polygon<i32> {
    Polygon::new(
        grid_ring(p.exterior(), true),
        p.interiors().iter().map(|h| grid_ring(h, false)).collect(),
    )
}

/// For records already clipped to tile space by their producer (PostGIS
/// `ST_AsMVTGeom`): moves them to the integer grid with the Project Store ring
/// winding, which MapLibre uses to tell holes from exteriors.
pub fn tile_space(geometry: Geometry<f64>) -> Result<Geometry<i32>> {
    Ok(match geometry {
        Geometry::Point(p) => Geometry::Point(Point(grid_coord(p.0))),
        Geometry::MultiPoint(p) => Geometry::MultiPoint(MultiPoint(
            p.0.iter().map(|p| Point(grid_coord(p.0))).collect(),
        )),
        Geometry::LineString(l) => Geometry::LineString(grid_line(&l)),
        Geometry::MultiLineString(l) => {
            Geometry::MultiLineString(MultiLineString(l.0.iter().map(grid_line).collect()))
        }
        Geometry::Polygon(p) => Geometry::Polygon(grid_polygon(&p)),
        Geometry::MultiPolygon(p) => {
            Geometry::MultiPolygon(MultiPolygon(p.0.iter().map(grid_polygon).collect()))
        }
        _ => return Err("UNSUPPORTED_GEOMETRY"),
    })
}

/// Receives the canonical Project Store render records, not arbitrary external
/// tiles or source URLs. Stable feature IDs remain string properties.
pub fn encode_local_records(
    records: impl IntoIterator<Item = (String, Geometry<i32>)>,
    cancel: &AtomicBool,
) -> Result<Vec<u8>> {
    encode_records("local", "stable_id", MAX_LOCAL_FEATURES, records, cancel)
}

/// One bounded layer with a string identity column; record order is preserved.
/// The caller owns authorization, clipping and its own feature budget.
pub fn encode_records(
    layer: &str,
    id_property: &str,
    max_features: usize,
    records: impl IntoIterator<Item = (String, Geometry<i32>)>,
    cancel: &AtomicBool,
) -> Result<Vec<u8>> {
    let mut builder = TileLayer::builder(layer, EXTENT).map_err(|_| "MLT_SCHEMA")?;
    let key = builder
        .add_property(id_property, PropKind::Str)
        .map_err(|_| "MLT_SCHEMA")?;
    let mut count = 0;
    for (id, geometry) in records {
        if cancel.load(Ordering::Acquire) {
            return Err("CANCELLED");
        }
        count += 1;
        // The server's `ck_feature_id` alphabet; local UUIDs are a subset.
        if count > max_features
            || !(1..=128).contains(&id.len())
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err("MLT_FEATURE_LIMIT");
        }
        let mut feature = builder.feature(geometry);
        feature
            .property(key, PropValue::Str(Some(id.into())))
            .map_err(|_| "MLT_PROPERTY")?;
        feature.finish().map_err(|_| "MLT_FEATURE")?;
    }
    if cancel.load(Ordering::Acquire) {
        return Err("CANCELLED");
    }
    if count == 0 {
        return Ok(Vec::new());
    }
    let cfg = EncoderConfig::from_profile(Profile::Web(Network::Cellular4G))
        .with_spatial_morton_sort(false)
        .with_spatial_hilbert_sort(false)
        .with_id_sort(false)
        .with_tessellation(Tessellation::Off);
    let layer = builder.finish();
    let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| layer.encode(cfg)))
        .map_err(|_| "MLT_ENCODE")?
        .map_err(|_| "MLT_ENCODE")?;
    if out.len() > MAX_TILE_BYTES {
        return Err("MLT_OUTPUT_LIMIT");
    }
    if cancel.load(Ordering::Acquire) {
        return Err("CANCELLED");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mlt_core::{
        geo_types::{Coord, LineString, Point, Polygon},
        Decoder, Parser,
    };

    fn id(n: u64) -> String {
        format!("00000000-0000-0000-0000-{n:012x}")
    }
    fn decode(bytes: &[u8]) -> Vec<TileLayer> {
        let mut parser = Parser::with_max_size(32 * 1024 * 1024);
        let mut decoder = Decoder::with_max_size(32 * 1024 * 1024);
        parser
            .parse_layers(bytes)
            .unwrap()
            .into_iter()
            .map(|l| l.into_tile(&mut decoder).unwrap().unwrap())
            .collect()
    }
    #[test]
    fn mixed_geometry_and_stable_ids_roundtrip() {
        let shell = LineString::from(vec![
            (100, 100),
            (900, 100),
            (900, 900),
            (100, 900),
            (100, 100),
        ]);
        let hole = LineString::from(vec![
            (200, 200),
            (200, 400),
            (400, 400),
            (400, 200),
            (200, 200),
        ]);
        let records = vec![
            (id(1), Geometry::Point(Point::new(20, 30))),
            (
                id(2),
                Geometry::LineString(LineString(vec![Coord { x: 1, y: 2 }, Coord { x: 3, y: 4 }])),
            ),
            (id(3), Geometry::Polygon(Polygon::new(shell, vec![hole]))),
        ];
        let out = encode_local_records(records.clone(), &AtomicBool::new(false)).unwrap();
        let decoded = decode(&out);
        assert_eq!(decoded.len(), 1);
        let layer = &decoded[0];
        assert_eq!(layer.extent().get(), EXTENT);
        assert_eq!(layer.property_names(), &["stable_id"]);
        assert_eq!(layer.features().len(), records.len());
        for feature in layer.features() {
            let [PropValue::Str(Some(id))] = feature.properties() else {
                panic!("missing stable id")
            };
            let original = records
                .iter()
                .find(|v| v.0.as_str() == id.as_str())
                .unwrap();
            assert_eq!(feature.geometry(), &original.1);
        }
    }
    #[test]
    fn empty_cancelled_and_bounded() {
        assert!(encode_local_records([], &AtomicBool::new(false))
            .unwrap()
            .is_empty());
        assert_eq!(
            encode_local_records([], &AtomicBool::new(true)),
            Err("CANCELLED")
        );
        assert_eq!(
            encode_local_records(
                (0..513).map(|i| (id(i), Geometry::Point(Point::new(0, 0)))),
                &AtomicBool::new(false)
            ),
            Err("MLT_FEATURE_LIMIT")
        );
    }
}
