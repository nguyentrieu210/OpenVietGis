use super::export::{checked_columns, invalid_record, too_large, Output};
use crate::vector_export::{dbf_header, empty_shape_header, utf8_prefix};
use ovg_core::AppError;
use serde_json::Value;
use shapefile::{Point, ShapeWriter};
use std::{
    collections::HashSet,
    io::{self, Cursor, Write},
};
use zip::{result::ZipError, write::SimpleFileOptions, CompressionMethod, ZipWriter};

const WIDTH: usize = 254;

fn dbf_names(fields: &[&str]) -> Result<Vec<String>, AppError> {
    let mut seen = HashSet::new();
    let mut names = Vec::new();
    for field in fields {
        let upper = field
            .chars()
            .take(10)
            .collect::<String>()
            .to_uppercase()
            .replace(' ', "_");
        let name = utf8_prefix(&upper, 10);
        if name.is_empty() || name.contains('\0') || !seen.insert(name.to_owned()) {
            return Err(AppError::validation(
                "EXPORT_DBF_FIELDS",
                "Shapefile requires distinct DBF names within 10 bytes",
            ));
        }
        names.push(name.to_owned());
    }
    if names.is_empty() {
        return Err(AppError::validation(
            "EXPORT_DBF_FIELDS",
            "Select a visible Shapefile field",
        ));
    }
    Ok(names)
}

fn cell(value: &Value, limit: usize) -> Result<[u8; WIDTH], AppError> {
    let mut repr = Output::new(limit);
    let text = match value {
        Value::String(s) => s,
        Value::Null | Value::Bool(false) => "",
        Value::Number(n) if n.as_f64() == Some(0.0) => "",
        Value::Array(v) if v.is_empty() => "",
        Value::Object(v) if v.is_empty() => "",
        _ => {
            super::csv::representation(&mut repr, value)?;
            std::str::from_utf8(&repr.bytes).map_err(|_| invalid_record())?
        }
    };
    let mut bytes = [b' '; WIDTH];
    let prefix = utf8_prefix(text, WIDTH).as_bytes();
    bytes[..prefix.len()].copy_from_slice(prefix);
    Ok(bytes)
}

fn io_error(e: io::Error) -> AppError {
    if e.kind() == io::ErrorKind::FileTooLarge {
        too_large()
    } else {
        invalid_record()
    }
}
fn zip_error(e: ZipError) -> AppError {
    match e {
        ZipError::Io(e) => io_error(e),
        _ => invalid_record(),
    }
}

