use super::{clean_name, crs_definitions, Column, Layer, VectorError};
use bigdecimal::{BigDecimal, RoundingMode};
use chrono::{Datelike, Utc};
use ovg_spatial::{parse_geojson, ValidationLimits};
use serde_json::Value;
use shapefile::{Shape, ShapeWriter};
use std::fs::File;
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::path::Path;
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

impl From<io::Error> for VectorError {
    fn from(error: io::Error) -> Self {
        if error.kind() == io::ErrorKind::FileTooLarge {
            Self::PackageTooLarge
        } else {
            Self::Storage
        }
    }
}
impl From<zip::result::ZipError> for VectorError {
    fn from(error: zip::result::ZipError) -> Self {
        match error {
            zip::result::ZipError::Io(e) => e.into(),
            _ => Self::Storage,
        }
    }
}

// ZIP updates each local header after compressing its member.
struct ArchiveFile {
    file: File,
    position: u64,
}
impl Write for ArchiveFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.position.saturating_add(bytes.len() as u64)
            > crate::field_snapshot::MAX_PACKAGE as u64
        {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let n = self.file.write(bytes)?;
        self.position += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}
impl Seek for ArchiveFile {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        self.position = self.file.seek(from)?;
        Ok(self.position)
    }
}

fn decimal(value: &Value) -> Result<String, VectorError> {
    let raw = match value {
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        _ => return Err(VectorError::InvalidData),
    };
    let number: BigDecimal = raw.parse().map_err(|_| VectorError::InvalidData)?;
    // Bound exponent expansion before rounding a fixed-width DBF field.
    let (_, scale) = number.as_bigint_and_exponent();
    let integer_digits = i128::from(number.digits()) - i128::from(scale);
    let zero = number == BigDecimal::from(0);
    if !zero && integer_digits > 12 {
        return Err(VectorError::DbfOverflow(
            "Decimal exceeds DBF width; export GeoPackage or GeoJSON.",
        ));
    }
    let rounded = if integer_digits < -6 || zero {
        BigDecimal::from(0)
    } else {
        number.with_scale_round(6, RoundingMode::HalfEven)
    };
    let mut fixed = if rounded == BigDecimal::from(0) {
        "0.000000".to_string()
    } else {
        rounded.to_plain_string()
    };
    if raw.starts_with('-') && !fixed.starts_with('-') {
        fixed.insert(0, '-');
    }
    if fixed.len() > 19 {
        return Err(VectorError::DbfOverflow(
            "Decimal exceeds DBF width; export GeoPackage or GeoJSON.",
        ));
    }
    // The reference DBF writer formats the quantized value through binary64.
    let wire = format!(
        "{:.6}",
        fixed.parse::<f64>().map_err(|_| VectorError::InvalidData)?
    );
    if wire.len() > 19 {
        return Err(VectorError::DbfOverflow("Decimal exceeds DBF width."));
    }
    Ok(wire)
}

