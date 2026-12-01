//! E15 imports keep the original text, encoding and physical record positions.
use super::{
    export::{too_large, Output},
    import::text_input,
};
use ovg_core::AppError;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

const SEPARATORS: [char; 4] = [',', '\t', ';', '|'];
const FIELD_LIMIT: usize = 131_072;

struct Dialect {
    separator: char,
    quote: char,
    skip_space: bool,
    double_quote: bool,
}
impl Default for Dialect {
    fn default() -> Self {
        Self {
            separator: ',',
            quote: '"',
            skip_space: false,
            double_quote: true,
        }
    }
}

// Find the end of a quoted field for every possible start in one backward pass.
// The sample is capped at 8192 Unicode characters, as on existing imports.
fn closing_quotes(chars: &[char], quote: char) -> Vec<usize> {
    let end = chars.len();
    let mut closing = vec![end; end + 2];
    for i in (0..end).rev() {
        closing[i] = if chars[i] != quote {
            closing[i + 1]
        } else if chars.get(i + 1) == Some(&quote) {
            closing[i + 2]
        } else {
            i
        };
    }
    closing
}

fn frequency_separator(sample: &str) -> Option<(char, bool)> {
    let lines: Vec<_> = sample.split('\n').filter(|s| !s.is_empty()).collect();
    let mut counts: [_; 4] = std::array::from_fn(|_| BTreeMap::<usize, usize>::new());
    let mut consumed = 0;
    for chunk in lines.chunks(10) {
        consumed += chunk.len();
        for line in chunk {
            for (index, sep) in SEPARATORS.iter().enumerate() {
                *counts[index].entry(line.matches(*sep).count()).or_default() += 1;
            }
        }
        // Pick the most consistent nonzero count across lines. When several
        // candidates reach the same threshold the configured order wins.
        let mut best = None;
        let mut best_level = 0;
        for (index, histogram) in counts.iter().enumerate() {
            let (&width, &hits) = histogram.iter().max_by_key(|(_, n)| *n)?;
            let score = (2 * hits).saturating_sub(consumed) * 100 / consumed;
            if width > 0 && score >= 91 && score > best_level {
                best_level = score;
                best = Some(SEPARATORS[index]);
            }
        }
        if let Some(sep) = best {
            let first = lines[0];
            let spaced = first.matches(sep).count() == first.matches(&format!("{sep} ")).count();
            return Some((sep, spaced));
        }
    }
    None
}

#[derive(Default)]
struct Votes(Vec<(char, usize)>);
impl Votes {
    fn add(&mut self, c: char) {
        if let Some((_, hits)) = self.0.iter_mut().find(|(key, _)| *key == c) {
            *hits += 1;
        } else {
            self.0.push((c, 1));
        }
    }
    fn winner(&self) -> Option<(char, usize)> {
        self.0.iter().rev().copied().max_by_key(|(_, hits)| *hits)
    }
}

