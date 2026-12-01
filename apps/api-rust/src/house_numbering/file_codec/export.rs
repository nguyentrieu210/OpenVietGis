use crate::legacy_json::PythonNumbers;
use ovg_core::AppError;
use serde::Serialize;
use serde_json::Value;
use std::io::{self, Write};
use zip::result::ZipError;

pub(super) fn too_large() -> AppError {
    AppError::validation("REPORT_SIZE_EXCEEDED", "Format payload exceeds byte limit")
}

pub(super) fn invalid_record() -> AppError {
    AppError::validation("FORMAT_ENGINE_FAILED", "Invalid export record")
}

pub(super) fn io_error(e: io::Error) -> AppError {
    if e.kind() == io::ErrorKind::FileTooLarge {
        too_large()
    } else {
        invalid_record()
    }
}
pub(super) fn zip_error(e: ZipError) -> AppError {
    match e {
        ZipError::Io(e) => io_error(e),
        _ => invalid_record(),
    }
}

struct Budget(usize);
impl Write for Budget {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 = self
            .0
            .checked_sub(bytes.len())
            .ok_or(io::ErrorKind::FileTooLarge)?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) fn checked_columns(
    request: &Value,
    limit: usize,
) -> Result<(Vec<&str>, &[Value]), AppError> {
    serde_json::to_writer(Budget(limit), request).map_err(|_| too_large())?;
    let fields = request["fields"].as_array().ok_or_else(invalid_record)?;
    let columns = fields
        .iter()
        .map(|v| v.as_str().ok_or_else(invalid_record))
        .collect::<Result<_, _>>()?;
    let rows = request["rows"].as_array().ok_or_else(invalid_record)?;
    Ok((columns, rows))
}

pub(super) struct Output {
    pub(super) bytes: Vec<u8>,
    pub(super) limit: usize,
}
// The reference API reads nested values from Postgres jsonb, which orders keys
// first by UTF-8 byte length and then by bytes. Preserve that order in artifacts.
pub(super) fn jsonb_entries(map: &serde_json::Map<String, Value>) -> Vec<(&String, &Value)> {
    let mut entries: Vec<_> = map.iter().collect();
    entries.sort_unstable_by(|(a, _), (b, _)| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
    entries
}
impl Output {
    pub(super) fn new(limit: usize) -> Self {
        Self {
            bytes: Vec::new(),
            limit,
        }
    }
    pub(super) fn append(&mut self, bytes: &[u8]) -> Result<(), AppError> {
        self.write_all(bytes).map_err(|_| too_large())
    }
    pub(super) fn json(&mut self, value: impl Serialize) -> Result<(), AppError> {
        value
            .serialize(&mut serde_json::Serializer::with_formatter(
                self,
                PythonNumbers,
            ))
            .map_err(|_| too_large())
    }
    fn jsonb(&mut self, value: &Value) -> Result<(), AppError> {
        match value {
            Value::Object(map) => {
                self.append(b"{")?;
                for (index, (key, v)) in jsonb_entries(map).into_iter().enumerate() {
                    if index > 0 {
                        self.append(b",")?;
                    }
                    self.json(key)?;
                    self.append(b":")?;
                    self.jsonb(v)?;
                }
                self.append(b"}")
            }
            Value::Array(values) => {
                self.append(b"[")?;
                for (index, v) in values.iter().enumerate() {
                    if index > 0 {
                        self.append(b",")?;
                    }
                    self.jsonb(v)?;
                }
                self.append(b"]")
            }
            _ => self.json(value),
        }
    }
}
impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.limit - self.bytes.len() {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) fn geojson(request: &Value, limit: usize) -> Result<Vec<u8>, AppError> {
    let (fields, rows) = checked_columns(request, limit)?;
    let columns: Vec<_> = fields.into_iter().filter(|k| !k.starts_with('_')).collect();
    let mut out = Output::new(limit);
    out.append(br#"{"type":"FeatureCollection","features":["#)?;
    for (i, row) in rows.iter().enumerate() {
        if i > 0 {
            out.append(b",")?;
        }
        out.append(br#"{"type":"Feature","geometry":"#)?;
        out.jsonb(&row["_geometry"])?;
        out.append(br#","properties":{"#)?;
        for (index, key) in columns.iter().enumerate() {
            if index > 0 {
                out.append(b",")?;
            }
            out.json(key)?;
            out.append(b":")?;
            out.jsonb(&row[*key])?;
        }
        out.append(b"}}")?;
    }
    out.append(b"]}")?;
    Ok(out.bytes)
}

pub(super) fn dxf(request: &Value, limit: usize) -> Result<Vec<u8>, AppError> {
    let (fields, rows) = checked_columns(request, limit)?;
    let number = fields.contains(&"house_number");
    let building = fields.contains(&"building_id");
    let mut points = Vec::new();
    for row in rows {
        if row["_native_x"].is_null() || row["_native_y"].is_null() {
            continue;
        }
        let x = row["_native_x"].as_f64().ok_or_else(invalid_record)?;
        let y = row["_native_y"].as_f64().ok_or_else(invalid_record)?;
        let label = row["house_number"]
            .as_str()
            .filter(|s| number && !s.is_empty())
            .or_else(|| row["building_id"].as_str().filter(|_| building))
            .unwrap_or("");
        points.push((x, y, label));
    }
    let mut out = Output::new(limit);
    crate::cad_dxf::write_labeled_points(&mut out, &points).map_err(|_| too_large())?;
    Ok(out.bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn dxf_uses_requested_labels_and_native_coordinates_within_output_limit() {
        let mut req = json!({"fields":["building_id","house_number"], "rows":[
            {"_native_x":612345.5,"_native_y":1234567.25,"house_number":"Số 2\r\nA^","building_id":"hidden"},
            {"_native_x":1,"_native_y":2,"house_number":null,"building_id":"fallback"},
            {"_native_y":4,"house_number":"skipped"}
        ]});
        let bytes = dxf(&req, 1_000_000).unwrap();
        let text = std::str::from_utf8(&bytes).unwrap();
        assert!(text.contains(" 10\n612345.5\n 20\n1234567.25"));
        assert!(text.contains("  1\nSố 2A\n"));
        assert!(text.contains("  1\nfallback\n"));
        assert!(!text.contains("hidden") && !text.contains("skipped"));
        assert!(dxf(&req, bytes.len() - 1).is_err());
        req["fields"] = json!(["area_name"]);
        let bytes = dxf(&req, 1_000_000).unwrap();
        let text = std::str::from_utf8(&bytes).unwrap();
        assert_eq!(text.matches("\nPOINT\n").count(), 2);
        assert!(!text.contains("\nTEXT\n"));
    }

    #[test]
    fn geojson_matches_python_artifact_bytes() {
        let request =
            serde_json::from_slice(include_bytes!("fixtures/geojson-request.json")).unwrap();
        assert_eq!(
            geojson(&request, 4096).unwrap(),
            include_bytes!("fixtures/geojson-expected.json")
        );
    }

    #[test]
    fn geojson_checks_output_size_as_it_writes() {
        let request = json!({"fields":[],"rows":[]});
        let expected = br#"{"type":"FeatureCollection","features":[]}"#;
        assert_eq!(geojson(&request, expected.len()).unwrap(), expected);
        assert!(matches!(
            geojson(&request, expected.len() - 1),
            Err(AppError::Validation {
                code: "REPORT_SIZE_EXCEEDED",
                ..
            })
        ));
    }
}
