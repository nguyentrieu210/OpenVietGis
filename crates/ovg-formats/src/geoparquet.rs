//! GeoParquet 1.x with WKB geometry through the Apache `parquet` crate (Apache-2.0),
//! row API only (no Arrow). Row counts, footer sizes and every page header are checked
//! before any page is decoded.
use crate::{Dataset, Error, Feature, Geometry, Kind};
use bytes::Bytes;
use parquet::basic::{Compression, LogicalType, Repetition, Type as Physical};
use parquet::data_type::{BoolType, ByteArray, ByteArrayType, DoubleType, Int64Type};
use parquet::file::metadata::{KeyValue, ParquetMetaData};
use parquet::file::properties::WriterProperties;
use parquet::file::reader::{FileReader, SerializedFileReader};
use parquet::file::writer::SerializedFileWriter;
use parquet::record::Field;
use parquet::schema::types::Type;
use serde_json::{json, Map, Value};
use std::sync::Arc;

const INVALID: Error = Error::invalid("INVALID_PARQUET", "File is not a readable Parquet dataset.");
const TOO_LARGE: Error = Error::limit(
    "FILE_TOO_LARGE",
    "Parquet data expands beyond the size limit.",
);
const DEPTH: u8 = 16;
const I32: u8 = 5;
const STRUCT: u8 = 12;

/// Thrift compact cursor over Parquet page headers. A field the `parquet` crate decodes by
/// id is accepted only with its declared wire type, and the few encodings `parquet` skips
/// differently are refused, so a header either parses here as `parquet` reads it or not at all.
struct Thrift<'a> {
    b: &'a [u8],
    i: usize,
}
impl Thrift<'_> {
    fn byte(&mut self) -> Option<u8> {
        let v = *self.b.get(self.i)?;
        self.i += 1;
        Some(v)
    }
    fn skip_bytes(&mut self, n: usize) -> Option<()> {
        self.i = self.i.checked_add(n).filter(|end| *end <= self.b.len())?;
        Some(())
    }
    fn varint(&mut self) -> Option<u64> {
        let mut v = 0;
        for shift in (0..64).step_by(7) {
            let b = self.byte()?;
            v |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }
    fn i32(&mut self) -> Option<i32> {
        let v = self.varint()?;
        Some(((v >> 1) as i64 ^ -((v & 1) as i64)) as i32)
    }
    /// Every field of a struct through its stop byte. `known` consumes a field `parquet`
    /// decodes by id and returns `Some(false)` for one it skips by wire type.
    fn walk(
        &mut self,
        depth: u8,
        mut known: impl FnMut(&mut Self, i16, u8) -> Option<bool>,
    ) -> Option<()> {
        let depth = depth.checked_sub(1)?;
        let mut last = 0i16;
        loop {
            let head = self.byte()?;
            let kind = head & 0x0f;
            if kind == 0 {
                return Some(());
            }
            let id = match head >> 4 {
                0 => self.i32()? as i16,
                delta => last.checked_add(i16::from(delta))?,
            };
            if !known(self, id, kind)? {
                self.skip(kind, depth)?;
            }
            last = id;
        }
    }
    fn skip(&mut self, kind: u8, depth: u8) -> Option<()> {
        // Collection elements: `parquet` reads booleans there without consuming a byte.
        let element = |k: u8| (3..=13).contains(&k).then_some(k);
        match kind {
            1 | 2 => {}
            3 => self.skip_bytes(1)?,
            4..=6 => {
                self.varint()?;
            }
            7 => self.skip_bytes(8)?,
            8 => {
                let n = usize::try_from(self.varint()?).ok()?;
                self.skip_bytes(n)?;
            }
            9 | 10 => {
                let head = self.byte()?;
                if head != 0 {
                    let kind = element(head & 0x0f)?;
                    let n = match head >> 4 {
                        15 => i32::try_from(self.varint()?).ok()?,
                        n => i32::from(n),
                    };
                    for _ in 0..n {
                        self.skip(kind, depth.checked_sub(1)?)?;
                    }
                }
            }
            11 => {
                let n = i32::try_from(self.varint()?).ok()?;
                if n > 0 {
                    let kv = self.byte()?;
                    let (k, v) = (element(kv >> 4)?, element(kv & 0x0f)?);
                    for _ in 0..n {
                        self.skip(k, depth.checked_sub(1)?)?;
                        self.skip(v, depth.checked_sub(1)?)?;
                    }
                }
            }
            12 => self.walk(depth, |_, _, _| Some(false))?,
            13 => self.skip_bytes(16)?,
            _ => return None,
        }
        Some(())
    }
}

/// A field of a nested page header: ids `1..=ints` are `i32` and `flag` is a boolean.
fn nested(t: &mut Thrift<'_>, id: i16, kind: u8, ints: i16, flag: i16) -> Option<bool> {
    if (1..=ints).contains(&id) {
        (kind == I32).then_some(())?;
        t.i32()?;
        Some(true)
    } else if id == flag {
        matches!(kind, 1 | 2).then_some(true)
    } else {
        Some(false)
    }
}

