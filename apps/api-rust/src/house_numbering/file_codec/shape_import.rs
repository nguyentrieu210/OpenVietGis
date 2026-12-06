//! Read one evidence row per live DBF record, paired with its original SHP position.
use super::export::Output;
use crate::transfers::{
    codec::{decode_text, normalize_encoding},
    shapefile::{next_record, shape_header, unpack_with_limits, RawTable},
};
use ovg_core::timestamp::CalendarDate;
use ovg_core::AppError;
use serde_json::{json, Map, Value};

fn invalid() -> AppError {
    AppError::validation("IMPORT_SHP", "Invalid or mismatched Shapefile components")
}
fn encoding_error() -> AppError {
    AppError::validation("IMPORT_ENCODING", "Unsupported Shapefile text encoding")
}

fn integer_at(data: &[u8], pos: usize) -> Option<usize> {
    usize::try_from(i32::from_le_bytes(data.get(pos..pos + 4)?.try_into().ok()?)).ok()
}

// Lines, polygons, multipoints and multipatches supply attributes only for this
// workflow. Validate their declared record layout without materializing vertices.
fn check_array_shape(data: &[u8], kind: usize) -> Option<()> {
    let multi_point = matches!(kind, 8 | 18 | 28);
    let (points, xy_start) = if multi_point {
        (integer_at(data, 36)?, 40usize)
    } else {
        let parts = integer_at(data, 36)?;
        let points = integer_at(data, 40)?;
        let part_end = 44usize.checked_add(parts.checked_mul(4)?)?;
        let indices = data.get(44..part_end)?;
        let mut last = None;
        for entry in indices.chunks_exact(4) {
            let start = u32::from_le_bytes(entry.try_into().ok()?) as usize;
            if start >= points || last.map_or(start != 0, |end| start <= end) {
                return None;
            }
            last = Some(start);
        }
        let start = if kind == 31 {
            part_end.checked_add(parts.checked_mul(4)?)?
        } else {
            part_end
        };
        (points, start)
    };
    let xy_end = xy_start.checked_add(points.checked_mul(16)?)?;
    let ordinate_block = 16usize.checked_add(points.checked_mul(8)?)?;
    let has_z = matches!(kind, 13 | 15 | 18 | 31);
    let required = if has_z {
        xy_end.checked_add(ordinate_block)?
    } else {
        xy_end
    };
    let with_measures = has_z || matches!(kind, 23 | 25 | 28);
    (data.len() == required
        || (with_measures && Some(data.len()) == required.checked_add(ordinate_block)))
    .then_some(())
}

fn shape_attributes(
    data: &[u8],
    family: i32,
    row: &mut Map<String, Value>,
) -> Result<(), AppError> {
    let kind = integer_at(data, 0).ok_or_else(invalid)?;
    if kind != 0 && kind != family as usize {
        return Err(invalid());
    }
    match kind {
        0 if data.len() == 4 => {}
        1 | 11 | 21 => {
            let length_ok = match kind {
                1 => data.len() == 20,
                11 => matches!(data.len(), 28 | 36),
                _ => matches!(data.len(), 20 | 28),
            };
            if !length_ok {
                return Err(invalid());
            }
            for (key, coord) in ["_x", "_y"].into_iter().zip(data[4..20].chunks_exact(8)) {
                let value = f64::from_le_bytes(coord.try_into().map_err(|_| invalid())?);
                if !value.is_finite() {
                    return Err(invalid());
                }
                row.insert(key.into(), json!(value));
            }
        }
        3 | 5 | 8 | 13 | 15 | 18 | 23 | 25 | 28 | 31 => {
            check_array_shape(data, kind).ok_or_else(invalid)?
        }
        _ => return Err(invalid()),
    }
    row.insert("_shape_type".into(), json!(kind));
    Ok(())
}

fn attribute(bytes: &[u8], kind: u8, scale: u8, enc: &str) -> Result<Value, AppError> {
    match kind {
        b'L' => Ok(match bytes {
            b"T" | b"t" | b"Y" | b"y" | b"1" => Value::Bool(true),
            b"F" | b"f" | b"N" | b"n" | b"0" => Value::Bool(false),
            _ => Value::Null,
        }),
        b'D' => {
            if bytes.iter().all(|b| matches!(b, 0 | b' ' | b'0')) {
                return Ok(Value::Null);
            }
            let raw = std::str::from_utf8(bytes).map_err(|_| encoding_error())?;
            Ok(json!(CalendarDate::parse_from_str(raw, "%Y%m%d")
                .map(|d| d.to_string())
                .unwrap_or_else(|_| raw.into())))
        }
        b'N' | b'F' => {
            let prefix = bytes.split(|b| *b == 0).next().unwrap_or_default();
            let text = std::str::from_utf8(prefix)
                .unwrap_or("")
                .trim_matches('*')
                .trim();
            if scale == 0 {
                if let Ok(n) = text.parse::<i64>() {
                    return Ok(json!(n));
                }
                if let Ok(n) = text.parse::<u64>() {
                    return Ok(json!(n));
                }
                // Preserve integral identifiers wider than JSON's native integer range.
                let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
                if !digits.is_empty() && digits.bytes().all(|c| c.is_ascii_digit()) {
                    let magnitude = digits.trim_start_matches('0');
                    return Ok(json!(format!(
                        "{}{}",
                        if text.starts_with('-') { "-" } else { "" },
                        magnitude
                    )));
                }
            }
            let Ok(n) = text.parse::<f64>() else {
                return Ok(Value::Null);
            };
            if !n.is_finite() {
                return Err(invalid());
            }
            Ok(if scale == 0 && n.trunc() == 0.0 {
                json!(0)
            } else if scale == 0 {
                json!(format!("{:.0}", n.trunc()))
            } else {
                json!(n)
            })
        }
        _ => {
            let end = bytes
                .iter()
                .rposition(|b| !matches!(b, b' ' | 0))
                .map_or(0, |i| i + 1);
            decode_text(&bytes[..end], enc)
                .map(Value::String)
                .ok_or_else(encoding_error)
        }
    }
}

