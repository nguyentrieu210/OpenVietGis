//! CSV dialect for both public and authorized private E15 exports.
use super::export::{checked_columns, Output};
use ovg_core::AppError;
use serde_json::Value;
use unicode_general_category::{get_general_category, GeneralCategory};

// csv.DictWriter used str(value) on lists and objects. Preserve those artifact
// bytes, including Python's quote choice and Unicode 14 printable categories.
fn quoted(out: &mut Output, text: &str) -> Result<(), AppError> {
    let quote = if text.contains('\'') && !text.contains('"') {
        b'"'
    } else {
        b'\''
    };
    out.append(&[quote])?;
    for ch in text.chars() {
        match ch {
            '\n' => out.append(br"\n")?,
            '\t' => out.append(br"\t")?,
            '\r' => out.append(br"\r")?,
            '\\' => out.append(br"\\")?,
            c if c == char::from(quote) => out.append(&[b'\\', quote])?,
            c if c != ' '
                && matches!(
                    get_general_category(c),
                    GeneralCategory::Control
                        | GeneralCategory::Format
                        | GeneralCategory::LineSeparator
                        | GeneralCategory::ParagraphSeparator
                        | GeneralCategory::PrivateUse
                        | GeneralCategory::SpaceSeparator
                        | GeneralCategory::Unassigned
                ) =>
            {
                let code = u32::from(c);
                let escaped = match code {
                    0..=255 => format!("\\x{code:02x}"),
                    256..=65535 => format!("\\u{code:04x}"),
                    _ => format!("\\U{code:08x}"),
                };
                out.append(escaped.as_bytes())?;
            }
            c => out.append(c.encode_utf8(&mut [0; 4]).as_bytes())?,
        }
    }
    out.append(&[quote])
}

fn representation(out: &mut Output, value: &Value) -> Result<(), AppError> {
    match value {
        Value::Null => out.append(b"None"),
        Value::Bool(true) => out.append(b"True"),
        Value::Bool(false) => out.append(b"False"),
        Value::Number(n) => out.json(n),
        Value::String(s) => quoted(out, s),
        Value::Array(values) => {
            out.append(b"[")?;
            for (index, value) in values.iter().enumerate() {
                if index > 0 {
                    out.append(b", ")?;
                }
                representation(out, value)?;
            }
            out.append(b"]")
        }
        Value::Object(values) => {
            out.append(b"{")?;
            for (index, (key, value)) in values.iter().enumerate() {
                if index > 0 {
                    out.append(b", ")?;
                }
                quoted(out, key)?;
                out.append(b": ")?;
                representation(out, value)?;
            }
            out.append(b"}")
        }
    }
}

impl Output {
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
    let (fields, rows) = checked_columns(request, limit)?;
    let fields: Vec<_> = fields
        .into_iter()
        .filter(|name| !name.starts_with('_'))
        .collect();
    let mut out = Output::new(limit);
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
                Value::Number(number) => out.json(number)?,
                Value::Bool(true) => out.append(b"True")?,
                Value::Bool(false) => out.append(b"False")?,
                value => {
                    let mut repr = Output::new(limit - out.bytes.len());
                    representation(&mut repr, value)?;
                    let text = std::str::from_utf8(&repr.bytes)
                        .map_err(|_| super::export::invalid_record())?;
                    out.cell(text, fields.len() == 1, false)?;
                }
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
    fn private_records_match_worker_artifact() {
        let request =
            serde_json::from_slice(include_bytes!("fixtures/private-csv-request.json")).unwrap();
        assert_eq!(
            encode(&request, 8192).unwrap(),
            include_bytes!("fixtures/private-csv-expected.bin")
        );
    }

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
