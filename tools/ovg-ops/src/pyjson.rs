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
    let mut parser = Parser {
        bytes: text.as_bytes(),
        pos: 0,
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
                            let ch = char::from_u32(code).unwrap_or('\u{FFFD}');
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

/// CPython `json.dumps(value, indent=2)`, without the trailing newline.
pub fn dumps(value: &J) -> String {
    let mut out = String::new();
    write_value(value, 0, &mut out);
    out
}

fn indent(level: usize, out: &mut String) {
    for _ in 0..level {
        out.push_str("  ");
    }
}

fn write_value(value: &J, level: usize, out: &mut String) {
    match value {
        J::Null => out.push_str("null"),
        J::Bool(true) => out.push_str("true"),
        J::Bool(false) => out.push_str("false"),
        J::Int(text) | J::Float(text) => out.push_str(text),
        J::Str(text) => quote(text, out),
        J::Arr(items) if items.is_empty() => out.push_str("[]"),
        J::Arr(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push('\n');
                indent(level + 1, out);
                write_value(item, level + 1, out);
            }
            out.push('\n');
            indent(level, out);
            out.push(']');
        }
        J::Obj(entries) if entries.is_empty() => out.push_str("{}"),
        J::Obj(entries) => {
            out.push('{');
            for (index, (key, item)) in entries.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push('\n');
                indent(level + 1, out);
                quote(key, out);
                out.push_str(": ");
                write_value(item, level + 1, out);
            }
            out.push('\n');
            indent(level, out);
            out.push('}');
        }
    }
}

fn quote(text: &str, out: &mut String) {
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
}
