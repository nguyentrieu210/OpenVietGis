use super::export::Output;
use crate::transfers::inspection_file::central_count;
use ovg_core::AppError;
use roxmltree::{Document, Node, ParsingOptions};
use std::{
    borrow::Cow,
    collections::{BTreeMap, HashSet},
    io::{Cursor, Read},
};
use zip::ZipArchive;

const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const STRICT_NS: &str = "http://purl.oclc.org/ooxml/spreadsheetml/main";
const MAX_EXPANDED: u64 = 64 * 1024 * 1024;
type Archive<'a> = ZipArchive<Cursor<&'a [u8]>>;

fn invalid() -> AppError {
    AppError::validation("IMPORT_XLSX", "Invalid XLSX workbook")
}
fn unsafe_archive() -> AppError {
    AppError::validation("IMPORT_ARCHIVE", "Unsafe XLSX archive")
}
fn bad_header() -> AppError {
    AppError::validation(
        "IMPORT_HEADER",
        "XLSX requires distinct, nonempty column headings",
    )
}

fn open(data: &[u8]) -> Result<Archive<'_>, AppError> {
    let mut zip = ZipArchive::new(Cursor::new(data)).map_err(|_| invalid())?;
    let count =
        central_count(data, zip.central_directory_start() as usize, 1024).ok_or_else(invalid)?;
    if count > 1024 || count != zip.len() {
        return Err(unsafe_archive());
    }
    let mut names = HashSet::new();
    let mut remaining = MAX_EXPANDED;
    for i in 0..count {
        let file = zip.by_index_raw(i).map_err(|_| invalid())?;
        let name = file.name().map_err(|_| invalid())?.replace('\\', "/");
        if name.starts_with('/')
            || name.contains([':', '\0'])
            || name.split('/').any(|p| p == "..")
            || !names.insert(name)
            || file.encrypted()
            || file.is_symlink()
        {
            return Err(unsafe_archive());
        }
        remaining = remaining
            .checked_sub(file.size())
            .ok_or_else(unsafe_archive)?;
    }
    Ok(zip)
}

fn part(zip: &mut Archive<'_>, name: &str) -> Result<String, AppError> {
    let file = zip.by_name(name).map_err(|_| invalid())?;
    let size = file.size();
    let mut raw = Vec::new();
    file.take(size + 1)
        .read_to_end(&mut raw)
        .map_err(|_| invalid())?;
    if raw.len() as u64 != size {
        return Err(invalid());
    }
    if raw.starts_with(&[0xff, 0xfe]) || raw.starts_with(&[0xfe, 0xff]) {
        let little = raw[0] == 0xff;
        if raw.len() % 2 != 0 {
            return Err(invalid());
        }
        let units = raw[2..].chunks_exact(2).map(|s| {
            if little {
                u16::from_le_bytes([s[0], s[1]])
            } else {
                u16::from_be_bytes([s[0], s[1]])
            }
        });
        return char::decode_utf16(units)
            .collect::<Result<String, _>>()
            .map_err(|_| invalid());
    }
    String::from_utf8(raw).map_err(|_| invalid())
}

fn xml(text: &str) -> Result<Document<'_>, AppError> {
    Document::parse_with_options(
        text.trim_start_matches('\u{feff}'),
        ParsingOptions {
            allow_dtd: false,
            nodes_limit: 2_000_000,
        },
    )
    .map_err(|_| invalid())
}
fn tag(n: Node<'_, '_>, name: &str) -> bool {
    n.is_element()
        && n.tag_name().name() == name
        && matches!(n.tag_name().namespace(), Some(NS | STRICT_NS))
}

fn target_part(rel: Node<'_, '_>) -> Result<String, AppError> {
    let target = rel.attribute("Target").ok_or_else(invalid)?;
    if rel.attribute("TargetMode") == Some("External")
        || target.starts_with("//")
        || target.contains([':', '\\'])
        || target.split('/').any(|p| p == "..")
    {
        return Err(unsafe_archive());
    }
    Ok(if let Some(path) = target.strip_prefix('/') {
        path.to_owned()
    } else {
        format!("xl/{}", target.trim_start_matches("./"))
    })
}