struct DbfColumn<'a> {
    id: Option<&'a str>,
    name: &'a str,
    kind: u8,
    width: u8,
    scale: u8,
}
impl<'a> DbfColumn<'a> {
    fn from_mapping(mapping: &'a Value) -> Result<Self, VectorError> {
        let c = Column::from_mapping(mapping, "output_name")?;
        let (kind, width, scale) = match c.sql_type {
            "INTEGER" => (b'N', 12, 0),
            "REAL" => (b'N', 19, 6),
            "BOOLEAN" => (b'L', 1, 0),
            "DATETIME" => (b'C', 40, 0),
            "TEXT" => (b'C', 254, 0),
            _ => return Err(VectorError::InvalidData),
        };
        if c.name.is_empty() || c.name.len() > 10 || !c.name.is_ascii() {
            return Err(VectorError::InvalidData);
        }
        Ok(Self {
            id: Some(c.id),
            name: c.name,
            kind,
            width,
            scale,
        })
    }
    fn write_cell(&self, feature: &Value, out: &mut impl Write) -> Result<(), VectorError> {
        let value = match self.id {
            Some(id) => &feature["properties"][id],
            None => &feature["feature_id"],
        };
        let width = usize::from(self.width);
        let mut field = [b' '; 254];
        if value.is_null() {
            if self.kind == b'N' {
                field[..width].fill(b'*');
            }
        } else {
            match self.kind {
                b'N' => {
                    let text = if self.scale == 0 {
                        value.as_i64().ok_or(VectorError::InvalidData)?.to_string()
                    } else {
                        decimal(value)?
                    };
                    let start = width
                        .checked_sub(text.len())
                        .ok_or(VectorError::InvalidData)?;
                    field[start..width].copy_from_slice(text.as_bytes());
                }
                b'L' => {
                    field[0] = if value.as_bool().ok_or(VectorError::InvalidData)? {
                        b'T'
                    } else {
                        b'F'
                    }
                }
                _ => {
                    let s = value.as_str().ok_or(VectorError::InvalidData)?;
                    let text = utf8_prefix(s, width).as_bytes();
                    field[..text.len()].copy_from_slice(text);
                }
            }
        }
        out.write_all(&field[..width])?;
        Ok(())
    }
}

pub(crate) fn utf8_prefix(text: &str, width: usize) -> &str {
    let mut n = text.len().min(width);
    while !text.is_char_boundary(n) {
        n -= 1;
    }
    &text[..n]
}

pub(crate) fn dbf_header<'a>(
    out: &mut impl Write,
    columns: impl ExactSizeIterator<Item = (&'a str, u8, u8, u8)> + Clone,
    count: usize,
) -> io::Result<()> {
    let header_len =
        u16::try_from(33 + 32 * columns.len()).map_err(|_| io::ErrorKind::InvalidInput)?;
    let record_len = u16::try_from(
        1 + columns
            .clone()
            .map(|(_, _, width, _)| usize::from(width))
            .sum::<usize>(),
    )
    .map_err(|_| io::ErrorKind::InvalidInput)?;
    let count = u32::try_from(count).map_err(|_| io::ErrorKind::InvalidInput)?;
    let now = Utc::now();
    let mut header = [0; 32];
    header[..4].copy_from_slice(&[
        3,
        (now.year() - 1900) as u8,
        now.month() as u8,
        now.day() as u8,
    ]);
    header[4..8].copy_from_slice(&count.to_le_bytes());
    header[8..10].copy_from_slice(&header_len.to_le_bytes());
    header[10..12].copy_from_slice(&record_len.to_le_bytes());
    out.write_all(&header)?;
    for (name, kind, width, scale) in columns {
        let mut descriptor = [0; 32];
        if name.len() > 10 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        descriptor[..name.len()].copy_from_slice(name.as_bytes());
        descriptor[11] = kind;
        descriptor[16] = width;
        descriptor[17] = scale;
        out.write_all(&descriptor)?;
    }
    out.write_all(&[0x0d])
}

fn dbf(out: &mut impl Write, layer: &Layer<'_>, mappings: &[Value]) -> Result<(), VectorError> {
    let mut cols = vec![DbfColumn {
        id: None,
        name: "OVG_FID",
        kind: b'C',
        width: 128,
        scale: 0,
    }];
    for m in mappings {
        cols.push(DbfColumn::from_mapping(m)?);
    }
    dbf_header(
        out,
        cols.iter().map(|c| (c.name, c.kind, c.width, c.scale)),
        layer.features.len(),
    )?;
    for f in layer.features {
        layer.check_time()?;
        out.write_all(b" ")?;
        for c in &cols {
            c.write_cell(f, out)?;
        }
    }
    out.write_all(&[0x1a])?;
    Ok(())
}

pub(crate) fn empty_shape_header(type_code: i32) -> [u8; 100] {
    let mut header = [0; 100];
    header[..4].copy_from_slice(&9994i32.to_be_bytes());
    header[24..28].copy_from_slice(&50i32.to_be_bytes());
    header[28..32].copy_from_slice(&1000i32.to_le_bytes());
    header[32..36].copy_from_slice(&type_code.to_le_bytes());
    header
}

