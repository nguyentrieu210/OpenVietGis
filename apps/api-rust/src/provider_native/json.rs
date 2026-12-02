//! CPython `json.loads(..., object_pairs_hook=_unique_object,
//! parse_constant=_reject_constant)` value model for untrusted provider and
//! operator-policy JSON: duplicate keys and NaN/Infinity are errors; integers
//! keep Python int identity (no f64 coercion); lone surrogate escapes are kept
//! as distinct, never-equal-to-valid-text strings.

/// Python `str`. Lone surrogate code units map to U+10F800..U+10FFFF with
/// `lone` set, so equality with any valid Unicode text is always false.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PyStr {
    pub s: String,
    pub lone: bool,
}

impl PyStr {
    pub fn is(&self, other: &str) -> bool {
        !self.lone && self.s == other
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum J {
    Null,
    Bool(bool),
    /// Python int that fits i128.
    Int(i128),
    /// Python int beyond i128 (at most 4300 digits, CPython's default limit),
    /// kept as its decimal text.
    BigInt(String),
    Float(f64),
    Str(PyStr),
    Arr(Vec<J>),
    Obj(Vec<(PyStr, J)>),
}

impl J {
    pub fn get(&self, key: &str) -> Option<&J> {
        match self {
            J::Obj(items) => items.iter().find(|(k, _)| k.is(key)).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn str(&self) -> Option<&PyStr> {
        match self {
            J::Str(s) => Some(s),
            _ => None,
        }
    }
    /// `type(x) is int` (bool excluded) that fits i128.
    pub fn int(&self) -> Option<i128> {
        match self {
            J::Int(v) => Some(*v),
            _ => None,
        }
    }
    pub fn is_str(&self, other: &str) -> bool {
        self.str().is_some_and(|s| s.is(other))
    }
}

// CPython 3.11-3.13 raise RecursionError between ~1000 and ~3000 nested
// containers depending on interpreter build; documented approximation.
const MAX_DEPTH: usize = 1000;
const MAX_INT_DIGITS: usize = 4300;

pub(super) fn parse(text: &str) -> Option<J> {
    let mut p = Parser {
        b: text.as_bytes(),
        text,
        i: 0,
    };
    p.ws();
    let value = p.value(0)?;
    p.ws();
    (p.i == p.b.len()).then_some(value)
}

/// Duplicate-key detection (Python dict semantics) over borrowed keys, linear:
/// a scan per key would be quadratic on a 512 KiB object with many keys.
fn unique_keys(items: &[(PyStr, J)]) -> bool {
    let mut seen = std::collections::HashSet::with_capacity(items.len());
    items.iter().all(|(key, _)| seen.insert(key))
}

struct Parser<'a> {
    b: &'a [u8],
    text: &'a str,
    i: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while matches!(self.b.get(self.i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.i += 1;
        }
    }
    fn lit(&mut self, word: &str) -> bool {
        if self.b[self.i..].starts_with(word.as_bytes()) {
            self.i += word.len();
            true
        } else {
            false
        }
    }
    fn value(&mut self, depth: usize) -> Option<J> {
        match *self.b.get(self.i)? {
            b'{' => self.object(depth + 1),
            b'[' => self.array(depth + 1),
            b'"' => self.string().map(J::Str),
            b'n' if self.lit("null") => Some(J::Null),
            b't' if self.lit("true") => Some(J::Bool(true)),
            b'f' if self.lit("false") => Some(J::Bool(false)),
            b'-' | b'0'..=b'9' => self.number(),
            // NaN, Infinity, -Infinity reach parse_constant, which rejects.
            _ => None,
        }
    }
    fn object(&mut self, depth: usize) -> Option<J> {
        if depth > MAX_DEPTH {
            return None;
        }
        self.i += 1;
        let mut items: Vec<(PyStr, J)> = Vec::new();
        self.ws();
        if self.b.get(self.i) == Some(&b'}') {
            self.i += 1;
            return Some(J::Obj(items));
        }
        loop {
            if self.b.get(self.i) != Some(&b'"') {
                return None;
            }
            let key = self.string()?;
            self.ws();
            if self.b.get(self.i) != Some(&b':') {
                return None;
            }
            self.i += 1;
            self.ws();
            let value = self.value(depth)?;
            items.push((key, value));
            self.ws();
            match self.b.get(self.i)? {
                b',' => {
                    self.i += 1;
                    self.ws();
                }
                b'}' => {
                    self.i += 1;
                    return unique_keys(&items).then_some(J::Obj(items));
                }
                _ => return None,
            }
        }
    }
    fn array(&mut self, depth: usize) -> Option<J> {
        if depth > MAX_DEPTH {
            return None;
        }
        self.i += 1;
        let mut items = Vec::new();
        self.ws();
        if self.b.get(self.i) == Some(&b']') {
            self.i += 1;
            return Some(J::Arr(items));
        }
        loop {
            items.push(self.value(depth)?);
            self.ws();
            match self.b.get(self.i)? {
                b',' => {
                    self.i += 1;
                    self.ws();
                }
                b']' => {
                    self.i += 1;
                    return Some(J::Arr(items));
                }
                _ => return None,
            }
        }
    }
    fn hex4(&self, at: usize) -> Option<u32> {
        let digits = self.b.get(at..at + 4)?;
        digits
            .iter()
            .try_fold(0u32, |acc, &d| Some(acc * 16 + char::from(d).to_digit(16)?))
    }
    fn string(&mut self) -> Option<PyStr> {
        self.i += 1;
        let mut out = PyStr {
            s: String::new(),
            lone: false,
        };
        loop {
            let start = self.i;
            while let Some(&c) = self.b.get(self.i) {
                if c == b'"' || c == b'\\' || c < 0x20 {
                    break;
                }
                self.i += 1;
            }
            out.s.push_str(self.text.get(start..self.i)?);
            match *self.b.get(self.i)? {
                b'"' => {
                    self.i += 1;
                    return Some(out);
                }
                b'\\' => {
                    let esc = *self.b.get(self.i + 1)?;
                    self.i += 2;
                    let c = match esc {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let mut unit = self.hex4(self.i)?;
                            self.i += 4;
                            if (0xD800..0xDC00).contains(&unit)
                                && self.b.get(self.i..self.i + 2) == Some(b"\\u")
                            {
                                let low = self.hex4(self.i + 2)?;
                                if (0xDC00..0xE000).contains(&low) {
                                    unit = 0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00);
                                    self.i += 6;
                                }
                            }
                            match char::from_u32(unit) {
                                Some(c) => c,
                                None => {
                                    out.lone = true;
                                    char::from_u32(0x10_F800 + unit - 0xD800)?
                                }
                            }
                        }
                        _ => return None,
                    };
                    out.s.push(c);
                }
                _ => return None, // raw control character (strict mode)
            }
        }
    }
    fn number(&mut self) -> Option<J> {
        let start = self.i;
        if self.b[self.i] == b'-' {
            self.i += 1;
        }
        match self.b.get(self.i)? {
            b'0' => self.i += 1,
            b'1'..=b'9' => {
                while self.b.get(self.i).is_some_and(u8::is_ascii_digit) {
                    self.i += 1;
                }
            }
            _ => return None,
        }
        let int_end = self.i;
        let mut float = false;
        if self.b.get(self.i) == Some(&b'.')
            && self.b.get(self.i + 1).is_some_and(u8::is_ascii_digit)
        {
            float = true;
            self.i += 1;
            while self.b.get(self.i).is_some_and(u8::is_ascii_digit) {
                self.i += 1;
            }
        }
        if matches!(self.b.get(self.i), Some(b'e' | b'E')) {
            let mut j = self.i + 1;
            if matches!(self.b.get(j), Some(b'+' | b'-')) {
                j += 1;
            }
            if self.b.get(j).is_some_and(u8::is_ascii_digit) {
                while self.b.get(j).is_some_and(u8::is_ascii_digit) {
                    j += 1;
                }
                float = true;
                self.i = j;
            }
        }
        let text = &self.text[start..self.i];
        if float {
            return text.parse::<f64>().ok().map(J::Float);
        }
        let digits = int_end - start - usize::from(self.b[start] == b'-');
        if digits > MAX_INT_DIGITS {
            return None;
        }
        Some(
            text.parse::<i128>()
                .map_or_else(|_| J::BigInt(text.to_owned()), J::Int),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_json_semantics() {
        assert_eq!(
            parse(" [1, -0, 1.5e2, 1e400] ").unwrap(),
            J::Arr(vec![
                J::Int(1),
                J::Int(0),
                J::Float(150.0),
                J::Float(f64::INFINITY)
            ])
        );
        assert_eq!(parse(&"9".repeat(60)).unwrap(), J::BigInt("9".repeat(60)));
        assert!(parse(&"9".repeat(4301)).is_none());
        for bad in [
            "NaN",
            "[Infinity]",
            "-Infinity",
            "{\"a\":1,\"a\":2}",
            "01",
            "1.",
            "[1,]",
            "\u{feff}[]",
            "\"\t\"",
            "[] x",
            "\"\\x\"",
        ] {
            assert!(parse(bad).is_none(), "{bad}");
        }
        let lone = parse("\"\\ud800\"").unwrap();
        assert!(lone.str().unwrap().lone && !lone.is_str("\u{10F800}"));
        assert!(parse("{\"\\ud800\":1,\"\\ud801\":2}").is_some());
        assert_eq!(
            parse("\"\\ud83d\\ude00\"").unwrap(),
            J::Str(PyStr {
                s: "\u{1F600}".into(),
                lone: false
            })
        );
        let deep = |n| format!("{}{}", "[".repeat(n), "]".repeat(n));
        assert!(parse(&deep(1000)).is_some() && parse(&deep(1001)).is_none());
    }
}
