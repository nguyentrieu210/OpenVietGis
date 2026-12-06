//! FlatGeobuf through the `flatgeobuf` crate (BSD-2-Clause): verified FlatBuffers,
//! bounded header and feature buffers, CRS from the header.
use crate::{Dataset, Error, Feature, Kind};
use flatgeobuf::{
    ColumnType, FallibleStreamingIterator, FgbCrs, FgbReader, FgbWriter, FgbWriterOptions,
    GeometryType,
};
use geozero::{geojson::GeoJson, ColumnValue, FeatureProperties, PropertyProcessor, ToJson};
use serde_json::{json, Map, Value};
use std::io::Cursor;

const INVALID: Error = Error::invalid(
    "INVALID_FLATGEOBUF",
    "File is not a readable FlatGeobuf dataset.",
);

struct Props(Map<String, Value>);
impl PropertyProcessor for Props {
    fn property(&mut self, _: usize, name: &str, v: &ColumnValue) -> geozero::error::Result<bool> {
        let value = match v {
            ColumnValue::Byte(n) => json!(n),
            ColumnValue::UByte(n) => json!(n),
            ColumnValue::Bool(b) => json!(b),
            ColumnValue::Short(n) => json!(n),
            ColumnValue::UShort(n) => json!(n),
            ColumnValue::Int(n) => json!(n),
            ColumnValue::UInt(n) => json!(n),
            ColumnValue::Long(n) => json!(n),
            ColumnValue::ULong(n) => json!(n),
            ColumnValue::Float(n) => json!(f64::from(*n)),
            ColumnValue::Double(n) => json!(n),
            ColumnValue::String(s) | ColumnValue::DateTime(s) => json!(s),
            ColumnValue::Json(s) => serde_json::from_str(s).unwrap_or_else(|_| json!(s)),
            ColumnValue::Binary(b) => {
                json!(b.iter().map(|x| format!("{x:02x}")).collect::<String>())
            }
        };
        self.0.insert(name.to_owned(), value);
        Ok(false)
    }
}

pub(crate) fn read(bytes: &[u8]) -> Result<Dataset, Error> {
    let reader = FgbReader::open(Cursor::new(bytes)).map_err(|_| INVALID)?;
    let header = reader.header();
    let declared = header.features_count();
    if declared > crate::MAX_FEATURES as u64 {
        return Err(crate::TOO_MANY);
    }
    let epsg = header
        .crs()
        .filter(|c| c.org().is_none_or(|o| o.eq_ignore_ascii_case("EPSG")))
        .map(|c| c.code())
        .filter(|c| *c > 0);
    let mut out = Dataset {
        epsg,
        ..Dataset::default()
    };
    let mut features = reader.select_all().map_err(|_| INVALID)?;
    let mut count = 0u64;
    while let Some(f) = features.next().map_err(|_| INVALID)? {
        let index = count as usize;
        count += 1;
        let mut props = Props(Map::new());
        f.process_properties(&mut props).map_err(|_| INVALID)?;
        // A feature without a geometry table is empty; one that does not decode is corrupt.
        if f.geometry().is_none() {
            out.skipped += 1;
            continue;
        }
        let geometry = f
            .to_json()
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| crate::Geometry::from_geojson(&v))
            .ok_or(crate::BAD_GEOMETRY.at(index))?;
        out.push(Feature {
            geometry,
            properties: props.0,
        })?;
    }
    // A cut inside a size prefix ends iteration silently; the header count catches it.
    if declared > 0 && count != declared {
        return Err(INVALID);
    }
    Ok(out)
}

pub(crate) fn write(name: &str, features: &[Feature], epsg: i32) -> Result<Vec<u8>, Error> {
    let failed = Error::invalid("WRITE_FAILED", "FlatGeobuf could not be written.");
    let kinds: std::collections::BTreeSet<&str> =
        features.iter().map(|f| f.geometry.kind()).collect();
    let geometry_type = match kinds.into_iter().collect::<Vec<_>>().as_slice() {
        ["Point"] => GeometryType::Point,
        ["MultiPoint"] => GeometryType::MultiPoint,
        ["LineString"] => GeometryType::LineString,
        ["MultiLineString"] => GeometryType::MultiLineString,
        ["Polygon"] => GeometryType::Polygon,
        ["MultiPolygon"] => GeometryType::MultiPolygon,
        _ => GeometryType::Unknown,
    };
    let options = FgbWriterOptions {
        // Each feature keeps its own type when the layer is mixed.
        detect_type: false,
        promote_to_multi: false,
        crs: FgbCrs {
            code: epsg,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut fgb =
        FgbWriter::create_with_options(name, geometry_type, options).map_err(|_| failed)?;
    let columns = crate::columns(features);
    for (n, k) in &columns {
        let t = match k {
            Kind::Bool => ColumnType::Bool,
            Kind::Int => ColumnType::Long,
            Kind::Num => ColumnType::Double,
            Kind::Text => ColumnType::String,
        };
        fgb.add_column(n, t, |_, c| c.nullable = true);
    }
    for f in features {
        let geometry = f.geometry.to_geojson().to_string();
        fgb.add_feature_geom(GeoJson(&geometry), |w| {
            for (i, (n, k)) in columns.iter().enumerate() {
                let Some(v) = f.properties.get(n).filter(|v| !v.is_null()) else {
                    continue;
                };
                let text;
                let cv = match k {
                    Kind::Bool => ColumnValue::Bool(v.as_bool().unwrap_or_default()),
                    Kind::Int => ColumnValue::Long(v.as_i64().unwrap_or_default()),
                    Kind::Num => ColumnValue::Double(v.as_f64().unwrap_or_default()),
                    Kind::Text => {
                        text = crate::text(v);
                        ColumnValue::String(&text)
                    }
                };
                let _ = w.property(i, n, &cv);
            }
        })
        .map_err(|_| failed)?;
    }
    let mut out = Vec::new();
    fgb.write(&mut out).map_err(|_| failed)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use crate::{Feature, Geometry};
    use serde_json::json;

    #[test]
    fn mixed_layers_keep_each_feature_type() {
        let f = |v| Feature {
            geometry: Geometry::from_geojson(&v).unwrap(),
            properties: json!({"n": 1}).as_object().unwrap().clone(),
        };
        let features = [
            f(json!({"type":"Polygon","coordinates":[[[0,0],[1,0],[1,1],[0,0]]]})),
            f(
                json!({"type":"MultiPolygon","coordinates":[[[[2,0],[3,0],[3,1],[2,0]]],[[[4,0],[5,0],[5,1],[4,0]]]]}),
            ),
            f(json!({"type":"Point","coordinates":[9,9]})),
        ];
        let back = super::read(&super::write("mixed", &features, 3857).unwrap()).unwrap();
        let mut kinds: Vec<_> = back.features.iter().map(|f| f.geometry.kind()).collect();
        kinds.sort_unstable();
        assert_eq!(kinds, ["MultiPolygon", "Point", "Polygon"]);
        assert_eq!(back.epsg, Some(3857));
    }
}
