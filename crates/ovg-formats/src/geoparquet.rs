//! GeoParquet 1.x with WKB geometry through the Apache `parquet` crate (Apache-2.0),
//! row API only (no Arrow). Size and row counts are checked from the footer first.
use crate::{Dataset, Error, Feature, Geometry, Kind};
use bytes::Bytes;
use parquet::basic::{Compression, LogicalType, Repetition, Type as Physical};
use parquet::data_type::{BoolType, ByteArray, ByteArrayType, DoubleType, Int64Type};
use parquet::file::metadata::KeyValue;
use parquet::file::properties::WriterProperties;
use parquet::file::reader::{FileReader, SerializedFileReader};
use parquet::file::writer::SerializedFileWriter;
use parquet::record::Field;
use parquet::schema::types::Type;
use serde_json::{json, Map, Value};
use std::sync::Arc;

const INVALID: Error = Error::invalid("INVALID_PARQUET", "File is not a readable Parquet dataset.");
/// Uncompressed row-group budget, so a small file cannot claim gigabytes of pages.
const MAX_UNCOMPRESSED: i64 = 1024 * 1024 * 1024;

fn epsg(crs: Option<&Value>) -> Option<i32> {
    let Some(crs) = crs else {
        return Some(4326); // absent means OGC:CRS84
    };
    let id = &crs["id"];
    let code = id["code"]
        .as_i64()
        .or_else(|| id["code"].as_str().and_then(|s| s.parse().ok()));
    match id["authority"].as_str()? {
        a if a.eq_ignore_ascii_case("EPSG") => code.and_then(|c| i32::try_from(c).ok()),
        a if a.eq_ignore_ascii_case("OGC") && id["code"] == "CRS84" => Some(4326),
        _ => None,
    }
}

pub(crate) fn read(bytes: &[u8]) -> Result<Dataset, Error> {
    let reader = SerializedFileReader::new(Bytes::copy_from_slice(bytes)).map_err(|_| INVALID)?;
    let meta = reader.metadata();
    let file = meta.file_metadata();
    if !(0..=crate::MAX_FEATURES as i64).contains(&file.num_rows()) {
        return Err(crate::TOO_MANY);
    }
    let size = meta
        .row_groups()
        .iter()
        .try_fold(0i64, |a, g| a.checked_add(g.total_byte_size()));
    if size.is_none_or(|s| !(0..=MAX_UNCOMPRESSED).contains(&s)) {
        return Err(Error::limit(
            "FILE_TOO_LARGE",
            "Parquet data expands beyond the size limit.",
        ));
    }
    let geo: Value = file
        .key_value_metadata()
        .and_then(|kv| kv.iter().find(|k| k.key == "geo"))
        .and_then(|k| k.value.as_deref())
        .and_then(|v| serde_json::from_str(v).ok())
        .ok_or(Error::invalid(
            "NOT_GEOPARQUET",
            "Parquet file has no GeoParquet metadata.",
        ))?;
    let column = geo["primary_column"].as_str().ok_or(INVALID)?.to_owned();
    let spec = geo["columns"].get(&column).ok_or(INVALID)?;
    if !spec["encoding"]
        .as_str()
        .is_some_and(|e| e.eq_ignore_ascii_case("WKB"))
    {
        return Err(Error::invalid(
            "UNSUPPORTED_ENCODING",
            "Only WKB GeoParquet geometry is supported.",
        ));
    }
    let mut out = Dataset {
        epsg: epsg(spec.get("crs")),
        ..Dataset::default()
    };
    for row in reader.get_row_iter(None).map_err(|_| INVALID)? {
        let row = row.map_err(|_| INVALID)?;
        let mut geometry = None;
        let mut properties = Map::new();
        for (name, field) in row.get_column_iter() {
            match field {
                Field::Bytes(b) if *name == column => geometry = Geometry::from_wkb(b.data()),
                _ if *name == column => {}
                other => {
                    properties.insert(name.clone(), other.to_json_value());
                }
            }
        }
        match geometry {
            Some(geometry) => out.push(Feature {
                geometry,
                properties,
            })?,
            None => out.skipped += 1,
        }
    }
    Ok(out)
}

fn column(
    name: &str,
    physical: Physical,
    repetition: Repetition,
    logical: Option<LogicalType>,
) -> parquet::errors::Result<Arc<Type>> {
    Type::primitive_type_builder(name, physical)
        .with_repetition(repetition)
        .with_logical_type(logical)
        .build()
        .map(Arc::new)
}