fn dialect(data: &str) -> Dialect {
    let sample = data
        .chars()
        .take(8192)
        .collect::<String>()
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let chars: Vec<_> = sample.chars().collect();
    let quotes = ['"', '\''];
    let ends = quotes.map(|q| closing_quotes(&chars, q));
    let mut selected_quote = '"';
    // In order of precedence: a quoted middle, first, last, or sole field.
    for pattern in 0..4 {
        let mut quote_hits = Votes::default();
        let mut sep_hits = Votes::default();
        let mut spaces = 0;
        let mut next_start = 0;
        for (i, &ch) in chars.iter().enumerate() {
            let Some(q) = quotes.iter().position(|&quote| quote == ch) else {
                continue;
            };
            let end = ends[q][i + 1];
            if end == chars.len() {
                continue;
            }
            let mut left = i;
            if left > 0 && chars[left - 1] == ' ' {
                left -= 1;
            }
            let start_line = i == 0 || chars[i - 1] == '\n';
            let left_sep = left.checked_sub(1).map(|n| chars[n]);
            let right = chars.get(end + 1).copied();
            let punctuation =
                |c: char| !c.is_alphanumeric() && !matches!(c, '\n' | '"' | '\'' | '_');
            let end_line = right.is_none() || right == Some('\n');
            let (start, after, sep, spaced) = match pattern {
                0 if left_sep.is_some_and(punctuation) && right == left_sep => {
                    (left - 1, end + 2, right, left < i)
                }
                1 if start_line && right.is_some_and(punctuation) => {
                    let space = chars.get(end + 2) == Some(&' ');
                    (i, end + 2 + usize::from(space), right, space)
                }
                2 if left_sep.is_some_and(punctuation) && end_line => {
                    (left - 1, end + 1, left_sep, left < i)
                }
                3 if start_line && end_line => (i, end + 1, None, false),
                _ => continue,
            };
            if start < next_start {
                continue;
            }
            next_start = after;
            quote_hits.add(ch);
            if let Some(s) = sep.filter(|c| SEPARATORS.contains(c)) {
                sep_hits.add(s);
            }
            spaces += usize::from(spaced);
        }
        if let Some((quote, _)) = quote_hits.winner() {
            selected_quote = quote;
            if let Some((separator, hits)) = sep_hits.winner() {
                let q = usize::from(quote == '\'');
                let mut doubled = false;
                for (i, &c) in chars.iter().enumerate() {
                    if c != quote {
                        continue;
                    }
                    let end = ends[q][i + 1];
                    if end == chars.len()
                        || chars
                            .get(end + 1)
                            .is_some_and(|&s| s != separator && s != '\n')
                    {
                        continue;
                    }
                    let mut start = i;
                    while start > 0 && chars[start - 1] == ' ' {
                        start -= 1;
                    }
                    if (start == 0
                        || matches!(chars[start - 1], '\n')
                        || chars[start - 1] == separator)
                        && chars[i + 1..end].contains(&quote)
                    {
                        doubled = true;
                        break;
                    }
                }
                return Dialect {
                    separator,
                    quote,
                    double_quote: doubled,
                    skip_space: hits == spaces,
                };
            }
            break;
        }
    }
    frequency_separator(&sample).map_or_else(Dialect::default, |(separator, skip_space)| Dialect {
        separator,
        skip_space,
        quote: selected_quote,
        double_quote: false,
    })
}

struct Records<'a> {
    chars: std::iter::Peekable<std::str::Chars<'a>>,
    dialect: Dialect,
    line: u32,
}

impl Records<'_> {
    fn next_row(&mut self) -> Result<Option<Vec<String>>, AppError> {
        if self.chars.peek().is_none() {
            return Ok(None);
        }
        let mut row = Vec::new();
        let mut field = String::new();
        let mut count = 0;
        let mut start = true;
        let mut quoted = false;
        let mut nonempty = false;
        while let Some(c) = self.chars.next() {
            if c == '\n' || c == '\r' {
                self.line += 1;
                let crlf = c == '\r' && self.chars.next_if_eq(&'\n').is_some();
                if !quoted {
                    if nonempty {
                        row.push(field);
                    }
                    return Ok(Some(row));
                }
                field.push(c);
                count += 1;
                if crlf {
                    field.push('\n');
                    count += 1;
                }
            } else if quoted && c == self.dialect.quote {
                if self.dialect.double_quote && self.chars.next_if_eq(&c).is_some() {
                    field.push(c);
                    count += 1;
                } else {
                    quoted = false;
                }
            } else if !quoted && c == self.dialect.separator {
                if row.len() >= super::LIMIT / std::mem::size_of::<Value>() {
                    return Err(too_large());
                }
                row.push(std::mem::take(&mut field));
                start = true;
                count = 0;
            } else if start && c == self.dialect.quote {
                start = false;
                quoted = true;
            } else if !start || !self.dialect.skip_space || c != ' ' {
                start = false;
                field.push(c);
                count += 1;
            }
            nonempty = true;
            if count > FIELD_LIMIT {
                return Err(AppError::validation(
                    "IMPORT_CSV",
                    "CSV field exceeds the character limit",
                ));
            }
        }
        row.push(field);
        Ok(Some(row))
    }
}

