//! Bounded, dependency-free OOXML progress report. Only typed numbers/booleans
//! and inline strings are emitted; untrusted text is never a spreadsheet formula.

use ovg_core::AppError;
use serde_json::Value;

const MAX_WORKBOOK_BYTES: usize = 32 * 1024 * 1024;
const SUMMARY: [&str; 7] = [
    "positions",
    "houses",
    "vacant",
    "other",
    "completion",
    "removed",
    "submitted_pending",
];
const COLUMNS: [&str; 6] = [
    "building_id",
    "route_name",
    "house_number",
    "condition",
    "state",
    "updated_at",
];

fn limit() -> AppError {
    AppError::validation(
        "REPORT_SIZE_EXCEEDED",
        "Progress workbook exceeds safe byte limit.",
    )
}

fn xml_text(value: &str) -> String {
    let mut result = String::new();
    if value.starts_with(&['=', '+', '-', '@'][..]) {
        result.push('\'');
    }
    for c in value.chars().take(32_766) {
        match c {
            '&' => result.push_str("&amp;"),
            '<' => result.push_str("&lt;"),
            '>' => result.push_str("&gt;"),
            '\t' | '\n' | '\r' => result.push(c),
            c if c >= '\u{20}' && c != '\u{fffe}' && c != '\u{ffff}' => result.push(c),
            _ => result.push('\u{fffd}'),
        }
    }
    result
}

fn row(sheet: &mut String, index: usize, values: &[Value]) -> Result<(), AppError> {
    super::spreadsheet::append_row(sheet, index, values, xml_text);
    if sheet.len() > MAX_WORKBOOK_BYTES - 16_384 {
        return Err(limit());
    }
    Ok(())
}

fn u16le(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn u32le(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

/// ZIP stored entries, valid for OPC/OOXML without requiring a compression crate.
fn zip(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, AppError> {
    let mut body = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let name = name.as_bytes();
        let name_len = u16::try_from(name.len()).map_err(|_| limit())?;
        let size = u32::try_from(data.len()).map_err(|_| limit())?;
        let offset = u32::try_from(body.len()).map_err(|_| limit())?;
        let crc = crc32fast::hash(data);
        u32le(&mut body, 0x0403_4b50);
        for value in [20, 0, 0, 0, 33] {
            u16le(&mut body, value);
        }
        for value in [crc, size, size] {
            u32le(&mut body, value);
        }
        u16le(&mut body, name_len);
        u16le(&mut body, 0);
        body.extend_from_slice(name);
        body.extend_from_slice(data);

        u32le(&mut central, 0x0201_4b50);
        for value in [20, 20, 0, 0, 0, 33] {
            u16le(&mut central, value);
        }
        for value in [crc, size, size] {
            u32le(&mut central, value);
        }
        for value in [name_len, 0, 0, 0, 0] {
            u16le(&mut central, value);
        }
        u32le(&mut central, 0);
        u32le(&mut central, offset);
        central.extend_from_slice(name);
    }
    let start = u32::try_from(body.len()).map_err(|_| limit())?;
    let size = u32::try_from(central.len()).map_err(|_| limit())?;
    let count = u16::try_from(entries.len()).map_err(|_| limit())?;
    body.extend_from_slice(&central);
    u32le(&mut body, 0x0605_4b50);
    for value in [0, 0, count, count] {
        u16le(&mut body, value);
    }
    u32le(&mut body, size);
    u32le(&mut body, start);
    u16le(&mut body, 0);
    if body.len() > MAX_WORKBOOK_BYTES {
        return Err(limit());
    }
    Ok(body)
}

pub(super) fn build(summary: &Value, rows: &[Value]) -> Result<Vec<u8>, AppError> {
    let mut sheet = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>",
    );
    row(
        &mut sheet,
        1,
        &[Value::from("Chỉ số"), Value::from("Giá trị")],
    )?;
    for (index, key) in SUMMARY.iter().enumerate() {
        row(
            &mut sheet,
            index + 2,
            &[Value::from(*key), summary[*key].clone()],
        )?;
    }
    row(&mut sheet, 9, &[])?;
    row(&mut sheet, 10, &COLUMNS.map(Value::from))?;
    for (index, item) in rows.iter().enumerate() {
        row(
            &mut sheet,
            index + 11,
            &COLUMNS.map(|key| item[key].clone()),
        )?;
    }
    sheet.push_str("</sheetData></worksheet>");
    use super::spreadsheet::{workbook, CONTENT_TYPES, ROOT_RELS, WORKBOOK_RELS};
    let workbook = workbook("Tiến độ");
    zip(&[
        ("[Content_Types].xml", CONTENT_TYPES),
        ("_rels/.rels", ROOT_RELS),
        ("xl/workbook.xml", workbook.as_bytes()),
        ("xl/_rels/workbook.xml.rels", WORKBOOK_RELS),
        ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_strings_escape_formulas_and_xml() {
        assert_eq!(xml_text("=1+2"), "'=1+2");
        assert_eq!(xml_text("Đường A & B < 2"), "Đường A &amp; B &lt; 2");
        assert_eq!(xml_text("a\0b"), "a\u{fffd}b");
    }

    #[test]
    fn workbook_has_zip_end_record() {
        let bytes = build(&serde_json::json!({"positions": 2}), &[]).unwrap();
        assert!(bytes.starts_with(b"PK\x03\x04"));
        assert_eq!(&bytes[bytes.len() - 22..bytes.len() - 18], b"PK\x05\x06");
    }
}
