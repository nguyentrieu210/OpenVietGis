//! Survey evidence comes from labels and block attributes in model space.
//! Preserve CAD insertion coordinates; the upload transaction records the source CRS.
use super::{export::Output, import::text_input};
use ovg_core::AppError;
use serde_json::{Map, Value};

type Tags<'a> = [(i32, &'a str)];
fn invalid() -> AppError {
    AppError::validation("IMPORT_DXF", "invalid DXF")
}

fn first<'a>(tags: &Tags<'a>, code: i32) -> Option<&'a str> {
    tags.iter().find(|t| t.0 == code).map(|t| t.1)
}

// A later scalar tag supersedes an earlier one. App data, embedded objects,
// and extended entity data have their own tag namespaces.
fn entity_fields<'a>(tags: &'a Tags<'a>) -> impl Iterator<Item = (i32, &'a str)> + 'a {
    let mut app_data = false;
    tags.iter()
        .copied()
        .take_while(|(code, _)| !matches!(code, 101 | 1001))
        .filter(move |(code, value)| {
            if *code == 102 {
                app_data = *value != "}";
                return false;
            }
            !app_data
        })
}
fn field<'a>(tags: &'a Tags<'a>, code: i32) -> Option<&'a str> {
    entity_fields(tags)
        .filter_map(|(c, v)| (c == code).then_some(v))
        .last()
}

fn number(text: &str) -> Result<f64, AppError> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .ok_or_else(invalid)
}

fn read_tags(text: &str) -> Result<Vec<(i32, &str)>, AppError> {
    let mut lines = text.lines();
    let mut tags: Vec<(i32, &str)> = Vec::new();
    let mut dictionary = false;
    let mut dictionary_handle = false;
    while let Some(code) = lines.next() {
        let code: i32 = code.trim().parse().map_err(|_| invalid())?;
        let value = lines.next().ok_or_else(invalid)?;
        if dictionary {
            match (code, value) {
                (360, _) => dictionary_handle = true,
                (102, "}") if dictionary_handle => dictionary = false,
                (0, _) | (102, "}") => return Err(invalid()),
                _ => {}
            }
        } else if (code, value) == (102, "{ACAD_XDICTIONARY") {
            dictionary = true;
            dictionary_handle = false;
        }
        match code {
            999 => continue, // text DXF comments do not interrupt coordinate triples
            10..=59 | 110..=149 | 210..=239 | 460..=469 | 1010..=1059 => {
                number(value)?;
            }
            60..=79
            | 90..=99
            | 160..=179
            | 270..=299
            | 370..=389
            | 400..=409
            | 420..=429
            | 440..=459
            | 1060..=1071 => {
                number(value)?;
            }
            310..=319 | 1004 => {
                let digits = value.trim();
                if digits.len() % 2 != 0 || !digits.bytes().all(|v| v.is_ascii_hexdigit()) {
                    return Err(invalid());
                }
            }
            _ => {}
        }
        if let Some(&(x, ..)) = tags.last() {
            if matches!(x,10..=18|110..=112|210..=213|1010..=1013) && code != x + 10 {
                return Err(invalid());
            }
        }
        tags.push((code, value));
        if (code, value) == (0, "EOF") {
            return Ok(tags);
        }
    }
    Err(invalid())
}

#[derive(Default)]
struct Sections<'a> {
    tables: &'a Tags<'a>,
    blocks: &'a Tags<'a>,
    entities: &'a Tags<'a>,
}

