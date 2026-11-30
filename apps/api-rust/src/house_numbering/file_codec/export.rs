use crate::legacy_json::PythonNumbers;
use ovg_core::AppError;
use serde::Serialize;
use serde_json::Value;
use std::io::{self, Write};

fn too_large() -> AppError {
    AppError::validation("REPORT_SIZE_EXCEEDED", "Format payload exceeds byte limit")
}

pub(super) fn invalid_record() -> AppError {
    AppError::validation("FORMAT_ENGINE_FAILED", "Invalid export record")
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
        out.json(&row["_geometry"])?;
        out.append(br#","properties":{"#)?;
        for (index, key) in columns.iter().enumerate() {
            if index > 0 {
                out.append(b",")?;
            }
            out.json(key)?;
            out.append(b":")?;
            out.json(&row[*key])?;
        }
        out.append(b"}}")?;
    }
    out.append(b"]}")?;
    Ok(out.bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