/// `(header bytes, uncompressed page bytes, stored page bytes, dictionary entries)` of the
/// page header at the start of `b`, read as `PageHeader::read_thrift_without_stats` does.
fn page_header(b: &[u8]) -> Option<(usize, i32, i32, i32)> {
    let mut t = Thrift { b, i: 0 };
    let (mut size, mut stored, mut entries) = (None, None, 0);
    t.walk(DEPTH, |t, id, kind| {
        match (id, kind) {
            (1 | 4, I32) => {
                t.i32()?;
            }
            (2, I32) => size = Some(t.i32()?),
            (3, I32) => stored = Some(t.i32()?),
            // Data page v1 (statistics skipped), index, dictionary and data page v2 headers.
            (5, STRUCT) => t.walk(DEPTH - 1, |t, id, kind| nested(t, id, kind, 4, 0))?,
            (6, STRUCT) => t.walk(DEPTH - 1, |_, _, _| Some(false))?,
            (7, STRUCT) => t.walk(DEPTH - 1, |t, id, kind| {
                if (id, kind) == (1, I32) {
                    entries = t.i32()?;
                    return Some(true);
                }
                nested(t, id, kind, 2, 3)
            })?,
            (8, STRUCT) => t.walk(DEPTH - 1, |t, id, kind| nested(t, id, kind, 6, 7))?,
            (1..=8, _) => return None,
            _ => return Some(false),
        }
        Some(true)
    })?;
    Some((t.i, size?, stored?, entries))
}

/// Walk every page of every column chunk as `parquet` will and charge what each header
/// makes it allocate: the decompressed page and the decoded dictionary.
fn check_pages(bytes: &[u8], meta: &ParquetMetaData, budget: usize) -> Result<(), Error> {
    let mut left = budget;
    for column in meta.row_groups().iter().flat_map(|g| g.columns()) {
        // These decoders grow their output past the declared page size.
        if matches!(
            column.compression(),
            Compression::GZIP(_) | Compression::LZ4
        ) {
            return Err(Error::invalid(
                "UNSUPPORTED_COMPRESSION",
                "GZIP and LZ4 Parquet pages cannot be size-checked; re-save with Snappy or Zstandard.",
            ));
        }
        let (start, len) = column.byte_range();
        let mut chunk = usize::try_from(start)
            .ok()
            .zip(usize::try_from(len).ok())
            .and_then(|(s, l)| bytes.get(s..s.checked_add(l)?))
            .ok_or(INVALID)?;
        while !chunk.is_empty() {
            let (head, size, stored, entries) = page_header(chunk).ok_or(INVALID)?;
            let (size, stored, entries) = (
                usize::try_from(size).map_err(|_| INVALID)?,
                usize::try_from(stored).map_err(|_| INVALID)?,
                usize::try_from(entries).map_err(|_| INVALID)?,
            );
            left = entries
                .checked_mul(std::mem::size_of::<ByteArray>())
                .and_then(|d| d.checked_add(size))
                .and_then(|cost| left.checked_sub(cost))
                .ok_or(TOO_LARGE)?;
            chunk = head
                .checked_add(stored)
                .and_then(|next| chunk.get(next..))
                .ok_or(INVALID)?;
        }
    }
    Ok(())
}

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

/// `budget`: bytes the page headers may make the decoder allocate.
pub(crate) fn read(bytes: &[u8], budget: usize) -> Result<Dataset, Error> {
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
    if size
        .and_then(|s| usize::try_from(s).ok())
        .is_none_or(|s| s > budget)
    {
        return Err(TOO_LARGE);
    }
    // The footer sizes above are self-declared; parquet allocates from each page header.
    check_pages(bytes, meta, budget)?;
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
    for (index, row) in reader.get_row_iter(None).map_err(|_| INVALID)?.enumerate() {
        let row = row.map_err(|_| INVALID)?;
        // A null cell is an empty geometry; anything else must decode as WKB.
        let mut geometry = Err(crate::BAD_GEOMETRY.at(index));
        let mut properties = Map::new();
        for (name, field) in row.get_column_iter() {
            match field {
                Field::Null if *name == column => geometry = Ok(None),
                Field::Bytes(b) if *name == column => {
                    geometry = Geometry::from_wkb(b.data())
                        .map(Some)
                        .ok_or(crate::BAD_GEOMETRY.at(index));
                }
                _ if *name == column => {}
                other => {
                    properties.insert(name.clone(), other.to_json_value());
                }
            }
        }
        match geometry? {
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
        assert_eq!(read(&stripped, 1 << 20).unwrap_err().code, "NOT_GEOPARQUET");
        f[0].properties.insert("geometry".into(), json!("x"));
        let back = read(&write(&f).unwrap(), 1 << 20).unwrap();
        assert_eq!(back.features[0].properties["geometry"], "x");
    }

    #[test]
    fn page_headers_bound_what_the_decoder_allocates() {
        let line = Geometry::LineString((0..10).map(|i| [f64::from(i), 1.0]).collect());
        let mut bytes = write(&[Feature {
            geometry: line,
            properties: Map::new(),
        }])
        .unwrap();
        assert!(read(&bytes, 4096).is_ok());
        assert_eq!(read(&bytes, 16).unwrap_err().code, "FILE_TOO_LARGE");
        // The first page header (field 1 type, field 2 uncompressed size) now claims 8000
        // bytes while the footer still declares the real sizes.
        let start = SerializedFileReader::new(Bytes::copy_from_slice(&bytes))
            .unwrap()
            .metadata()
            .row_group(0)
            .column(0)
            .byte_range()
            .0 as usize;
        let at = start + 3;
        assert_eq!(
            (
                bytes[start],
                bytes[start + 2],
                bytes[at] >> 7,
                bytes[at + 1] >> 7
            ),
            (0x15, 0x15, 1, 0)
        );
        bytes[at..at + 2].copy_from_slice(&[0x80, 0x7d]);
        assert_eq!(read(&bytes, 4096).unwrap_err().code, "FILE_TOO_LARGE");
        // Garbage where a page header should be is refused before parquet reads it.
        bytes[start] = 0xff;
        assert_eq!(read(&bytes, 4096).unwrap_err().code, "INVALID_PARQUET");
    }
}