pub(super) fn encode(request: &Value, limit: usize) -> Result<Vec<u8>, AppError> {
    let (fields, rows) = checked_columns(request, limit)?;
    let fields: Vec<_> = fields.into_iter().filter(|f| !f.starts_with('_')).collect();
    let names = dbf_names(&fields)?;
    let prj = request["prj"].as_str().ok_or_else(invalid_record)?;
    let mut spatial_rows = Vec::new();
    let (mut shp, mut shx) = (Cursor::new(Vec::new()), Cursor::new(Vec::new()));
    let mut srid = None;
    {
        let mut shapes = ShapeWriter::with_shx(&mut shp, &mut shx);
        for row in rows {
            if row["_native_x"].is_null() || row["_native_y"].is_null() {
                continue;
            }
            let x = row["_native_x"].as_f64().ok_or_else(invalid_record)?;
            let y = row["_native_y"].as_f64().ok_or_else(invalid_record)?;
            let crs = row["_native_crs"].as_i64().filter(|n| *n > 0);
            if crs.is_none() || prj.trim().is_empty() || (srid.is_some() && srid != crs) {
                return Err(AppError::validation(
                    "EXPORT_CRS",
                    "Shapefile points require one known coordinate system",
                ));
            }
            srid = crs;
            shapes
                .write_shape(&Point::new(x, y))
                .map_err(|_| invalid_record())?;
            spatial_rows.push(row);
        }
        shapes.finalize().map_err(|_| invalid_record())?;
    }
    if spatial_rows.is_empty() {
        let empty = empty_shape_header(1);
        shp = Cursor::new(empty.to_vec());
        shx = Cursor::new(empty.to_vec());
    }
    let mut zip = ZipWriter::new_stream(Output::new(limit));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, bytes) in [
        ("house_numbers.shp", shp.into_inner()),
        ("house_numbers.shx", shx.into_inner()),
    ] {
        zip.start_file(name, opts).map_err(zip_error)?;
        zip.write_all(&bytes).map_err(io_error)?;
    }
    zip.start_file("house_numbers.dbf", opts)
        .map_err(zip_error)?;
    dbf_header(
        &mut zip,
        names.iter().map(|s| (s.as_str(), b'C', WIDTH as u8, 0)),
        spatial_rows.len(),
    )
    .map_err(io_error)?;
    for row in spatial_rows {
        zip.write_all(b" ").map_err(io_error)?;
        for field in &fields {
            zip.write_all(&cell(&row[*field], limit)?)
                .map_err(io_error)?;
        }
    }
    zip.write_all(&[0x1a]).map_err(io_error)?;
    for (name, bytes) in [
        ("house_numbers.prj", prj.as_bytes()),
        ("house_numbers.cpg", b"UTF-8"),
    ] {
        zip.start_file(name, opts).map_err(zip_error)?;
        zip.write_all(bytes).map_err(io_error)?;
    }
    Ok(zip.finish().map_err(zip_error)?.into_inner().bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Read;

    #[test]
    fn point_rows_require_one_known_crs_and_unambiguous_columns() {
        let mut request = json!({"fields":["building_id"], "prj":"WKT", "rows":[
            {"_native_x":1,"_native_y":2,"_native_crs":3857},
            {"_native_x":1,"_native_y":2,"_native_crs":4326}
        ]});
        assert!(matches!(
            encode(&request, 65536),
            Err(AppError::Validation {
                code: "EXPORT_CRS",
                ..
            })
        ));
        request["rows"][1]["_native_crs"] = json!(3857);
        request["prj"] = json!("");
        assert!(matches!(
            encode(&request, 65536),
            Err(AppError::Validation {
                code: "EXPORT_CRS",
                ..
            })
        ));
        request["fields"] = json!(["building_ident", "building_id"]);
        assert!(matches!(
            encode(&request, 65536),
            Err(AppError::Validation {
                code: "EXPORT_DBF_FIELDS",
                ..
            })
        ));
    }

    #[test]
    fn empty_layer_keeps_point_type_and_selected_columns() {
        let request = json!({"fields":["house_number"],"prj":"","rows":[]});
        let bytes = encode(&request, 4096).unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
        for ext in ["shp", "shx"] {
            let mut header = Vec::new();
            zip.by_name(&format!("house_numbers.{ext}"))
                .unwrap()
                .read_to_end(&mut header)
                .unwrap();
            assert_eq!(header, empty_shape_header(1));
        }
        let mut dbf = Vec::new();
        zip.by_name("house_numbers.dbf")
            .unwrap()
            .read_to_end(&mut dbf)
            .unwrap();
        assert_eq!(&dbf[4..8], &[0; 4]);
        assert_eq!(&dbf[32..42], b"HOUSE_NUMB");
        assert!(matches!(
            encode(&request, bytes.len() - 1),
            Err(AppError::Validation {
                code: "REPORT_SIZE_EXCEEDED",
                ..
            })
        ));
    }

    #[test]
    fn dbf_cells_keep_unicode_boundaries_and_reference_text() {
        let text = "Đ".repeat(126) + "ố";
        let bytes = cell(&json!(text), 4096).unwrap();
        assert_eq!(
            std::str::from_utf8(&bytes).unwrap().trim_end(),
            "Đ".repeat(126)
        );
        assert_eq!(cell(&json!(false), 4096).unwrap(), [b' '; WIDTH]);
        let repr = cell(&json!({"long":"đ","a":true}), 4096).unwrap();
        assert_eq!(
            std::str::from_utf8(&repr).unwrap().trim_end(),
            "{'a': True, 'long': 'đ'}"
        );
    }
}