pub(crate) fn write(features: &[Feature]) -> Result<Vec<u8>, Error> {
    let failed = Error::invalid("WRITE_FAILED", "GeoParquet could not be written.");
    let columns = crate::columns(features);
    let mut geometry = "geometry".to_owned();
    while columns.iter().any(|(n, _)| *n == geometry) {
        geometry.push('_');
    }
    let mut kinds: Vec<&str> = features.iter().map(|f| f.geometry.kind()).collect();
    kinds.sort_unstable();
    kinds.dedup();
    let bbox = features
        .iter()
        .flat_map(|f| {
            f.geometry
                .paths()
                .into_iter()
                .flatten()
                .copied()
                .collect::<Vec<_>>()
        })
        .fold(
            [
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ],
            |b, p| {
                [
                    b[0].min(p[0]),
                    b[1].min(p[1]),
                    b[2].max(p[0]),
                    b[3].max(p[1]),
                ]
            },
        );
    let mut spec = json!({"encoding":"WKB","geometry_types":kinds});
    if bbox[0].is_finite() {
        spec["bbox"] = json!(bbox);
    }
    let geo = json!({"version":"1.1.0","primary_column":geometry,"columns":{&geometry: spec}});
    let build = || -> parquet::errors::Result<Vec<u8>> {
        let mut fields = vec![column(
            &geometry,
            Physical::BYTE_ARRAY,
            Repetition::REQUIRED,
            None,
        )?];
        for (n, k) in &columns {
            fields.push(match k {
                Kind::Bool => column(n, Physical::BOOLEAN, Repetition::OPTIONAL, None)?,
                Kind::Int => column(n, Physical::INT64, Repetition::OPTIONAL, None)?,
                Kind::Num => column(n, Physical::DOUBLE, Repetition::OPTIONAL, None)?,
                Kind::Text => column(
                    n,
                    Physical::BYTE_ARRAY,
                    Repetition::OPTIONAL,
                    Some(LogicalType::String),
                )?,
            });
        }
        let schema = Arc::new(
            Type::group_type_builder("schema")
                .with_fields(fields)
                .build()?,
        );
        let props = WriterProperties::builder()
            .set_compression(Compression::SNAPPY)
            .set_key_value_metadata(Some(vec![KeyValue::new("geo".to_owned(), geo.to_string())]))
            .build();
        let mut buf = Vec::new();
        let mut writer = SerializedFileWriter::new(&mut buf, schema, Arc::new(props))?;
        let mut group = writer.next_row_group()?;
        let wkb: Vec<ByteArray> = features
            .iter()
            .map(|f| f.geometry.to_wkb().into())
            .collect();
        let mut col = group
            .next_column()?
            .ok_or_else(|| parquet::errors::ParquetError::General("schema".into()))?;
        col.typed::<ByteArrayType>().write_batch(&wkb, None, None)?;
        col.close()?;
        for (n, k) in &columns {
            let values: Vec<&Value> = features
                .iter()
                .map(|f| f.properties.get(n).unwrap_or(&Value::Null))
                .collect();
            let defs: Vec<i16> = values.iter().map(|v| i16::from(!v.is_null())).collect();
            let present = values.iter().filter(|v| !v.is_null());
            let mut col = group
                .next_column()?
                .ok_or_else(|| parquet::errors::ParquetError::General("schema".into()))?;
            match k {
                Kind::Bool => {
                    let v: Vec<bool> = present.map(|v| v.as_bool().unwrap_or_default()).collect();
                    col.typed::<BoolType>().write_batch(&v, Some(&defs), None)?
                }
                Kind::Int => {
                    let v: Vec<i64> = present.map(|v| v.as_i64().unwrap_or_default()).collect();
                    col.typed::<Int64Type>()
                        .write_batch(&v, Some(&defs), None)?
                }
                Kind::Num => {
                    let v: Vec<f64> = present.map(|v| v.as_f64().unwrap_or_default()).collect();
                    col.typed::<DoubleType>()
                        .write_batch(&v, Some(&defs), None)?
                }
                Kind::Text => {
                    let v: Vec<ByteArray> = present
                        .map(|v| crate::text(v).into_bytes().into())
                        .collect();
                    col.typed::<ByteArrayType>()
                        .write_batch(&v, Some(&defs), None)?
                }
            };
            col.close()?;
        }
        group.close()?;
        writer.close()?;
        Ok(buf)
    };
    build().map_err(|_| failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geo_metadata_crs_rules() {
        assert_eq!(epsg(None), Some(4326));
        assert_eq!(epsg(Some(&Value::Null)), None);
        assert_eq!(
            epsg(Some(&json!({"id":{"authority":"EPSG","code":5899}}))),
            Some(5899)
        );
        assert_eq!(
            epsg(Some(&json!({"id":{"authority":"OGC","code":"CRS84"}}))),
            Some(4326)
        );
    }

    #[test]
    fn plain_parquet_is_not_geoparquet() {
        let mut f = crate::tests::sample();
        let bytes = write(&f).unwrap();
        // Same file without the geo key-value pair.
        let stripped = {
            // Thrift compact string: length 3, then the key.
            let pos = bytes.windows(4).position(|w| w == b"\x03geo").unwrap() + 1;
            let mut b = bytes.clone();
            b[pos..pos + 3].copy_from_slice(b"oeg");
            b
        };
        assert_eq!(read(&stripped).unwrap_err().code, "NOT_GEOPARQUET");
        f[0].properties.insert("geometry".into(), json!("x"));
        let back = read(&write(&f).unwrap()).unwrap();
        assert_eq!(back.features[0].properties["geometry"], "x");
    }
}
