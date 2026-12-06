//! dBASE III tables used by Shapefile: bounded reader, typed cells and a header writer.
use std::io::{self, Write};
use std::ops::Range;
use time::{Date, Month, OffsetDateTime};

/// Decode DBF text in one of the accepted code pages. `None` when the bytes are
/// not valid in that page, so the caller can report the row instead of guessing.
pub fn decode_text(bytes: &[u8], enc: &str) -> Option<String> {
    match enc {
        "utf-8" => std::str::from_utf8(bytes).ok().map(str::to_string),
        "latin-1" => Some(bytes.iter().map(|&b| char::from(b)).collect()),
        "windows-1258" | "cp1252" => {
            let viet = enc == "windows-1258";
            if bytes.iter().any(|b| {
                matches!(b, 0x81 | 0x8d | 0x8f | 0x90 | 0x9d)
                    || (viet && matches!(b, 0x8a | 0x8e | 0x9a | 0x9e))
            }) {
                return None;
            }
            let page = if viet {
                encoding_rs::WINDOWS_1258
            } else {
                encoding_rs::WINDOWS_1252
            };
            page.decode_without_bom_handling_and_without_replacement(bytes)
                .map(|s| s.into_owned())
        }
        _ => None,
    }
}

/// Accepted `.cpg` and declared encoding names.
pub fn normalize_encoding(raw: &str) -> Option<&'static str> {
    match raw.trim().to_lowercase().replace('_', "-").as_str() {
        "utf8" | "utf-8" | "utf-8-sig" | "65001" => Some("utf-8"),
        "windows-1258" | "cp1258" | "1258" => Some("windows-1258"),
        "windows-1252" | "cp1252" | "1252" => Some("cp1252"),
        "iso-8859-1" | "latin1" | "latin-1" => Some("latin-1"),
        _ => None,
    }
}

pub fn trim_pad(data: &[u8]) -> &[u8] {
    &data[..data
        .iter()
        .rposition(|b| !matches!(b, b' ' | 0))
        .map_or(0, |i| i + 1)]
}

pub struct RawColumn {
    pub name: String,
    pub span: Range<usize>,
    pub kind: u8,
    pub scale: u8,
}

/// Original DBF column names and record positions.
pub struct RawTable {
    pub count: usize,
    pub columns: Vec<RawColumn>,
    pub start: usize,
    pub stride: usize,
}
impl RawTable {
    pub fn open(data: &[u8], enc: &str) -> Option<Self> {
        let h = data.get(..32)?;
        let count = u32::from_le_bytes(h[4..8].try_into().ok()?) as usize;
        let start = u16::from_le_bytes(h[8..10].try_into().ok()?) as usize;
        let stride = u16::from_le_bytes(h[10..12].try_into().ok()?) as usize;
        if start < 33
            || (start - 33) % 32 != 0
            || data.get(start - 1) != Some(&13)
            || start.checked_add(stride.checked_mul(count)?)? > data.len()
        {
            return None;
        }
        let mut pos = 1;
        let mut columns = Vec::new();
        for desc in data[32..start - 1].chunks_exact(32) {
            let name = decode_text(trim_pad(&desc[..11]), enc)?;
            let kind = desc[11];
            let scale = desc[17];
            let end = pos + usize::from(desc[16]);
            let span = pos..end;
            pos = end;
            columns.push(RawColumn {
                name,
                span,
                kind,
                scale,
            });
        }
        (pos == stride).then_some(Self {
            count,
            start,
            stride,
            columns,
        })
    }
    pub fn records<'a>(&self, data: &'a [u8]) -> impl Iterator<Item = &'a [u8]> {
        data[self.start..]
            .chunks_exact(self.stride)
            .take(self.count)
    }
    pub fn row<'a>(&self, data: &'a [u8], i: usize) -> &'a [u8] {
        let start = self.start + self.stride * i;
        &data[start..start + self.stride]
    }
}

/// One decoded DBF cell before a host chooses its wire form.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Null,
    Bool(bool),
    /// Whole number from an `N`/`F` column with scale 0.
    Int(i64),
    /// Number from an `N`/`F` column with a scale.
    Num(f64),
    Text(String),
}

/// Decode one cell. Errors name the reason for the caller's finding.
pub fn cell(col: &RawColumn, row: &[u8], enc: &str) -> Result<Cell, &'static str> {
    let bytes = &row[col.span.clone()];
    match col.kind {
        b'L' => Ok(match bytes {
            b"Y" | b"y" | b"T" | b"t" | b"1" => Cell::Bool(true),
            b"N" | b"n" | b"F" | b"f" | b"0" => Cell::Bool(false),
            _ => Cell::Null,
        }),
        b'N' | b'F' => {
            let prefix = bytes.split(|&b| b == 0).next().unwrap_or_default();
            let raw = std::str::from_utf8(prefix)
                .unwrap_or("")
                .trim_matches('*')
                .trim();
            if col.scale == 0 {
                if let Ok(v) = raw.parse::<i64>() {
                    return Ok(Cell::Int(v));
                }
            }
            let Ok(num) = raw.parse::<f64>() else {
                return Ok(Cell::Null);
            };
            if !num.is_finite() {
                return Err("Non-finite or out-of-range numeric value.");
            }
            if col.scale == 0 {
                if num < i64::MIN as f64 || num >= -(i64::MIN as f64) {
                    return Err("Integer is outside the supported range.");
                }
                return Ok(Cell::Int(num as i64));
            }
            Ok(Cell::Num(num))
        }
        b'D' => {
            if bytes.iter().all(|b| matches!(b, 0 | b' ' | b'0')) {
                return Ok(Cell::Null);
            }
            let raw = std::str::from_utf8(bytes).map_err(|_| "Invalid DBF date.")?;
            Ok(Cell::Text(iso_date(raw).unwrap_or_else(|| raw.to_string())))
        }
        _ => decode_text(trim_pad(bytes), enc)
            .map(Cell::Text)
            .ok_or("Invalid DBF text encoding."),
    }
}

