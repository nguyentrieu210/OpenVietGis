use super::export::{invalid_record, io_error, zip_error, Output};
use crate::house_numbering::spreadsheet::{
    append_row, workbook, CONTENT_TYPES, ROOT_RELS, WORKBOOK_RELS,
};
use ovg_core::AppError;
use serde_json::Value;
use std::io::Write;
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

// The register prefixes formula-like text and limits the resulting cell to
// 32,767 characters, including that prefix. Preserve leading zeros as text.
fn text(value: &str) -> String {
    let prefix = value.starts_with(['=', '+', '-', '@']);
    let mut escaped = String::new();
    if prefix {
        escaped.push_str("&#x27;");
    }
    for c in value.chars().take(32_767 - usize::from(prefix)) {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#x27;"),
            '\t' | '\n' | '\r' => escaped.push(c),
            c if c >= ' ' && c != '\u{fffe}' && c != '\u{ffff}' => escaped.push(c),
            _ => escaped.push('\u{fffd}'),
        }
    }
    escaped
}

pub(super) fn encode(request: &Value, limit: usize) -> Result<Vec<u8>, AppError> {
    let p = &request["proposal"];
    let rows = request["rows"].as_array().ok_or_else(invalid_record)?;
    let status = p["status"].as_str().ok_or_else(invalid_record)?;
    let id = p["id"].as_str().ok_or_else(invalid_record)?;
    let title = if status == "approved" {
        "DANH SÁCH SỐ NHÀ ĐÃ DUYỆT NỘI BỘ"
    } else {
        "DANH SÁCH SỐ NHÀ DỰ THẢO"
    };
    let authority = p["authority_ref"]
        .as_str()
        .filter(|v| !v.is_empty())
        .unwrap_or("Chưa xác định");
    let mut zip = ZipWriter::new_stream(Output::new(limit));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let book = workbook("Danh sach so nha");
    for (name, data) in [
        ("[Content_Types].xml", CONTENT_TYPES),
        ("_rels/.rels", ROOT_RELS),
        ("xl/workbook.xml", book.as_bytes()),
        ("xl/_rels/workbook.xml.rels", WORKBOOK_RELS),
    ] {
        zip.start_file(name, opts).map_err(zip_error)?;
        zip.write_all(data).map_err(io_error)?;
    }
    zip.start_file("xl/worksheets/sheet1.xml", opts)
        .map_err(zip_error)?;
    zip.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>"#).map_err(io_error)?;
    let mut row_number = 0;
    let mut buffer = String::new();
    let mut row = |values: &[Value]| {
        row_number += 1;
        buffer.clear();
        append_row(&mut buffer, row_number, values, text);
        zip.write_all(buffer.as_bytes()).map_err(io_error)
    };
    row(&[title.into()])?;
    row(&["Mã phương án".into(), id.into()])?;
    row(&["Trạng thái".into(), status.into()])?;
    row(&["Căn cứ".into(), authority.into()])?;
    row(&[])?;
    row(&[
        "STT",
        "Building ID",
        "Số nhà",
        "Tên tuyến/hẻm",
        "Tiền tố",
        "Thửa",
        "Khu vực",
        "Trạng thái số",
        "Đã nghỉ hiệu lực?",
    ]
    .map(Value::from))?;
    for (i, item) in rows.iter().enumerate() {
        let building = item["building_id"].as_str().ok_or_else(invalid_record)?;
        let number = item["number_text"]
            .as_str()
            .filter(|v| !v.is_empty())
            .or_else(|| item["proposed_number"].as_str())
            .ok_or_else(invalid_record)?;
        row(&[
            (i + 1).into(),
            building.into(),
            number.into(),
            item["route_name"].clone(),
            item["prefix"].clone(),
            item["parcel_ref"].clone(),
            item["area_name"].clone(),
            item["number_kind"].clone(),
            item["retired_at"]
                .as_str()
                .is_some_and(|v| !v.is_empty())
                .into(),
        ])?;
    }
    zip.write_all(b"</sheetData></worksheet>")
        .map_err(io_error)?;
    Ok(zip.finish().map_err(zip_error)?.into_inner().bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn text_limit_counts_the_formula_prefix_and_preserves_vietnamese() {
        assert_eq!(text("= <'Đ'>"), "&#x27;= &lt;&#x27;Đ&#x27;&gt;");
        assert_eq!(text("0001"), "0001");
        assert_eq!(text("A\u{1}B"), "A�B");
        let label = "Đ".repeat(32_768);
        assert_eq!(text(&label), "Đ".repeat(32_767));
        assert_eq!(
            text(&format!("@{label}")),
            format!("&#x27;@{}", "Đ".repeat(32_765))
        );
    }
    #[test]
    fn compressed_output_respects_the_artifact_limit() {
        let request = serde_json::json!({"proposal":{"status":"draft","id":"p"},"rows":[]});
        let len = encode(&request, 1_000_000).unwrap().len();
        assert!(encode(&request, len).is_ok());
        assert!(matches!(
            encode(&request, len - 1),
            Err(AppError::Validation {
                code: "REPORT_SIZE_EXCEEDED",
                ..
            })
        ));
    }

    // Port of tests/test_proposal_packet.py::test_register_contains_all_rows_and_valid_xlsx.
    #[test]
    fn register_contains_all_rows_and_valid_xlsx() {
        let rows: Vec<Value> = (0..30)
            .map(|_| {
                serde_json::json!({
                    "building_id": uuid::Uuid::new_v4().to_string(), "number_text": "C19/2",
                    "proposed_number": "C19/2", "number_kind": "approved", "retired_at": null,
                    "building_state": "active", "route_name": "Đường Mẫu / Hẻm C19",
                    "prefix": "C19", "parcel_ref": "123", "area_name": "Phường Kiểm thử",
                })
            })
            .collect();
        let request = serde_json::json!({
            "proposal": {"id": "p", "status": "approved", "authority_ref": "THAM-CHIEU-TEST"},
            "rows": rows,
        });
        let bytes = encode(&request, 10_000_000).unwrap();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut sheet = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("xl/worksheets/sheet1.xml").unwrap(),
            &mut sheet,
        )
        .unwrap();
        roxmltree::Document::parse(&sheet).unwrap();
        assert_eq!(sheet.matches("<row r=").count(), 36);
        assert!(sheet.contains("ĐÃ DUYỆT NỘI BỘ"));
    }
}
