//! CSV dialect used by the public field allowlist in storage::house_numbering.
//! Private records can contain structured values and use their own codec.
use ovg_core::AppError;
use serde_json::Value;
use std::io::{self, Write};

fn too_large() -> AppError {
    AppError::validation("REPORT_SIZE_EXCEEDED", "Format payload exceeds byte limit")
}

// serde streams the same request the external worker would receive. Count
// without allocating a second copy of the request just to enforce the limit.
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

struct Output {
    bytes: Vec<u8>,
    limit: usize,
}
impl Output {
    fn append(&mut self, bytes: &[u8]) -> Result<(), AppError> {
        if bytes.len() > self.limit - self.bytes.len() {
            return Err(too_large());
        }
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }

    fn cell(&mut self, text: &str, single: bool, protect_formula: bool) -> Result<(), AppError> {
        let quote = (single && text.is_empty()) || text.contains([',', '"', '\r', '\n']);
        if quote {
            self.append(b"\"")?;
        }
        if protect_formula && text.starts_with(['=', '+', '-', '@']) {
            self.append(b"'")?;
        }
        let mut parts = text.split('"');
        self.append(parts.next().unwrap_or_default().as_bytes())?;
        for part in parts {
            self.append(b"\"\"")?;
            self.append(part.as_bytes())?;
        }
        if quote {
            self.append(b"\"")?;
        }
        Ok(())
    }
}

pub(super) fn encode(request: &Value, limit: usize) -> Result<Vec<u8>, AppError> {
    serde_json::to_writer(Budget(limit), request).map_err(|_| too_large())?;
    let invalid = || AppError::validation("FORMAT_ENGINE_FAILED", "Invalid public export record");
    let fields = request["fields"].as_array().ok_or_else(invalid)?;
    let fields: Vec<&str> = fields
        .iter()
        .map(|f| f.as_str().ok_or_else(invalid))
        .collect::<Result<_, _>>()?;
    let rows = request["rows"].as_array().ok_or_else(invalid)?;
    let mut out = Output {
        bytes: Vec::new(),
        limit,
    };
    out.append(b"\xef\xbb\xbf")?;
    // DictWriter derives the header from the first record. An empty result
    // therefore has a BOM and an empty CRLF record, even with requested fields.
    if !rows.is_empty() {
        for (i, field) in fields.iter().enumerate() {
            if i != 0 {
                out.append(b",")?;
            }
            out.cell(field, fields.len() == 1, false)?;
        }
    }
    out.append(b"\r\n")?;
    for row in rows {
        for (i, field) in fields.iter().enumerate() {
            if i != 0 {
                out.append(b",")?;
            }
            match &row[*field] {
                Value::Null => out.cell("", fields.len() == 1, false)?,
                Value::String(text) => out.cell(text, fields.len() == 1, true)?,
                Value::Number(number) if number.is_i64() => {
                    out.append(number.to_string().as_bytes())?
                }
                _ => return Err(invalid()),
            }
        }
        out.append(b"\r\n")?;
    }
    Ok(out.bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn public_csv_matches_legacy_bytes() {
        let request = json!({"fields":["route_name","house_number","old_number"],"rows":[
            {"route_name":"Đường \"A\",\r\nB","house_number":"=2","_geometry":"hidden"},
            {"house_number":-2,"old_number":"-2"}]});
        assert_eq!(encode(&request, 4096).unwrap(), "\u{feff}route_name,house_number,old_number\r\n\"Đường \"\"A\"\",\r\nB\",'=2,\r\n,-2,'-2\r\n".as_bytes());
        for (rows, expected) in [
            (json!([]), "\u{feff}\r\n"),
            (json!([{}]), "\u{feff}state\r\n\"\"\r\n"),
        ] {
            assert_eq!(
                encode(&json!({"fields":["state"],"rows":rows}), 1024).unwrap(),
                expected.as_bytes()
            );
        }
    }

    #[test]
    fn public_csv_limits_input_and_escaped_output() {
        let request = json!({"fields":["state"],"rows":[{"state":"\"".repeat(512)}]});
        let wire = serde_json::to_vec(&request).unwrap();
        assert!(encode(&request, wire.len() - 1).is_err());
        let mut out = Output {
            bytes: Vec::new(),
            limit: 3,
        };
        assert!(out.cell("\"", true, true).is_err());
        assert!(out.bytes.len() <= out.limit);
    }
}
