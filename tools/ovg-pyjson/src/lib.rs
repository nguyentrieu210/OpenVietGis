//! Order-preserving JSON value whose text output matches CPython
//! `json.dumps(value, indent=2)` byte for byte (insertion order, `": "`,
//! `ensure_ascii=True`). Reading keeps object key order so a Rust tool can
//! re-emit exactly what the Python script it replaces wrote.
//!
//! shortcut: lone UTF-16 surrogate escapes decode to U+FFFD (Python keeps a
//! lone surrogate); non-integer numbers are kept verbatim and never re-derived.

use std::fmt::Write as _;

#[derive(Debug, Clone, PartialEq)]
pub enum J {
    Null,
    Bool(bool),
    /// Integer token, normalised like a CPython `int` repr.
    Int(String),
    /// Non-integer number kept as written; the tools never re-serialise one.
    Float(String),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

impl J {
    pub fn s(value: &str) -> J {
        J::Str(value.to_owned())
    }

    pub fn i(value: i64) -> J {
        J::Int(value.to_string())
    }

    pub fn obj(entries: Vec<(&str, J)>) -> J {
        J::Obj(
            entries
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect(),
        )
    }

    pub fn get(&self, key: &str) -> Option<&J> {
        match self {
            J::Obj(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            J::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&Vec<J>> {
        match self {
            J::Arr(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&Vec<(String, J)>> {
        match self {
            J::Obj(entries) => Some(entries),
            _ => None,
        }
    }

    /// Only a JSON integer; `true`, `1.0` and strings are not accepted.
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            J::Int(text) => text.parse().ok(),
            _ => None,
        }
    }

    pub fn is_true(&self) -> bool {
        matches!(self, J::Bool(true))
    }

    /// Python truthiness of the decoded value.
    pub fn truthy(&self) -> bool {
        match self {
            J::Null | J::Bool(false) => false,
            J::Bool(true) => true,
            J::Int(text) => text != "0",
            J::Float(text) => text.parse::<f64>().map(|f| f != 0.0).unwrap_or(true),
            J::Str(s) => !s.is_empty(),
            J::Arr(items) => !items.is_empty(),
            J::Obj(entries) => !entries.is_empty(),
        }
    }

    /// Keys of an object, or `None` when the value is not an object.
    pub fn keys(&self) -> Option<Vec<&str>> {
        self.as_object()
            .map(|entries| entries.iter().map(|(k, _)| k.as_str()).collect())
    }
}

/// Python `==` for decoded JSON: object comparison ignores key order.
pub fn same(a: &J, b: &J) -> bool {
    match (a, b) {
        (J::Obj(x), J::Obj(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.iter().any(|(k2, v2)| k == k2 && same(v, v2)))
        }
        (J::Arr(x), J::Arr(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q)),
        _ => a == b,
    }
}

const MAX_DEPTH: usize = 512;

pub fn parse(text: &str) -> Result<J, String> {
    parse_with(text, false)
}

/// [`parse`] for ports whose digests must follow `json.loads` more closely: the `NaN`,
/// `Infinity` and `-Infinity` literals decode to [`J::Float`] (the caller must reject
/// them) and a lone surrogate is an error starting `Lone surrogate`, never U+FFFD.
pub fn parse_cpython(text: &str) -> Result<J, String> {
    parse_with(text, true)
}

fn parse_with(text: &str, cpython: bool) -> Result<J, String> {
    let mut parser = Parser {
        bytes: text.as_bytes(),
        pos: 0,
        cpython,
    };
    parser.skip_ws();
    let value = parser.value(0)?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(format!("Extra data at offset {}", parser.pos));
    }
    Ok(value)
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
    cpython: bool,
}

impl Parser<'_> {
    fn skip_ws(&mut self) {
        while matches!(self.bytes.get(self.pos), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn err<T>(&self, message: &str) -> Result<T, String> {
        Err(format!("{message} at offset {}", self.pos))
    }

    fn literal(&mut self, word: &str, value: J) -> Result<J, String> {
        if self.bytes[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            Ok(value)
        } else {
            self.err("Expecting value")
        }
    }

    fn value(&mut self, depth: usize) -> Result<J, String> {
        if depth > MAX_DEPTH {
            return self.err("Nesting too deep");
        }
        match self.peek() {
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => Ok(J::Str(self.string()?)),
            Some(b't') => self.literal("true", J::Bool(true)),
            Some(b'f') => self.literal("false", J::Bool(false)),
            Some(b'n') => self.literal("null", J::Null),
            Some(b'N') if self.cpython => self.literal("NaN", J::Float("NaN".to_owned())),
            Some(b'I') if self.cpython => {
                self.literal("Infinity", J::Float("Infinity".to_owned()))
            }
            Some(b'-') if self.cpython && self.bytes[self.pos..].starts_with(b"-I") => {
                self.literal("-Infinity", J::Float("-Infinity".to_owned()))
            }
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => self.err("Expecting value"),
        }
    }

    fn object(&mut self, depth: usize) -> Result<J, String> {
        self.pos += 1;
        let mut entries: Vec<(String, J)> = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(J::Obj(entries));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return self.err("Expecting property name enclosed in double quotes");
            }
            let key = self.string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return self.err("Expecting ':' delimiter");
            }
            self.pos += 1;
            self.skip_ws();
            let value = self.value(depth + 1)?;
            // CPython keeps the first position and the last value of a duplicate key.
            match entries.iter_mut().find(|(k, _)| *k == key) {
                Some(slot) => slot.1 = value,
                None => entries.push((key, value)),
            }
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(J::Obj(entries));
                }
                _ => return self.err("Expecting ',' delimiter"),
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<J, String> {
        self.pos += 1;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(J::Arr(items));
        }
        loop {
            self.skip_ws();
            items.push(self.value(depth + 1)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(J::Arr(items));
                }
                _ => return self.err("Expecting ',' delimiter"),
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let Some(digits) = self.bytes.get(self.pos..self.pos + 4) else {
            return self.err("Invalid \\uXXXX escape");
        };
        let mut code = 0u32;
        for byte in digits {
            let digit = (*byte as char)
                .to_digit(16)
                .ok_or_else(|| format!("Invalid \\uXXXX escape at offset {}", self.pos))?;
            code = code * 16 + digit;
        }
        self.pos += 4;
        Ok(code)
    }

    fn string(&mut self) -> Result<String, String> {
        self.pos += 1;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let Some(byte) = self.peek() else {
                return self.err("Unterminated string");
            };
            self.pos += 1;
            match byte {
                b'"' => {
                    return String::from_utf8(out).map_err(|_| "Invalid UTF-8 in string".to_owned())
                }
                b'\\' => {
                    let Some(escape) = self.peek() else {
                        return self.err("Unterminated string");
                    };
                    self.pos += 1;
                    match escape {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let mut code = self.hex4()?;
                            if (0xD800..0xDC00).contains(&code)
                                && self.bytes[self.pos..].starts_with(b"\\u")
                            {
                                let saved = self.pos;
                                self.pos += 2;
                                let low = self.hex4()?;
                                if (0xDC00..0xE000).contains(&low) {
                                    code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                                } else {
                                    self.pos = saved;
                                }
                            }
                            let ch = match char::from_u32(code) {
                                Some(ch) => ch,
                                None if self.cpython => return self.err("Lone surrogate"),
                                None => '\u{FFFD}',
                            };
                            let mut buffer = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut buffer).as_bytes());
                        }
                        _ => return self.err("Invalid \\escape"),
                    }
                }
                0..=0x1f => return self.err("Invalid control character"),
                other => out.push(other),
            }
        }
    }

    fn number(&mut self) -> Result<J, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return self.err("Expecting value"),
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            let after = self.bytes.get(self.pos + 1).copied();
            if !matches!(after, Some(b'0'..=b'9')) {
                return self.err("Extra data");
            }
            is_float = true;
            self.pos += 1;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            let mut look = self.pos + 1;
            if matches!(self.bytes.get(look), Some(b'+' | b'-')) {
                look += 1;
            }
            if !matches!(self.bytes.get(look), Some(b'0'..=b'9')) {
                return self.err("Extra data");
            }
            is_float = true;
            self.pos = look;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let token = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| "Invalid number".to_owned())?;
        if is_float {
            Ok(J::Float(token.to_owned()))
        } else if token == "-0" {
            Ok(J::Int("0".to_owned()))
        } else {
            Ok(J::Int(token.to_owned()))
        }
    }
}