pub(super) fn decode(bytes: &[u8], limit: usize) -> Result<Vec<u8>, AppError> {
    let (text, encoding) = text_input(bytes)?;
    let mut reader = Records {
        dialect: dialect(&text),
        chars: text.chars().peekable(),
        line: 1,
    };
    let headers = reader
        .next_row()?
        .filter(|v| !v.is_empty())
        .ok_or_else(|| AppError::validation("IMPORT_HEADER", "CSV has no header"))?;
    let mut output = Output::new(limit);
    let mut numbers = Vec::new();
    output.append(br#"{"rows":["#)?;
    loop {
        let start = reader.line;
        let Some(mut fields) = reader.next_row()? else {
            break;
        };
        if fields.is_empty() {
            continue;
        }
        if numbers.len() == 50_000 {
            return Err(AppError::validation(
                "IMPORT_ROW_LIMIT",
                "too many import rows",
            ));
        }
        let mut row = Map::new();
        let extras = if fields.len() > headers.len() {
            Some(fields.split_off(headers.len()))
        } else {
            None
        };
        let mut cells = fields.into_iter();
        for header in &headers {
            row.insert(
                header.clone(),
                cells.next().map_or(Value::Null, Value::String),
            );
        }
        if let Some(extra) = extras {
            row.insert("None".into(), Value::from(extra));
        }
        if !numbers.is_empty() {
            output.append(b",")?;
        }
        output.json(row)?;
        numbers.push(start);
    }
    output.append(br#"],"encoding":"#)?;
    output.json(encoding)?;
    output.append(br#","row_numbers":"#)?;
    output.json(numbers)?;
    output.append(b"}")?;
    Ok(output.bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn result(bytes: &[u8]) -> Value {
        serde_json::from_slice(&decode(bytes, super::super::LIMIT).unwrap()).unwrap()
    }

    #[test]
    fn dialects_and_physical_lines_match_survey_files() {
        for separator in SEPARATORS {
            for quote in ['"', '\''] {
                let text=format!("\u{feff}number{separator}ref\r\n\r\n0017{separator}{quote}A{separator}B\r\nC{quote}{quote}D{quote}\r\n{separator}bad\r\n");
                let data = result(text.as_bytes());
                assert_eq!(data["encoding"], "utf-8-sig");
                assert_eq!(data["row_numbers"], json!([3, 5]));
                assert_eq!(
                    data["rows"],
                    json!([{"number":"0017","ref":format!("A{separator}B\r\nC{quote}D")},{"number":"","ref":"bad"}])
                );
            }
        }
    }

    #[test]
    fn legacy_text_ragged_records_and_duplicate_column_names() {
        let data = result(b"number,ref\n12,S\xf4ng\n17\n18,A,B,C\n");
        assert_eq!(data["encoding"], "cp1258");
        assert_eq!(
            data["rows"],
            json!([{"number":"12","ref":"Sông"},{"number":"17","ref":null},{"number":"18","ref":"A","None":["B","C"]}])
        );
        assert_eq!(
            result(b"x,x\n1,2\n3\n")["rows"],
            json!([{"x":"2"},{"x":null}])
        );
        assert_eq!(
            result(b"number, ref\n 0012,  A\n")["rows"],
            json!([{"number":"0012","ref":"A"}])
        );
    }

    #[test]
    fn rejects_empty_header_invalid_encoding_excess_rows_and_long_fields() {
        assert!(matches!(
            decode(b"\nno header", 1000),
            Err(AppError::Validation {
                code: "IMPORT_HEADER",
                ..
            })
        ));
        assert!(matches!(
            decode(b"n\n\x81", 1000),
            Err(AppError::Validation {
                code: "IMPORT_ENCODING",
                ..
            })
        ));
        assert!(matches!(
            decode(
                format!("n\n{}", "a".repeat(FIELD_LIMIT + 1)).as_bytes(),
                super::super::LIMIT
            ),
            Err(AppError::Validation {
                code: "IMPORT_CSV",
                ..
            })
        ));
        let limit = format!("n\n{}", "1\n".repeat(50_000));
        assert_eq!(
            result(limit.as_bytes())["rows"].as_array().unwrap().len(),
            50_000
        );
        assert!(matches!(
            decode((limit + "1").as_bytes(), super::super::LIMIT),
            Err(AppError::Validation {
                code: "IMPORT_ROW_LIMIT",
                ..
            })
        ));
        assert!(matches!(
            decode(b"number\n0017", 8),
            Err(AppError::Validation {
                code: "REPORT_SIZE_EXCEEDED",
                ..
            })
        ));
    }
}