pub(super) fn decode(data: &[u8], limit: usize) -> Result<Vec<u8>, AppError> {
    let groups = unpack_with_limits(data, 1024, 64 * 1024 * 1024).map_err(|error| {
        let code = if error.code.starts_with("ARCHIVE_") {
            "IMPORT_ARCHIVE"
        } else {
            "IMPORT_SHP"
        };
        AppError::validation(code, error.message)
    })?;
    let mut layers = groups
        .into_values()
        .filter(|parts| parts.contains_key("shp"));
    let parts = layers.next().ok_or_else(invalid)?;
    if layers.next().is_some() || !parts.contains_key("dbf") {
        return Err(invalid());
    }
    let shp = &parts["shp"];
    let dbf = &parts["dbf"];
    let encoding = parts
        .get("cpg")
        .map(|bytes| {
            let raw = std::str::from_utf8(bytes)
                .map_err(|_| encoding_error())?
                .trim_start_matches('\u{feff}')
                .trim();
            if raw == "65001" {
                Ok("utf-8")
            } else {
                normalize_encoding(raw).ok_or_else(encoding_error)
            }
        })
        .transpose()?;
    let enc = encoding.unwrap_or("utf-8");
    let table = RawTable::open(dbf, enc).ok_or_else(invalid)?;
    let family = shape_header(shp)
        .filter(|k| {
            matches!(
                k,
                0 | 1 | 3 | 5 | 8 | 11 | 13 | 15 | 18 | 21 | 23 | 25 | 28 | 31
            )
        })
        .ok_or_else(invalid)?;
    let shx = parts.get("shx").map(Vec::as_slice);
    if shx
        .is_some_and(|idx| shape_header(idx) != Some(family) || idx.len() - 100 != table.count * 8)
    {
        return Err(invalid());
    }
    let mut offset = 100;
    let mut numbers = Vec::new();
    let mut out = Output::new(limit);
    out.append(br#"{"rows":["#)?;
    for (index, record) in table.records(dbf).enumerate() {
        let shape = next_record(shp, shx, index, &mut offset).ok_or_else(invalid)?;
        let mut row = Map::new();
        shape_attributes(shape, family, &mut row)?;
        if record[0] == b'*' {
            continue;
        }
        if record[0] != b' ' {
            return Err(invalid());
        }
        if numbers.len() == 50_000 {
            return Err(AppError::validation(
                "IMPORT_ROW_LIMIT",
                "too many import rows",
            ));
        }
        let mut fields = Map::new();
        for col in &table.columns {
            fields.insert(
                col.name.clone(),
                attribute(&record[col.span.clone()], col.kind, col.scale, enc)?,
            );
        }
        fields.append(&mut row);
        if !numbers.is_empty() {
            out.append(b",")?;
        }
        out.json(fields)?;
        // The spatial Workbench presents the one-based feature ordinal (row - 1).
        numbers.push(index + 2);
    }
    if offset != shp.len() {
        return Err(invalid());
    }
    out.append(br#"],"encoding":"#)?;
    out.json(encoding)?;
    out.append(br#","row_numbers":"#)?;
    out.json(numbers)?;
    out.append(b"}")?;
    Ok(out.bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GDAL_SURVEY: &[u8] = include_bytes!("fixtures/ogr-survey.zip");

    #[test]
    fn reads_gdal_point_z_and_null_geometry_without_normalizing_dbf_fields() {
        let decoded = decode(GDAL_SURVEY, 4096).unwrap();
        let result: Value = serde_json::from_slice(&decoded).unwrap();
        assert_eq!(
            result,
            json!({"encoding":"utf-8","row_numbers":[2,3],"rows":[
                {"_shape_type":11,"_x":106.65,"_y":10.75,"OVG_FID":"0017","Xa":"Đông","So":12,"Ty_le":2.75,"Duyet":true},
                {"_shape_type":0,"OVG_FID":"0019","Xa":"Phú","So":null,"Ty_le":0.25,"Duyet":false}
            ]})
        );
        assert!(matches!(
            decode(GDAL_SURVEY, 64),
            Err(AppError::Validation {
                code: "REPORT_SIZE_EXCEEDED",
                ..
            })
        ));
    }

    #[test]
    fn rejects_record_length_and_family_disagreement() {
        let mut cells = Map::new();
        assert!(shape_attributes(&1i32.to_le_bytes(), 1, &mut cells).is_err());
        let mut invalid_point = vec![0u8; 20];
        invalid_point[..4].copy_from_slice(&1i32.to_le_bytes());
        assert!(shape_attributes(&invalid_point, 11, &mut cells).is_err());
        invalid_point[4..12].copy_from_slice(&f64::NAN.to_le_bytes());
        assert!(shape_attributes(&invalid_point, 1, &mut cells).is_err());
        let mut line = vec![0; 44];
        line[..4].copy_from_slice(&3i32.to_le_bytes());
        line[36..40].copy_from_slice(&i32::MAX.to_le_bytes());
        assert!(shape_attributes(&line, 3, &mut cells).is_err());
    }
}