fn workbook_parts(zip: &mut Archive<'_>) -> Result<(String, Option<String>), AppError> {
    let default_strings = zip
        .index_for_name("xl/sharedStrings.xml")
        .map(|_| "xl/sharedStrings.xml".to_owned());
    // Early OpenVietGIS files only contain sheet1.xml, without a workbook manifest.
    if zip.index_for_name("xl/workbook.xml").is_none() {
        return Ok(("xl/worksheets/sheet1.xml".into(), default_strings));
    }
    let book_text = part(zip, "xl/workbook.xml")?;
    let rel_text = part(zip, "xl/_rels/workbook.xml.rels")?;
    let book = xml(&book_text)?;
    let rels = xml(&rel_text)?;
    let links = rels
        .root_element()
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "Relationship");
    let strings = links
        .clone()
        .find(|r| {
            r.attribute("Type")
                .is_some_and(|t| t.ends_with("/sharedStrings"))
        })
        .map(target_part)
        .transpose()?
        .or(default_strings);
    let sheets = book
        .root_element()
        .children()
        .find(|n| tag(*n, "sheets"))
        .ok_or_else(invalid)?;
    for sheet in sheets.children().filter(|n| tag(*n, "sheet")) {
        let id = sheet
            .attributes()
            .find(|a| {
                a.name() == "id"
                    && a.namespace()
                        .is_some_and(|ns| ns.ends_with("/relationships"))
            })
            .ok_or_else(invalid)?
            .value();
        let rel = links
            .clone()
            .find(|n| n.attribute("Id") == Some(id))
            .ok_or_else(invalid)?;
        if !rel
            .attribute("Type")
            .is_some_and(|s| s.ends_with("/worksheet"))
        {
            continue;
        }
        return Ok((target_part(rel)?, strings));
    }
    Err(invalid())
}

fn text_runs(n: Node<'_, '_>) -> String {
    n.descendants()
        .filter(|n| tag(*n, "t") && !n.ancestors().any(|p| tag(p, "rPh")))
        .filter_map(|n| n.text())
        .collect()
}
fn shared_strings(zip: &mut Archive<'_>, path: Option<&str>) -> Result<Vec<String>, AppError> {
    let Some(path) = path else {
        return Ok(Vec::new());
    };
    let source = part(zip, path)?;
    let doc = xml(&source)?;
    Ok(doc
        .root_element()
        .children()
        .filter(|n| tag(*n, "si"))
        .map(text_runs)
        .collect())
}
fn value<'a>(cell: Node<'_, '_>, shared: &'a [String]) -> Result<Cow<'a, str>, AppError> {
    if cell.attribute("t") == Some("inlineStr") {
        return Ok(Cow::Owned(text_runs(cell)));
    }
    let raw = cell
        .children()
        .find(|n| tag(*n, "v"))
        .and_then(|n| n.text())
        .unwrap_or("");
    if cell.attribute("t") == Some("s") && !raw.is_empty() {
        let i: usize = raw.trim().parse().map_err(|_| invalid())?;
        return shared
            .get(i)
            .map(|s| Cow::Borrowed(s.as_str()))
            .ok_or_else(invalid);
    }
    Ok(Cow::Owned(raw.to_owned()))
}

