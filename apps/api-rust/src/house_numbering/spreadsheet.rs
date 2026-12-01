//! Shared OOXML package parts and typed cells for house-numbering reports.
use serde_json::Value;
use std::fmt::Write as _;

pub(super) const CONTENT_TYPES: &[u8] = br#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#;
pub(super) const ROOT_RELS: &[u8] = br#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
pub(super) const WORKBOOK_RELS: &[u8] = br#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#;

// Callers supply fixed, localized sheet names.
pub(super) fn workbook(name: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="{name}" sheetId="1" r:id="rId1"/></sheets></workbook>"#
    )
}

fn cell(sheet: &mut String, col: usize, row: usize, value: &Value, escape: fn(&str) -> String) {
    let col = char::from(b'A' + col as u8); // Both house-numbering sheets have at most nine columns.
    match value {
        Value::Bool(flag) => {
            let _ = write!(
                sheet,
                "<c r=\"{col}{row}\" t=\"b\"><v>{}</v></c>",
                u8::from(*flag)
            );
        }
        Value::Number(number) => {
            let _ = write!(sheet, "<c r=\"{col}{row}\"><v>{number}</v></c>");
        }
        _ => {
            let text = escape(value.as_str().unwrap_or(""));
            let _ = write!(
                sheet,
                "<c r=\"{col}{row}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{text}</t></is></c>"
            );
        }
    }
}

pub(super) fn append_row(
    sheet: &mut String,
    index: usize,
    values: &[Value],
    escape: fn(&str) -> String,
) {
    let _ = write!(sheet, "<row r=\"{index}\">");
    for (col, value) in values.iter().enumerate() {
        cell(sheet, col, index, value, escape);
    }
    sheet.push_str("</row>");
}