fn sections<'a>(tags: &'a Tags<'a>) -> Result<Sections<'a>, AppError> {
    let mut result = Sections::default();
    let mut section = None;
    for (i, tag) in tags.iter().enumerate() {
        match *tag {
            (0, "SECTION") => {
                if section.is_some() {
                    return Err(invalid());
                }
                let &(2, name) = tags.get(i + 1).ok_or_else(invalid)? else {
                    return Err(invalid());
                };
                section = Some((name, i + 2));
            }
            (0, "ENDSEC") => {
                let (name, start) = section.take().ok_or_else(invalid)?;
                let body = &tags[start..i];
                match name {
                    "TABLES" => result.tables = body,
                    "BLOCKS" => result.blocks = body,
                    "ENTITIES" => result.entities = body,
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if section.is_some() {
        return Err(invalid());
    }
    Ok(result)
}

fn records<'a>(tags: &'a Tags<'a>) -> impl Iterator<Item = &'a Tags<'a>> {
    tags.chunk_by(|_, next| next.0 != 0)
}

fn plain_mtext(value: &str, limit: usize) -> Result<String, AppError> {
    // DXF caret controls are interpreted before inline formatting commands.
    let mut input = value.chars();
    let mut decoded = String::with_capacity(value.len());
    while let Some(c) = input.next() {
        if c == '^' {
            if let Some(next) = input.next() {
                decoded.push(char::from_u32((next as i64 - 64).rem_euclid(126) as u32).unwrap());
                continue;
            }
        }
        decoded.push(c);
    }
    let mut rest = decoded.as_str();
    let mut out = String::with_capacity(rest.len());
    // An unterminated command must not rescan the full tail at every backslash.
    let last_end = rest.rfind(';').map(|i| rest.len() - i);
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        match c {
            '{' | '}' => {}
            '%' if rest.starts_with('%') => {
                rest = &rest[1..];
                if let Some(code) = rest.chars().next() {
                    rest = &rest[code.len_utf8()..];
                    match code.to_ascii_lowercase() {
                        'c' => out.push('Ø'),
                        'd' => out.push('°'),
                        'p' => out.push('±'),
                        '%' => out.push('%'),
                        _ => {
                            out.push_str("%%");
                            out.push(code);
                        }
                    }
                }
            }
            '\\' => {
                let Some(cmd) = rest.chars().next() else {
                    break;
                };
                rest = &rest[cmd.len_utf8()..];
                match cmd {
                    '\\' | '{' | '}' => out.push(cmd),
                    'P' => out.push('\n'),
                    'N' => out.push(' '),
                    'L' | 'l' | 'O' | 'o' | 'K' | 'k' | 'X' => {}
                    _ if last_end.is_some_and(|n| rest.len() >= n) => {
                        let (arg, tail) = rest.split_once(';').expect("remaining terminator");
                        if cmd == 'S' {
                            out.push_str(arg);
                        }
                        rest = tail;
                    }
                    _ => {
                        if cmd == 'S' {
                            // An unterminated stack also contributes its raw remainder.
                            if rest.len() > limit.saturating_sub(out.len()) {
                                return Err(super::export::too_large());
                            }
                            out.push_str(rest);
                        }
                        out.push('\\');
                        out.push(cmd);
                    }
                }
            }
            _ => out.push(c),
        }
    }
    Ok(out)
}

struct Evidence {
    count: usize,
    output: Output,
}

impl Evidence {
    fn row(&mut self, tags: &Tags<'_>, mut fields: Map<String, Value>) -> Result<(), AppError> {
        if self.count == 50_000 {
            return Err(AppError::validation(
                "IMPORT_ROW_LIMIT",
                "too many import rows",
            ));
        }
        for (key, code) in [("_x", 10), ("_y", 20)] {
            let coordinate = match field(tags, code) {
                Some(value) => number(value)?,
                None if tags[0].1 == "INSERT" => {
                    return Err(AppError::validation(
                        "FORMAT_ENGINE_FAILED",
                        "Unable to process format payload",
                    ))
                }
                None => 0.,
            };
            fields.insert(key.into(), Value::from(coordinate));
        }
        fields.insert("_entity".into(), Value::from(tags[0].1));
        if self.count > 0 {
            self.output.append(b",")?;
        }
        self.output.json(&fields)?;
        self.count += 1;
        Ok(())
    }
}

fn label(tags: &Tags<'_>, limit: usize) -> Result<String, AppError> {
    if tags[0].1 == "TEXT" {
        return Ok(field(tags, 1).unwrap_or("").to_owned());
    }
    let mtext = tags
        .iter()
        .position(|p| *p == (100, "AcDbMText"))
        .ok_or_else(invalid)?;
    let fields = &tags[mtext + 1..];
    let end = fields
        .iter()
        .position(|p| p.0 == 101 || p.0 == 1001)
        .unwrap_or(fields.len());
    let fields = &fields[..end];
    let mut content = String::new();
    for (_, part) in fields.iter().filter(|p| p.0 == 3) {
        content.push_str(part);
    }
    content.push_str(field(fields, 1).unwrap_or(""));
    plain_mtext(&content, limit)
}

fn layout_owner<'a>(rec: &Tags<'a>) -> Option<&'a str> {
    let mut group = false;
    for &(code, value) in rec {
        if code == 102 {
            group = value != "}";
        }
        if code == 330 && !group {
            return Some(value);
        }
    }
    None
}

fn model_space(rec: &Tags<'_>, model: Option<&str>, paper: Option<&str>) -> Result<bool, AppError> {
    if let Some(owner) = layout_owner(rec) {
        if Some(owner) == model {
            return Ok(true);
        }
        if Some(owner) == paper {
            return Ok(false);
        }
    }
    Ok(number(first(rec, 67).unwrap_or("0"))? == 0.)
}