// Excel can omit empty cells. A reference such as D9 still belongs to column D.
fn column(reference: &str, row: u32) -> Result<usize, AppError> {
    let n = reference
        .bytes()
        .take_while(u8::is_ascii_alphabetic)
        .count();
    if !(1..=3).contains(&n) || reference[n..].parse::<u32>().ok() != Some(row) {
        return Err(invalid());
    }
    let col = reference[..n].bytes().fold(0usize, |c, b| {
        c * 26 + usize::from(b.to_ascii_uppercase() - b'A' + 1)
    });
    if col > 16_384 {
        return Err(invalid());
    }
    Ok(col)
}
pub(super) fn decode(data: &[u8], limit: usize) -> Result<Vec<u8>, AppError> {
    let mut zip = open(data)?;
    let (sheet, strings) = workbook_parts(&mut zip)?;
    let shared = shared_strings(&mut zip, strings.as_deref())?;
    let source = part(&mut zip, &sheet)?;
    let doc = xml(&source)?;
    let sheet_data = doc
        .root_element()
        .children()
        .find(|n| tag(*n, "sheetData"))
        .ok_or_else(bad_header)?;
    let mut header = BTreeMap::new();
    let mut row_numbers = Vec::new();
    let mut previous = 0u32;
    let mut output = Output::new(limit);
    output.append(br#"{"rows":["#)?;
    for (i, row) in sheet_data.children().filter(|n| tag(*n, "row")).enumerate() {
        if i > 50_000 {
            return Err(AppError::validation(
                "IMPORT_ROW_LIMIT",
                "too many import rows",
            ));
        }
        let number = match row.attribute("r") {
            Some(r) => r.parse().map_err(|_| invalid())?,
            None => previous + 1,
        };
        if number <= previous || number > 1_048_576 {
            return Err(invalid());
        }
        previous = number;
        let mut col = 0;
        let mut values = BTreeMap::new();
        let mut headings = HashSet::new();
        for cell in row.children().filter(|n| tag(*n, "c")) {
            let next = match cell.attribute("r") {
                Some(r) => column(r, number)?,
                None => col + 1,
            };
            if next <= col || next > 16_384 {
                return Err(invalid());
            }
            col = next;
            if i == 0 {
                let name = value(cell, &shared)?.trim().to_owned();
                if !name.is_empty() {
                    if !headings.insert(name.clone()) {
                        return Err(bad_header());
                    }
                    header.insert(col, name);
                }
            } else if header.contains_key(&col) {
                values.insert(col, value(cell, &shared)?);
            }
        }
        if header.is_empty() {
            return Err(bad_header());
        }
        if i > 0 {
            if i > 1 {
                output.append(b",")?;
            }
            row_numbers.push(number);
            let record: BTreeMap<_, _> = header
                .iter()
                .map(|(col, name)| (name, values.get(col).map(|v| v.as_ref()).unwrap_or("")))
                .collect();
            output.json(record)?;
        }
    }
    if header.is_empty() {
        return Err(bad_header());
    }
    output.append(br#"],"encoding":null,"row_numbers":"#)?;
    output.json(row_numbers)?;
    output.append(b"}")?;
    Ok(output.bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::io::Write;
    const FIXTURE: &[u8] = include_bytes!("fixtures/survey-sparse.xlsx");

    #[test]
    fn excel_cells_keep_column_row_and_cached_formula_text() {
        let result: Value = serde_json::from_slice(&decode(FIXTURE, 8192).unwrap()).unwrap();
        assert_eq!(
            result,
            json!({"encoding":null, "row_numbers":[6,8,12], "rows":[
            {"Số khảo sát":"","Nguồn":"Thiếu số"}, {"Số khảo sát":"Số 12A","Nguồn":"Sổ 12"},
            {"Số khảo sát":"0017","Nguồn":"Sổ địa chính"}]})
        );
    }

    fn worksheet(rows: &str) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(
            "xl/worksheets/sheet1.xml",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        write!(
            zip,
            r#"<worksheet xmlns="{NS}"><sheetData>{rows}</sheetData></worksheet>"#
        )
        .unwrap();
        zip.finish().unwrap().into_inner()
    }
    #[test]
    fn inline_strings_header_only_and_row_boundary() {
        let header =
            r#"<row><c t="inlineStr"><is><r><t>Số </t></r><r><t>nhà</t></r></is></c></row>"#;
        let data = worksheet(header);
        let result: Value = serde_json::from_slice(&decode(&data, 4096).unwrap()).unwrap();
        assert_eq!(result["rows"], json!([]));
        let rows = header.to_owned() + &"<row/>".repeat(50_000);
        let result: Value =
            serde_json::from_slice(&decode(&worksheet(&rows), 4_000_000).unwrap()).unwrap();
        assert_eq!(result["row_numbers"][49_999], 50_001);
        assert!(matches!(
            decode(&worksheet(&(rows + "<row/>")), 4_000_000),
            Err(AppError::Validation {
                code: "IMPORT_ROW_LIMIT",
                ..
            })
        ));
    }
}