/// Output style of the CPython `json.dumps` call being reproduced.
#[derive(Clone, Copy)]
pub struct Format {
    /// `indent=2` (otherwise the compact `separators=(",", ":")`).
    pub indent: bool,
    /// `ensure_ascii`.
    pub ascii: bool,
    pub sort_keys: bool,
}

/// `json.dumps(value, indent=2)`.
pub const INDENT2: Format = Format {
    indent: true,
    ascii: true,
    sort_keys: false,
};
/// `json.dumps(value, indent=2, ensure_ascii=False)`.
pub const INDENT2_UTF8: Format = Format {
    indent: true,
    ascii: false,
    sort_keys: false,
};
/// `json.dumps(value, sort_keys=True, separators=(",", ":"))`.
pub const COMPACT_SORTED: Format = Format {
    indent: false,
    ascii: true,
    sort_keys: true,
};

/// CPython `json.dumps(value, indent=2)`, without the trailing newline.
pub fn dumps(value: &J) -> String {
    dumps_with(value, INDENT2)
}

pub fn dumps_with(value: &J, format: Format) -> String {
    let mut out = String::new();
    write_value(value, 0, format, &mut out);
    out
}

/// `repr(float(token))`, as `json.loads` followed by `json.dumps` would write it.
fn float_repr(token: &str) -> String {
    let Ok(value) = token.parse::<f64>() else {
        return token.to_owned();
    };
    if value.is_nan() {
        return "NaN".to_owned();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.to_owned();
    }
    if value == 0.0 {
        return if value.is_sign_negative() {
            "-0.0"
        } else {
            "0.0"
        }
        .to_owned();
    }
    let sign = if value < 0.0 { "-" } else { "" };
    let scientific = format!("{:e}", value.abs());
    let (mantissa, exponent) = scientific
        .split_once('e')
        .unwrap_or((scientific.as_str(), "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    if (-4..16).contains(&exponent) {
        if exponent >= 0 {
            let integer_len = exponent as usize + 1;
            if digits.len() <= integer_len {
                format!("{sign}{digits}{}.0", "0".repeat(integer_len - digits.len()))
            } else {
                format!(
                    "{sign}{}.{}",
                    &digits[..integer_len],
                    &digits[integer_len..]
                )
            }
        } else {
            format!("{sign}0.{}{digits}", "0".repeat((-exponent - 1) as usize))
        }
    } else {
        let mantissa = if digits.len() == 1 {
            digits
        } else {
            format!("{}.{}", &digits[..1], &digits[1..])
        };
        let exponent_sign = if exponent < 0 { '-' } else { '+' };
        format!("{sign}{mantissa}e{exponent_sign}{:02}", exponent.abs())
    }
}

fn newline_indent(level: usize, format: Format, out: &mut String) {
    if format.indent {
        out.push('\n');
        for _ in 0..level {
            out.push_str("  ");
        }
    }
}

fn write_value(value: &J, level: usize, format: Format, out: &mut String) {
    match value {
        J::Null => out.push_str("null"),
        J::Bool(true) => out.push_str("true"),
        J::Bool(false) => out.push_str("false"),
        J::Int(text) => out.push_str(text),
        J::Float(text) => out.push_str(&float_repr(text)),
        J::Str(text) => quote(text, format.ascii, out),
        J::Arr(items) if items.is_empty() => out.push_str("[]"),
        J::Arr(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                newline_indent(level + 1, format, out);
                write_value(item, level + 1, format, out);
            }
            newline_indent(level, format, out);
            out.push(']');
        }
        J::Obj(entries) if entries.is_empty() => out.push_str("{}"),
        J::Obj(entries) => {
            let mut ordered: Vec<&(String, J)> = entries.iter().collect();
            if format.sort_keys {
                ordered.sort_by(|a, b| a.0.cmp(&b.0));
            }
            out.push('{');
            for (index, (key, item)) in ordered.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                newline_indent(level + 1, format, out);
                quote(key, format.ascii, out);
                out.push_str(if format.indent { ": " } else { ":" });
                write_value(item, level + 1, format, out);
            }
            newline_indent(level, format, out);
            out.push('}');
        }
    }
}