impl Layer<'_> {
    pub(crate) fn shapefile(&self, path: &Path, mappings: &[Value]) -> Result<(), VectorError> {
        let type_code: i32 = match self.family {
            "Point" => 1,
            "LineString" => 3,
            "Polygon" => 5,
            _ => return Err(VectorError::InvalidData),
        };
        let (_, _, wkt) = crs_definitions()
            .find(|(code, _, _)| *code == self.srid)
            .ok_or(VectorError::InvalidData)?;
        let shp = path.with_extension("shp");
        let shx = path.with_extension("shx");
        if self.features.is_empty() {
            // A typed, empty layer still has a 100-byte SHP/SHX header.
            let header = empty_shape_header(type_code);
            std::fs::write(&shp, header)?;
            std::fs::write(&shx, header)?;
        } else {
            let mut writer = ShapeWriter::with_shx(
                BufWriter::new(File::create(&shp)?),
                BufWriter::new(File::create(&shx)?),
            );
            let limits = ValidationLimits {
                max_vertices: crate::field_snapshot::MAX_PACKAGE,
                max_rings_per_polygon: crate::field_snapshot::MAX_PACKAGE,
                ..Default::default()
            };
            for f in self.features {
                self.check_time()?;
                if f["geometry"]["type"] != self.family {
                    return Err(VectorError::InvalidData);
                }
                let g =
                    parse_geojson(&f["geometry"], &limits).map_err(|_| VectorError::InvalidData)?;
                let shape = Shape::try_from(g).map_err(|_| VectorError::InvalidData)?;
                match shape {
                    Shape::Point(p) => writer.write_shape(&p),
                    Shape::Polyline(l) => writer.write_shape(&l),
                    Shape::Polygon(p) => writer.write_shape(&p),
                    _ => return Err(VectorError::InvalidData),
                }
                .map_err(|_| VectorError::Storage)?;
            }
            writer.finalize().map_err(|_| VectorError::Storage)?;
        }
        let name = clean_name(self.name);
        let stem = if name.is_empty() {
            "export"
        } else {
            &name[..name.len().min(40)]
        };
        let mut zip = ZipWriter::new(ArchiveFile {
            file: File::create(path)?,
            position: 0,
        });
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (ext, file) in [("shp", shp), ("shx", shx)] {
            zip.start_file(format!("{stem}.{ext}"), opts)?;
            io::copy(&mut File::open(file)?, &mut zip)?;
        }
        zip.start_file(format!("{stem}.dbf"), opts)?;
        dbf(&mut zip, self, mappings)?;
        for (ext, bytes) in [("prj", wkt.as_bytes()), ("cpg", b"UTF-8".as_slice())] {
            zip.start_file(format!("{stem}.{ext}"), opts)?;
            zip.write_all(bytes)?;
        }
        zip.finish()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field_worker::build_transfer_artifact;
    use serde_json::json;
    use sha2::{Digest, Sha256};
    use std::io::{Cursor, Read};

    fn member(archive: &mut zip::ZipArchive<Cursor<Vec<u8>>>, extension: &str) -> Vec<u8> {
        let mut bytes = Vec::new();
        archive
            .by_name(&format!("test.{extension}"))
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    }

    #[test]
    fn dbf_rounds_ties_and_rejects_unrepresentable_decimals() {
        for (input, expected) in [
            ("1.2345675", "1.234568"),
            ("1.2345665", "1.234566"),
            ("-1e-500000", "-0.000000"),
            ("99999999999.25", "99999999999.250000"),
        ] {
            assert_eq!(decimal(&json!(input)).unwrap(), expected);
        }
        for input in ["1e500000", "-100000000000", "999999999999.999999"] {
            assert!(matches!(
                decimal(&json!(input)),
                Err(VectorError::DbfOverflow(_))
            ));
        }
    }

    #[tokio::test]
    async fn shape_index_and_dbf_records_match_legacy_writer() {
        let mappings: Vec<_> = [
            ("label", "text"),
            ("reading", "decimal"),
            ("ok", "boolean"),
            ("height", "integer"),
            ("stamp", "timestamp"),
        ]
        .into_iter()
        .map(|(id, ty)| json!({"field_id":id,"output_name":id,"type":ty}))
        .collect();
        // Digests cover the decompressed records emitted by the E07 Python adapter.
        // Header dates and ZIP metadata vary independently of the GIS data.
        for (family, coordinates, shp, shx, type_code) in [
            (
                "Point",
                json!([2, 3]),
                "7a430ef3ef1744e921f4d7e92a87103b2989a4bf87d6bb24cafb00b2bc1bdae0",
                "924d6a8661d10c30d0824b27e46298560eab6a58f20ae2ad21f7ca3206186e4a",
                1i32,
            ),
            (
                "LineString",
                json!([[0, 0], [2, 3]]),
                "d68b816a4f8217827016c5dc92112a2a7227446b027be448e5afc63dd79be299",
                "72a81202818e1c1170e099729e816a52802f6878d7781722edfb1e2cb87733a8",
                3,
            ),
            (
                "Polygon",
                json!([
                    [[0, 0], [4, 0], [4, 4], [0, 4], [0, 0]],
                    [[1, 1], [1, 3], [3, 3], [3, 1], [1, 1]]
                ]),
                "dbde221d4e66e43e2b8de0021500fcf2459fb6c836dfee7827cf0bc76926c643",
                "e59b2c713e80cc2b1664c37e7b7f321bb746c7f5eb9155d26c7fe892a5d68ecd",
                5,
            ),
        ] {
            let geometry = json!({"type":family,"coordinates":coordinates});
            let features = vec![
                json!({"feature_id":"p1","geometry":geometry,"properties":{"label":format!("{}ệ","a".repeat(253)),"reading":"1.2345665","ok":false,"height":-1,"stamp":"2026-11-30T00:00:00Z"}}),
                json!({"feature_id":"p2","geometry":geometry,"properties":{}}),
            ];
            for rows in [Vec::new(), features] {
                let empty = rows.is_empty();
                let bytes = build_transfer_artifact(
                    "shapefile_zip",
                    "Test",
                    4326,
                    family,
                    mappings.clone(),
                    rows,
                )
                .await
                .unwrap();
                let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
                assert_eq!(archive.len(), 5);
                assert_eq!(member(&mut archive, "cpg"), b"UTF-8");
                assert_eq!(
                    member(&mut archive, "prj"),
                    crs_definitions()
                        .find(|r| r.0 == 4326)
                        .unwrap()
                        .2
                        .as_bytes()
                );
                for (ext, hash) in [("shp", shp), ("shx", shx)] {
                    let buf = member(&mut archive, ext);
                    assert_eq!(buf[32..36], type_code.to_le_bytes());
                    assert_eq!(
                        buf.len(),
                        i32::from_be_bytes(buf[24..28].try_into().unwrap()) as usize * 2
                    );
                    if empty {
                        assert_eq!(buf.len(), 100);
                    } else {
                        assert_eq!(
                            hex::encode(Sha256::digest(&buf[100..])),
                            hash,
                            "{family} {ext}"
                        );
                    }
                }
                let buf = member(&mut archive, "dbf");
                assert_eq!(buf.last(), Some(&0x1a));
                let start = u16::from_le_bytes(buf[8..10].try_into().unwrap()) as usize;
                let count = u32::from_le_bytes(buf[4..8].try_into().unwrap());
                if empty {
                    assert_eq!(count, 0);
                } else {
                    assert_eq!(count, 2);
                    assert_eq!(
                        hex::encode(Sha256::digest(&buf[start..buf.len() - 1])),
                        "ca488c40d53ff5ea6fae98711409dcdee88cc11b844e482aa354f6b91f408bd2"
                    );
                }
            }
        }
    }
}