/// A real date in chrono's `%Y%m%d` as `YYYY-MM-DD`: each field skips leading
/// whitespace and takes up to 4 (year) or 2 digits.
fn iso_date(raw: &str) -> Option<String> {
    // shortcut: chrono also took a signed year (`+12026...`); DBF never writes one.
    let mut rest = raw;
    let mut parts = [0u32; 3];
    for (part, width) in parts.iter_mut().zip([4, 2, 2]) {
        rest = rest.trim_start();
        let digits = rest
            .bytes()
            .take(width)
            .take_while(u8::is_ascii_digit)
            .count();
        if digits == 0 {
            return None;
        }
        *part = rest[..digits].parse().ok()?;
        rest = &rest[digits..];
    }
    if !rest.is_empty() {
        return None;
    }
    let [year, month, day] = parts;
    let month = Month::try_from(u8::try_from(month).ok()?).ok()?;
    let date =
        Date::from_calendar_date(i32::try_from(year).ok()?, month, u8::try_from(day).ok()?).ok()?;
    Some(format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    ))
}

/// Longest prefix of `text` within `width` bytes that ends on a character boundary.
pub fn utf8_prefix(text: &str, width: usize) -> &str {
    let mut n = text.len().min(width);
    while !text.is_char_boundary(n) {
        n -= 1;
    }
    &text[..n]
}

/// dBASE III header: `(name, kind, width, scale)` per column.
pub fn header<'a>(
    out: &mut impl Write,
    columns: impl ExactSizeIterator<Item = (&'a str, u8, u8, u8)> + Clone,
    count: usize,
) -> io::Result<()> {
    let header_len =
        u16::try_from(33 + 32 * columns.len()).map_err(|_| io::ErrorKind::InvalidInput)?;
    let record_len = u16::try_from(
        1 + columns
            .clone()
            .map(|(_, _, width, _)| usize::from(width))
            .sum::<usize>(),
    )
    .map_err(|_| io::ErrorKind::InvalidInput)?;
    let count = u32::try_from(count).map_err(|_| io::ErrorKind::InvalidInput)?;
    let now = OffsetDateTime::now_utc();
    let mut header = [0; 32];
    header[..4].copy_from_slice(&[
        3,
        (now.year() - 1900) as u8,
        u8::from(now.month()),
        now.day(),
    ]);
    header[4..8].copy_from_slice(&count.to_le_bytes());
    header[8..10].copy_from_slice(&header_len.to_le_bytes());
    header[10..12].copy_from_slice(&record_len.to_le_bytes());
    out.write_all(&header)?;
    for (name, kind, width, scale) in columns {
        let mut descriptor = [0; 32];
        if name.len() > 10 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        descriptor[..name.len()].copy_from_slice(name.as_bytes());
        descriptor[11] = kind;
        descriptor[16] = width;
        descriptor[17] = scale;
        out.write_all(&descriptor)?;
    }
    out.write_all(&[0x0d])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_normalize_like_chrono() {
        assert_eq!(iso_date("20261206").as_deref(), Some("2026-12-06"));
        assert_eq!(iso_date("00000101").as_deref(), Some("0000-01-01"));
        assert_eq!(iso_date("20240229").as_deref(), Some("2024-02-29"));
        assert_eq!(iso_date("2026126").as_deref(), Some("2026-12-06"));
        assert_eq!(iso_date("2026 1 6").as_deref(), Some("2026-01-06"));
        assert_eq!(iso_date(" 20261206").as_deref(), Some("2026-12-06"));
        for bad in [
            "20260229",
            "20261306",
            "20261200",
            "2026120a",
            "20261206 ",
            "2026",
            "",
        ] {
            assert_eq!(iso_date(bad), None, "{bad}");
        }
    }

    #[test]
    fn code_pages_reject_undefined_bytes() {
        assert_eq!(decode_text(&[0x8a], "windows-1258"), None);
        assert_eq!(decode_text(&[0x80], "latin-1").unwrap(), "\u{80}");
        assert_eq!(decode_text(&[0x80], "cp1252").unwrap(), "€");
        assert_eq!(decode_text(&[0xd0], "windows-1258").unwrap(), "Đ");
        assert_eq!(normalize_encoding(" UTF_8 "), Some("utf-8"));
        assert_eq!(normalize_encoding("tcvn3"), None);
    }

    #[test]
    fn numeric_and_logical_cells() {
        let col = |kind, scale| RawColumn {
            name: "a".into(),
            span: 0..6,
            kind,
            scale,
        };
        assert_eq!(cell(&col(b'N', 0), b"    42", "utf-8"), Ok(Cell::Int(42)));
        assert_eq!(cell(&col(b'N', 2), b"  1.50", "utf-8"), Ok(Cell::Num(1.5)));
        assert_eq!(cell(&col(b'N', 0), b"******", "utf-8"), Ok(Cell::Null));
        assert_eq!(cell(&col(b'D', 0), b"      ", "utf-8"), Ok(Cell::Null));
        assert_eq!(
            cell(&col(b'C', 0), b"ab    ", "utf-8"),
            Ok(Cell::Text("ab".into()))
        );
        assert!(cell(&col(b'C', 0), b"\xff     ", "utf-8").is_err());
    }
}