fn collect(
    data: &Tags<'_>,
    blocks: bool,
    model: Option<&str>,
    paper: Option<&str>,
    out: &mut Evidence,
) -> Result<(), AppError> {
    let mut model_block = false;
    let mut iter = records(data).peekable();
    while let Some(rec) = iter.next() {
        if rec[0].0 != 0 {
            return Err(invalid());
        }
        let kind = rec[0].1;
        if kind == "BLOCK" {
            model_block = first(rec, 2).is_some_and(|name| {
                name.eq_ignore_ascii_case("*Model_Space")
                    || name.eq_ignore_ascii_case("$Model_Space")
            });
            continue;
        }
        if kind == "ENDBLK" {
            model_block = false;
            continue;
        }
        let included = if blocks {
            model_block
        } else {
            model_space(rec, model, paper)?
        };
        let mut fields = Map::new();
        match kind {
            "TEXT" | "MTEXT" if included => {
                fields.insert(
                    "raw_number".into(),
                    Value::from(label(
                        rec,
                        out.output.limit.saturating_sub(out.output.bytes.len()),
                    )?),
                );
            }
            "POLYLINE" => {
                while let Some(next) = iter.peek() {
                    match next[0].1 {
                        "VERTEX" => {
                            iter.next();
                        }
                        "SEQEND" => {
                            iter.next();
                            break;
                        }
                        _ => return Err(invalid()),
                    }
                }
                continue;
            }
            "INSERT" => {
                if number(first(rec, 66).unwrap_or("0"))? != 0. {
                    while let Some(next) = iter.peek() {
                        match next[0].1 {
                            "SEQEND" => {
                                iter.next();
                                break;
                            }
                            "ATTRIB" => {
                                if included {
                                    fields.insert(
                                        field(next, 2).unwrap_or("null").into(),
                                        Value::from(field(next, 1).unwrap_or("")),
                                    );
                                }
                                iter.next();
                            }
                            _ => return Err(invalid()),
                        }
                    }
                }
                if !included {
                    continue;
                }
            }
            _ => continue,
        }
        out.row(rec, fields)?;
    }
    Ok(())
}

pub(super) fn decode(bytes: &[u8], limit: usize) -> Result<Vec<u8>, AppError> {
    let (text, encoding) = text_input(bytes)?;
    let tags = read_tags(&text)?;
    let sections = sections(&tags)?;
    let mut model = None;
    let mut paper = None;
    for rec in records(sections.tables).filter(|r| r[0] == (0, "BLOCK_RECORD")) {
        let Some(name) = first(rec, 2) else { continue };
        if name.eq_ignore_ascii_case("*Model_Space") {
            model = first(rec, 5);
        }
        if name.eq_ignore_ascii_case("*Paper_Space") {
            paper = first(rec, 5);
        }
    }
    let mut evidence = Evidence {
        count: 0,
        output: Output::new(limit),
    };
    evidence.output.append(br#"{"rows":["#)?;
    collect(sections.blocks, true, model, paper, &mut evidence)?;
    collect(sections.entities, false, model, paper, &mut evidence)?;
    evidence.output.append(br#"],"encoding":"#)?;
    evidence.output.json(encoding)?;
    evidence.output.append(b"}")?;
    Ok(evidence.output.bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn drawing(entities: &str) -> String {
        format!("0\nSECTION\n2\nENTITIES\n{entities}0\nENDSEC\n0\nEOF\n")
    }

    #[test]
    fn labels_attributes_and_layout_selection_keep_native_coordinates() {
        let text = "0\nTEXT\n1\n0001\n10\n1.25\n20\n-4.5\n";
        let formatted = "0\nMTEXT\n100\nAcDbEntity\n100\nAcDbMText\n3\n{\\C1;Số}\n1\n\\P12\n";
        let block = "0\nINSERT\n66\n1\n10\n9\n20\n4\n0\nATTRIB\n2\nnumber\n1\n1A\n0\nATTRIB\n2\nnumber\n1\n2B\n0\nATTRIB\n2\n_x\n1\nshadow\n0\nSEQEND\n";
        let paper = "0\nTEXT\n67\n1\n1\nPAPER\n";
        let src = drawing(&[text, formatted, block, paper].concat());
        let data: Value = serde_json::from_slice(&decode(src.as_bytes(), 65536).unwrap()).unwrap();
        assert_eq!(
            data,
            json!({"encoding":"utf-8-sig","rows":[
                {"raw_number":"0001","_entity":"TEXT","_x":1.25,"_y":-4.5},
                {"raw_number":"Số\n12","_entity":"MTEXT","_x":0.0,"_y":0.0},
                {"number":"2B","_entity":"INSERT","_x":9.0,"_y":4.0}
            ]})
        );
    }

    #[test]
    fn text_codes_match_survey_labels_and_budget() {
        assert_eq!(
            plain_mtext(r"{\L12\l}/\S3^ 4; %%d\NA^IB", 64).unwrap(),
            "12/3^4 ° A\tB"
        );
        assert_eq!(plain_mtext(r"\S1/2", 64).unwrap(), r"1/2\S1/2");
        assert!(plain_mtext(r"\S123456789", 4).is_err());
        assert!(decode(drawing("0\nTEXT\n1\nlong label\n").as_bytes(), 15).is_err());
    }

    #[test]
    fn invalid_drawing_and_row_limit_return_distinct_import_errors() {
        for input in [
            "invalid".into(),
            drawing("0\nPOINT\n10\n5\n"),
            drawing("0\nINSERT\n66\n1\n0\nTEXT\n1\nlabel\n"),
        ] {
            assert!(matches!(
                decode(input.as_bytes(), 1024),
                Err(AppError::Validation {
                    code: "IMPORT_DXF",
                    ..
                })
            ));
        }
        let src = drawing(&"0\nTEXT\n1\n0\n".repeat(50_001));
        assert!(matches!(
            decode(src.as_bytes(), 8 * 1024 * 1024),
            Err(AppError::Validation {
                code: "IMPORT_ROW_LIMIT",
                ..
            })
        ));
    }
}