fn quote(text: &str, ascii: bool, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(ch),
            other if !ascii && other >= ' ' => out.push(other),
            other => {
                let code = other as u32;
                if code < 0x10000 {
                    let _ = write!(out, "\\u{code:04x}");
                } else {
                    let adjusted = code - 0x10000;
                    let _ = write!(
                        out,
                        "\\u{:04x}\\u{:04x}",
                        0xD800 + (adjusted >> 10),
                        0xDC00 + (adjusted & 0x3FF)
                    );
                }
            }
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dumps_matches_cpython_indent_two() {
        let value = J::obj(vec![
            ("schema", J::i(1)),
            ("name", J::s("a\"b\u{e9}\u{1f600}")),
            ("list", J::Arr(vec![])),
            ("empty", J::Obj(vec![])),
            ("flag", J::Bool(false)),
            ("nested", J::obj(vec![("k", J::Null)])),
        ]);
        let expected = "{\n  \"schema\": 1,\n  \"name\": \"a\\\"b\\u00e9\\ud83d\\ude00\",\n  \"list\": [],\n  \"empty\": {},\n  \"flag\": false,\n  \"nested\": {\n    \"k\": null\n  }\n}";
        assert_eq!(dumps(&value), expected);
    }

    #[test]
    fn parse_keeps_key_order_and_last_duplicate_value() {
        let value = parse("{\"b\": 1, \"a\": [true, null, \"x\"], \"b\": 2}").unwrap();
        assert_eq!(value.keys().unwrap(), vec!["b", "a"]);
        assert_eq!(value.get("b").unwrap().as_i64(), Some(2));
    }

    #[test]
    fn parse_rejects_malformed_and_distinguishes_float_from_int() {
        assert!(parse("{\"a\": }").is_err());
        assert!(parse("[1,]").is_err());
        assert!(parse("1 2").is_err());
        assert_eq!(parse("1.0").unwrap().as_i64(), None);
        assert_eq!(parse("true").unwrap().as_i64(), None);
        assert_eq!(parse("-0").unwrap(), J::Int("0".into()));
    }

    #[test]
    fn parse_decodes_surrogate_pairs() {
        assert_eq!(parse("\"\\ud83d\\ude00\"").unwrap(), J::s("\u{1f600}"));
    }

    #[test]
    fn same_ignores_object_key_order() {
        let a = parse("{\"x\": 1, \"y\": {\"p\": 1, \"q\": 2}}").unwrap();
        let b = parse("{\"y\": {\"q\": 2, \"p\": 1}, \"x\": 1}").unwrap();
        assert!(same(&a, &b));
    }

    #[test]
    fn compact_sorted_matches_cpython_separators_and_key_order() {
        let value =
            parse("{\"b\": [1, 2.50, {\"z\": null, \"a\": \"\u{e9}\"}], \"a\": 1e16}").unwrap();
        assert_eq!(
            dumps_with(&value, COMPACT_SORTED),
            "{\"a\":1e+16,\"b\":[1,2.5,{\"a\":\"\\u00e9\",\"z\":null}]}"
        );
    }

    #[test]
    fn utf8_mode_keeps_non_ascii_but_escapes_controls() {
        let value = J::obj(vec![("k", J::s("\u{e9}\u{1}"))]);
        assert_eq!(
            dumps_with(&value, INDENT2_UTF8),
            "{\n  \"k\": \"\u{e9}\\u0001\"\n}"
        );
    }

    #[test]
    fn float_repr_follows_cpython() {
        for (token, expected) in [
            ("1.0", "1.0"),
            ("1e3", "1000.0"),
            ("0.00001", "1e-05"),
            ("0.0001", "0.0001"),
            ("123456789012345678.0", "1.2345678901234568e+17"),
            ("-2.5E-3", "-0.0025"),
            ("1e999", "Infinity"),
        ] {
            assert_eq!(float_repr(token), expected, "{token}");
        }
    }
}
