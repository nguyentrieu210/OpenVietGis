//! SPEC 092 shared expression language: the server half of
//! `apps/frontend/src/symbology/label-expr.ts`. Both implementations are pinned
//! by `contracts/expressions/cases.json`; change them together.
//!
//! QGIS-like syntax: `"field"`, `'text'`, numbers, `$area`-style geometry
//! variables, `+ - * / % ||`, comparisons, `AND OR NOT`, `IS [NOT] NULL`,
//! `[NOT] IN (...)`, `CASE WHEN .. THEN .. [ELSE ..] END` and a fixed function
//! list. No code execution, bounded size, depth and text length.

use std::collections::BTreeMap;

use serde_json::{Map, Value as Json};
use time::{Date, Month};

use crate::timestamp::{SecondsFormat, Timestamp};

const MAX_CHARS: usize = 500;
const MAX_TOKENS: usize = 160;
const MAX_NODES: usize = 160;
const MAX_DEPTH: usize = 24;
const MAX_TEXT: usize = 4096;
const DAY_MS: i64 = 86_400_000;

/// Geometry variables (without `$`). Planar values are in the layer CRS units,
/// except for geographic EPSG:4326 layers where they are ellipsoidal metres.
pub const GEOMETRY_VARIABLES: &[&str] = &[
    "area",
    "length",
    "perimeter",
    "x",
    "y",
    "centroid_x",
    "centroid_y",
    "area_ellipsoid",
    "length_ellipsoid",
    "perimeter_ellipsoid",
];

/// `[min, max]` argument counts.
const FUNCTIONS: &[(&str, usize, usize)] = &[
    ("upper", 1, 1),
    ("lower", 1, 1),
    ("length", 1, 1),
    ("trim", 1, 1),
    ("to_string", 1, 1),
    ("to_real", 1, 1),
    ("round", 1, 2),
    ("abs", 1, 1),
    ("coalesce", 2, 12),
    ("concat", 1, 12),
    ("if", 3, 3),
    ("nullif", 2, 2),
    ("substr", 2, 3),
    ("left", 2, 2),
    ("right", 2, 2),
    ("replace", 3, 3),
    ("strpos", 2, 2),
    ("format", 1, 10),
    ("floor", 1, 1),
    ("ceil", 1, 1),
    ("sqrt", 1, 1),
    ("power", 2, 2),
    ("min", 1, 12),
    ("max", 1, 12),
    ("now", 0, 0),
    ("year", 1, 1),
    ("month", 1, 1),
    ("day", 1, 1),
    ("hour", 1, 1),
    ("minute", 1, 1),
    ("second", 1, 1),
    ("format_date", 2, 2),
    ("add_days", 2, 2),
    ("days_between", 2, 2),
];

fn precedence(op: &str) -> Option<u8> {
    Some(match op {
        "OR" => 1,
        "AND" => 2,
        "=" | "!=" | "<>" | "<" | ">" | "<=" | ">=" | "IS" | "IN" => 3,
        "||" => 4,
        "+" | "-" => 5,
        "*" | "/" | "%" => 6,
        _ => return None,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Num(f64),
    Text(String),
}

impl Value {
    #[must_use]
    pub fn to_json(&self) -> Json {
        match self {
            Self::Null => Json::Null,
            Self::Bool(b) => Json::Bool(*b),
            Self::Num(n) => serde_json::Number::from_f64(*n).map_or(Json::Null, Json::Number),
            Self::Text(s) => Json::String(s.clone()),
        }
    }

    fn from_json(value: Option<&Json>) -> Self {
        match value {
            Some(Json::Bool(b)) => Self::Bool(*b),
            Some(Json::String(s)) => Self::Text(s.clone()),
            Some(Json::Number(n)) => n
                .as_f64()
                .filter(|f| f.is_finite())
                .map_or(Self::Null, Self::Num),
            _ => Self::Null,
        }
    }

    fn kind(&self) -> u8 {
        match self {
            Self::Null => 0,
            Self::Bool(_) => 1,
            Self::Num(_) => 2,
            Self::Text(_) => 3,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExprError(pub String);

impl std::fmt::Display for ExprError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ExprError {}

fn fail<T>(message: impl Into<String>) -> Result<T, ExprError> {
    Err(ExprError(message.into()))
}

#[derive(Clone, Debug)]
pub enum Ast {
    Literal(Value),
    Field(String),
    Var(String),
    Unary(String, Box<Ast>),
    Binary(String, Box<Ast>, Box<Ast>),
    Call(String, Vec<Ast>),
    Case(Vec<(Ast, Ast)>, Option<Box<Ast>>),
    In(Box<Ast>, Vec<Ast>, bool),
}

impl Ast {
    /// True when evaluation needs geometry metrics.
    #[must_use]
    pub fn uses_geometry(&self) -> bool {
        match self {
            Self::Var(_) => true,
            Self::Literal(_) | Self::Field(_) => false,
            Self::Unary(_, a) => a.uses_geometry(),
            Self::Binary(_, a, b) => a.uses_geometry() || b.uses_geometry(),
            Self::Call(_, args) => args.iter().any(Self::uses_geometry),
            Self::Case(branches, other) => {
                branches
                    .iter()
                    .any(|(c, v)| c.uses_geometry() || v.uses_geometry())
                    || other.as_ref().is_some_and(|o| o.uses_geometry())
            }
            Self::In(a, list, _) => a.uses_geometry() || list.iter().any(Self::uses_geometry),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Field,
    Str,
    Number,
    Word,
    Var,
    Symbol,
    Eof,
}

struct Token {
    kind: Kind,
    text: String,
}

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

fn scan_number(rest: &[char]) -> usize {
    let digits = |from: usize| {
        rest[from..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .count()
    };
    let mut i = digits(0);
    if i > 0 {
        if rest.get(i) == Some(&'.') {
            i += 1 + digits(i + 1);
        }
    } else if rest.first() == Some(&'.') && digits(1) > 0 {
        i = 1 + digits(1);
    } else {
        return 0;
    }
    if matches!(rest.get(i), Some('e' | 'E')) {
        let sign = usize::from(matches!(rest.get(i + 1), Some('+' | '-')));
        let exp = digits(i + 1 + sign);
        if exp > 0 {
            i += 1 + sign + exp;
        }
    }
    i
}

fn scan_word(rest: &[char]) -> usize {
    match rest.first() {
        Some(c) if c.is_ascii_alphabetic() || *c == '_' => rest
            .iter()
            .take_while(|c| c.is_ascii_alphanumeric() || **c == '_')
            .count(),
        _ => 0,
    }
}

fn tokens(source: &str) -> Result<Vec<Token>, ExprError> {
    if utf16_len(source) > MAX_CHARS {
        return fail("Biểu thức tối đa 500 ký tự.");
    }
    let chars: Vec<char> = source.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch == '\'' || ch == '"' {
            let mut s = String::new();
            let mut closed = false;
            i += 1;
            while i < chars.len() {
                let c = chars[i];
                i += 1;
                if c == ch {
                    if chars.get(i) == Some(&ch) {
                        s.push(ch);
                        i += 1;
                        continue;
                    }
                    closed = true;
                    break;
                }
                s.push(c);
            }
            if !closed {
                return fail("Chuỗi hoặc tên trường chưa đóng.");
            }
            out.push(Token {
                kind: if ch == '\'' { Kind::Str } else { Kind::Field },
                text: s,
            });
        } else {
            let rest = &chars[i..];
            let (kind, len) = match (scan_number(rest), scan_word(rest)) {
                (n, _) if n > 0 => (Kind::Number, n),
                (_, w) if w > 0 => (Kind::Word, w),
                _ if ch == '$' && scan_word(&rest[1..]) > 0 => {
                    (Kind::Var, 1 + scan_word(&rest[1..]))
                }
                _ => {
                    let two: String = rest.iter().take(2).collect();
                    if ["||", "<=", ">=", "<>", "!="].contains(&two.as_str()) {
                        (Kind::Symbol, 2)
                    } else if "()+-*/%,=<>".contains(ch) {
                        (Kind::Symbol, 1)
                    } else {
                        return fail(format!("Ký tự không hỗ trợ: {ch}"));
                    }
                }
            };
            out.push(Token {
                kind,
                text: rest[..len].iter().collect(),
            });
            i += len;
        }
        if out.len() > MAX_TOKENS {
            return fail("Biểu thức quá phức tạp.");
        }
    }
    out.push(Token {
        kind: Kind::Eof,
        text: String::new(),
    });
    Ok(out)
}

struct Parser<'a> {
    ts: Vec<Token>,
    i: usize,
    nodes: usize,
    fields: Option<&'a [String]>,
}

fn word(t: &Token) -> String {
    match t.kind {
        Kind::Word => t.text.to_uppercase(),
        Kind::Symbol => t.text.clone(),
        _ => String::new(),
    }
}

impl Parser<'_> {
    fn peek(&self) -> &Token {
        self.ts
            .get(self.i)
            .unwrap_or_else(|| &self.ts[self.ts.len() - 1])
    }

    fn take(&mut self) -> usize {
        let at = self.i.min(self.ts.len() - 1);
        self.i += 1;
        at
    }

    fn consume(&mut self, s: &str) -> bool {
        if word(self.peek()) == s {
            self.take();
            true
        } else {
            false
        }
    }

    fn need(&mut self, s: &str) -> Result<(), ExprError> {
        if self.consume(s) {
            Ok(())
        } else {
            fail(format!("Thiếu {s}"))
        }
    }

    fn list(&mut self, max: usize, name: &str, depth: usize) -> Result<Vec<Ast>, ExprError> {
        self.need("(")?;
        let mut args = Vec::new();
        if !self.consume(")") {
            loop {
                if args.len() >= max {
                    return fail(format!("Quá nhiều tham số: {name}"));
                }
                args.push(self.expression(1, depth + 1)?);
                if !self.consume(",") {
                    break;
                }
            }
            self.need(")")?;
        }
        Ok(args)
    }

    fn expression(&mut self, min: u8, depth: usize) -> Result<Ast, ExprError> {
        self.nodes += 1;
        if depth > MAX_DEPTH || self.nodes > MAX_NODES {
            return fail("Biểu thức quá sâu.");
        }
        let at = self.take();
        let (kind, text) = (self.ts[at].kind, self.ts[at].text.clone());
        let op = word(&self.ts[at]);
        let mut left = if op == "(" {
            let inner = self.expression(1, depth + 1)?;
            self.need(")")?;
            inner
        } else if op == "+" || op == "-" || op == "NOT" {
            let level = if op == "NOT" { 3 } else { 7 };
            Ast::Unary(op, Box::new(self.expression(level, depth + 1)?))
        } else if kind == Kind::Number {
            match text.parse::<f64>() {
                Ok(v) if v.is_finite() => Ast::Literal(Value::Num(v)),
                _ => return fail("Số ngoài phạm vi."),
            }
        } else if kind == Kind::Str {
            Ast::Literal(Value::Text(text))
        } else if kind == Kind::Field {
            if self.fields.is_some_and(|f| !f.contains(&text)) {
                return fail(format!("Trường không tồn tại: {text}"));
            }
            Ast::Field(text)
        } else if kind == Kind::Var {
            let name = text[1..].to_lowercase();
            if !GEOMETRY_VARIABLES.contains(&name.as_str()) {
                return fail(format!("Biến không hỗ trợ: {text}"));
            }
            Ast::Var(name)
        } else if matches!(op.as_str(), "NULL" | "TRUE" | "FALSE") {
            Ast::Literal(match op.as_str() {
                "NULL" => Value::Null,
                other => Value::Bool(other == "TRUE"),
            })
        } else if op == "CASE" {
            let mut branches = Vec::new();
            while self.consume("WHEN") {
                let condition = self.expression(1, depth + 1)?;
                self.need("THEN")?;
                branches.push((condition, self.expression(1, depth + 1)?));
            }
            if branches.is_empty() {
                return fail("Thiếu WHEN");
            }
            let other = if self.consume("ELSE") {
                Some(Box::new(self.expression(1, depth + 1)?))
            } else {
                None
            };
            self.need("END")?;
            Ast::Case(branches, other)
        } else if kind == Kind::Word {
            let name = text.to_lowercase();
            let Some(&(_, lo, hi)) = FUNCTIONS.iter().find(|f| f.0 == name) else {
                return fail(format!("Hàm không hỗ trợ: {name}"));
            };
            let args = self.list(hi, &name, depth)?;
            if args.len() < lo {
                return fail(format!("Thiếu tham số: {name}"));
            }
            Ast::Call(name, args)
        } else {
            return fail("Thiếu toán hạng.");
        };
        loop {
            let mut p = word(self.peek());
            let negated = p == "NOT" && self.ts.get(self.i + 1).is_some_and(|t| word(t) == "IN");
            if negated {
                p = "IN".to_owned();
            }
            let Some(level) = precedence(&p) else { break };
            if level < min {
                break;
            }
            self.take();
            if negated {
                self.take();
            }
            self.nodes += 1;
            if self.nodes > MAX_NODES {
                return fail("Biểu thức quá phức tạp.");
            }
            if p == "IS" {
                let not = self.consume("NOT");
                self.need("NULL")?;
                let op = if not { "IS NOT NULL" } else { "IS NULL" };
                left = Ast::Unary(op.to_owned(), Box::new(left));
                continue;
            }
            if p == "IN" {
                let list = self.list(64, "IN", depth)?;
                if list.is_empty() {
                    return fail("Thiếu tham số: IN");
                }
                left = Ast::In(Box::new(left), list, negated);
                continue;
            }
            let right = self.expression(level + 1, depth + 1)?;
            left = Ast::Binary(p, Box::new(left), Box::new(right));
        }
        Ok(left)
    }
}

/// Parse with an optional list of known field IDs (unknown fields are refused).
pub fn parse(source: &str, fields: Option<&[String]>) -> Result<Ast, ExprError> {
    let mut parser = Parser {
        ts: tokens(source)?,
        i: 0,
        nodes: 0,
        fields,
    };
    let ast = parser.expression(1, 0)?;
    if parser.peek().kind != Kind::Eof {
        return fail(format!("Ký hiệu thừa: {}", parser.peek().text));
    }
    Ok(ast)
}

/// Evaluation inputs. `geometry: None` refuses `$` variables; a missing key is NULL.
pub struct Context<'a> {
    pub attrs: &'a Map<String, Json>,
    pub geometry: Option<&'a BTreeMap<String, f64>>,
    /// RFC3339 `now()`; the server passes its commit time.
    pub now: Option<&'a str>,
}

fn numeric(x: &Value) -> Result<f64, ExprError> {
    match x {
        Value::Num(n) => Ok(*n),
        _ => fail("Cần toán hạng số; dùng to_real nếu trường là text."),
    }
}

fn boolean(x: &Value) -> Result<Option<bool>, ExprError> {
    match x {
        Value::Null => Ok(None),
        Value::Bool(b) => Ok(Some(*b)),
        _ => fail("Cần biểu thức boolean."),
    }
}

fn checked(n: f64) -> Result<Value, ExprError> {
    if n.is_finite() {
        Ok(Value::Num(n))
    } else {
        fail("Kết quả số không hữu hạn.")
    }
}

fn bounded(s: String) -> Result<Value, ExprError> {
    if utf16_len(&s) > MAX_TEXT {
        fail("Kết quả text quá dài.")
    } else {
        Ok(Value::Text(s))
    }
}

/// JavaScript `String(number)`.
#[must_use]
pub fn js_number(n: f64) -> String {
    if n == 0.0 {
        return "0".to_owned();
    }
    if n.abs() >= 1e21 || n.abs() < 1e-6 {
        let s = format!("{n:e}");
        return match s.split_once('e') {
            Some((m, e)) if !e.starts_with('-') => format!("{m}e+{e}"),
            _ => s,
        };
    }
    format!("{n}")
}

fn text(x: &Value) -> String {
    match x {
        Value::Null => String::new(),
        Value::Bool(b) => b.to_string(),
        Value::Num(n) => js_number(*n),
        Value::Text(s) => s.clone(),
    }
}

/// `Number(x.toFixed(digits))`: round half away from zero on the exact binary value.
fn js_round(x: f64, digits: usize) -> f64 {
    if x.abs() >= 1e21 {
        return x;
    }
    let exact = format!("{:.60}", x.abs());
    let (whole, frac) = exact.split_once('.').unwrap_or((&exact, ""));
    let mut kept: Vec<u8> = format!("{whole}{}", &frac[..digits]).into_bytes();
    if frac.as_bytes()[digits] >= b'5' {
        let mut i = kept.len();
        loop {
            if i == 0 {
                kept.insert(0, b'1');
                break;
            }
            i -= 1;
            if kept[i] == b'9' {
                kept[i] = b'0';
            } else {
                kept[i] += 1;
                break;
            }
        }
    }
    let digits_str = String::from_utf8(kept).unwrap_or_default();
    let split = digits_str.len() - digits;
    let value: f64 = format!("{}.{}0", &digits_str[..split], &digits_str[split..])
        .parse()
        .unwrap_or(f64::NAN);
    if x < 0.0 {
        -value
    } else {
        value
    }
}

fn integer(x: &Value, message: &str) -> Result<i64, ExprError> {
    match x {
        Value::Num(n) if n.fract() == 0.0 && n.abs() <= 9_007_199_254_740_991.0 => Ok(*n as i64),
        _ => fail(message),
    }
}

/// Strict RFC3339 with offset, as `attribute-value.ts` accepts it.
struct Stamp {
    parts: [u32; 6],
    epoch_ms: i64,
}

fn stamp(x: &Value) -> Result<Stamp, ExprError> {
    let bad = || ExprError("Cần ngày giờ RFC3339 có múi giờ.".to_owned());
    let Value::Text(s) = x else { return Err(bad()) };
    let b = s.as_bytes();
    let digit_run = |from: usize, len: usize| -> Option<u32> {
        let part = b.get(from..from + len)?;
        part.iter()
            .all(u8::is_ascii_digit)
            .then(|| part.iter().fold(0, |n, d| n * 10 + u32::from(d - b'0')))
    };
    let sep = |at: usize, c: u8| b.get(at) == Some(&c);
    let ok = sep(4, b'-') && sep(7, b'-') && sep(10, b'T') && sep(13, b':') && sep(16, b':');
    let fields = [
        digit_run(0, 4),
        digit_run(5, 2),
        digit_run(8, 2),
        digit_run(11, 2),
        digit_run(14, 2),
        digit_run(17, 2),
    ];
    if !ok || fields.iter().any(Option::is_none) {
        return Err(bad());
    }
    let parts = fields.map(Option::unwrap_or_default);
    let mut i = 19;
    if sep(i, b'.') {
        let n = b[i + 1..].iter().take_while(|d| d.is_ascii_digit()).count();
        if n == 0 {
            return Err(bad());
        }
        i += 1 + n;
    }
    let rest = &s[i..];
    let offset_minutes: i64 = if rest == "Z" {
        0
    } else {
        let rb = rest.as_bytes();
        let (Some(h), Some(m)) = (digit_run(i + 1, 2), digit_run(i + 4, 2)) else {
            return Err(bad());
        };
        if rb.len() != 6 || !matches!(rb[0], b'+' | b'-') || rb[3] != b':' {
            return Err(bad());
        }
        let total = i64::from(h * 60 + m);
        if rb[0] == b'-' {
            -total
        } else {
            total
        }
    };
    let date = Month::try_from(parts[1] as u8)
        .ok()
        .and_then(|month| Date::from_calendar_date(parts[0] as i32, month, parts[2] as u8).ok());
    let (Some(date), true) = (date, parts[3] <= 23 && parts[4] <= 59 && parts[5] <= 59) else {
        return Err(bad());
    };
    let naive = date
        .with_hms(parts[3] as u8, parts[4] as u8, parts[5] as u8)
        .map_err(|_| bad())?;
    let frac_ms: i64 = if sep(19, b'.') {
        let digits: String = s[20..i].chars().chain("000".chars()).take(3).collect();
        digits.parse().unwrap_or(0)
    } else {
        0
    };
    let epoch_ms = naive.assume_utc().unix_timestamp() * 1000 + frac_ms - offset_minutes * 60_000;
    Ok(Stamp { parts, epoch_ms })
}

fn iso_utc(ms: i64) -> Result<Value, ExprError> {
    let Some(at) = Timestamp::from_unix_millis(ms).filter(|t| (0..=9999).contains(&t.year()))
    else {
        return fail("Ngày ngoài phạm vi.");
    };
    Ok(Value::Text(at.to_rfc3339_opts(SecondsFormat::Secs, true)))
}

#[must_use]
pub fn now_rfc3339(now: Timestamp) -> String {
    now.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn format_date(parts: &[u32; 6], pattern: &str) -> String {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(c) = rest.chars().next() {
        let token = ["yyyy", "MM", "dd", "HH", "mm", "ss"]
            .iter()
            .position(|t| rest.starts_with(t));
        match token {
            Some(0) => {
                out.push_str(&format!("{:04}", parts[0]));
                rest = &rest[4..];
            }
            Some(k) => {
                out.push_str(&format!("{:02}", parts[k]));
                rest = &rest[2..];
            }
            None => {
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    out
}

fn same_type_eq(x: &Value, y: &Value) -> Result<bool, ExprError> {
    if x.kind() != y.kind() {
        return fail("Kiểu so sánh không khớp.");
    }
    Ok(x == y)
}

pub fn evaluate(ast: &Ast, ctx: &Context<'_>) -> Result<Value, ExprError> {
    match ast {
        Ast::Literal(v) => Ok(v.clone()),
        Ast::Field(name) => Ok(Value::from_json(ctx.attrs.get(name))),
        Ast::Var(name) => match ctx.geometry {
            Some(metrics) => Ok(metrics.get(name).map_or(Value::Null, |v| Value::Num(*v))),
            None => fail(format!("Biến hình học ${name} chỉ tính được trên máy chủ.")),
        },
        Ast::Unary(op, arg) => {
            let x = evaluate(arg, ctx)?;
            match op.as_str() {
                "IS NULL" => return Ok(Value::Bool(x == Value::Null)),
                "IS NOT NULL" => return Ok(Value::Bool(x != Value::Null)),
                _ => {}
            }
            if x == Value::Null {
                return Ok(Value::Null);
            }
            match op.as_str() {
                "NOT" => Ok(Value::Bool(!boolean(&x)?.unwrap_or_default())),
                "-" => checked(-numeric(&x)?),
                _ => checked(numeric(&x)?),
            }
        }
        Ast::Binary(op, a, b) => binary(op, a, b, ctx),
        Ast::In(arg, list, negated) => {
            let x = evaluate(arg, ctx)?;
            if x == Value::Null {
                return Ok(Value::Null);
            }
            let mut saw_null = false;
            for item in list {
                let y = evaluate(item, ctx)?;
                if y == Value::Null {
                    saw_null = true;
                } else if same_type_eq(&x, &y)? {
                    return Ok(Value::Bool(!negated));
                }
            }
            Ok(if saw_null {
                Value::Null
            } else {
                Value::Bool(*negated)
            })
        }
        Ast::Case(branches, other) => {
            for (condition, value) in branches {
                if boolean(&evaluate(condition, ctx)?)? == Some(true) {
                    return evaluate(value, ctx);
                }
            }
            other.as_ref().map_or(Ok(Value::Null), |o| evaluate(o, ctx))
        }
        Ast::Call(name, args) => call(name, args, ctx),
    }
}

fn binary(op: &str, a: &Ast, b: &Ast, ctx: &Context<'_>) -> Result<Value, ExprError> {
    let x = evaluate(a, ctx)?;
    if op == "AND" {
        let l = boolean(&x)?;
        if l == Some(false) {
            return Ok(Value::Bool(false));
        }
        let r = boolean(&evaluate(b, ctx)?)?;
        return Ok(match (l, r) {
            (_, Some(false)) => Value::Bool(false),
            (Some(true), Some(true)) => Value::Bool(true),
            _ => Value::Null,
        });
    }
    if op == "OR" {
        let l = boolean(&x)?;
        if l == Some(true) {
            return Ok(Value::Bool(true));
        }
        let r = boolean(&evaluate(b, ctx)?)?;
        return Ok(match (l, r) {
            (_, Some(true)) => Value::Bool(true),
            (Some(false), Some(false)) => Value::Bool(false),
            _ => Value::Null,
        });
    }
    let y = evaluate(b, ctx)?;
    if x == Value::Null || y == Value::Null {
        return Ok(Value::Null);
    }
    if op == "||" {
        return bounded(text(&x) + &text(&y));
    }
    if ["=", "!=", "<>", "<", ">", "<=", ">="].contains(&op) {
        let equal = same_type_eq(&x, &y)?;
        match op {
            "=" => return Ok(Value::Bool(equal)),
            "!=" | "<>" => return Ok(Value::Bool(!equal)),
            _ => {}
        }
        let order = match (&x, &y) {
            (Value::Num(l), Value::Num(r)) => l.partial_cmp(r),
            (Value::Text(l), Value::Text(r)) => Some(l.encode_utf16().cmp(r.encode_utf16())),
            _ => return fail("Boolean không có thứ tự."),
        };
        let order = order.unwrap_or(std::cmp::Ordering::Equal);
        return Ok(Value::Bool(match op {
            "<" => order.is_lt(),
            ">" => order.is_gt(),
            "<=" => order.is_le(),
            _ => order.is_ge(),
        }));
    }
    let (l, r) = (numeric(&x)?, numeric(&y)?);
    if (op == "/" || op == "%") && r == 0.0 {
        return fail("Chia cho 0.");
    }
    checked(match op {
        "+" => l + r,
        "-" => l - r,
        "*" => l * r,
        "/" => l / r,
        _ => l % r,
    })
}

fn call(name: &str, args: &[Ast], ctx: &Context<'_>) -> Result<Value, ExprError> {
    match name {
        "coalesce" => {
            for arg in args {
                let v = evaluate(arg, ctx)?;
                if v != Value::Null {
                    return Ok(v);
                }
            }
            return Ok(Value::Null);
        }
        "if" => {
            let pick = if boolean(&evaluate(&args[0], ctx)?)? == Some(true) {
                &args[1]
            } else {
                &args[2]
            };
            return evaluate(pick, ctx);
        }
        "now" => {
            return Ok(Value::Text(
                ctx.now
                    .map_or_else(|| now_rfc3339(Timestamp::now()), str::to_owned),
            ))
        }
        _ => {}
    }
    let values = args
        .iter()
        .map(|a| evaluate(a, ctx))
        .collect::<Result<Vec<_>, _>>()?;
    let x = &values[0];
    match name {
        "concat" => return bounded(values.iter().map(text).collect()),
        "nullif" => {
            if *x == Value::Null || values[1] == Value::Null {
                return Ok(x.clone());
            }
            return Ok(if x.kind() == values[1].kind() && *x == values[1] {
                Value::Null
            } else {
                x.clone()
            });
        }
        "format" => {
            if *x == Value::Null {
                return Ok(Value::Null);
            }
            let template = text(x);
            let mut out = String::new();
            let mut chars = template.chars().peekable();
            while let Some(c) = chars.next() {
                let slot = chars
                    .peek()
                    .and_then(|d| d.to_digit(10))
                    .map(|d| d as usize)
                    .filter(|d| *d >= 1 && *d < values.len());
                match (c, slot) {
                    ('%', Some(d)) => {
                        chars.next();
                        out.push_str(&text(&values[d]));
                    }
                    _ => out.push(c),
                }
            }
            return bounded(out);
        }
        "min" | "max" => {
            let mut best: Option<f64> = None;
            for v in values.iter().filter(|v| **v != Value::Null) {
                let n = numeric(v)?;
                best = Some(match best {
                    Some(b) if (name == "min") == (b <= n) => b,
                    _ => n,
                });
            }
            return Ok(best.map_or(Value::Null, Value::Num));
        }
        _ => {}
    }
    if *x == Value::Null {
        return Ok(Value::Null);
    }
    let new_function = !matches!(
        name,
        "upper" | "lower" | "trim" | "length" | "to_string" | "to_real" | "abs" | "round"
    );
    if new_function && values.contains(&Value::Null) {
        return Ok(Value::Null);
    }
    match name {
        "upper" => bounded(text(x).to_uppercase()),
        "lower" => bounded(text(x).to_lowercase()),
        "trim" => bounded(text(x).trim().to_owned()),
        "length" => Ok(Value::Num(text(x).chars().count() as f64)),
        "to_string" => bounded(text(x)),
        "to_real" => Ok(match x {
            Value::Num(n) => Value::Num(*n),
            Value::Text(s) => real(s.trim()).map_or(Value::Null, Value::Num),
            _ => Value::Null,
        }),
        "abs" => checked(numeric(x)?.abs()),
        "round" => {
            let digits = match values.get(1) {
                None => 0,
                Some(Value::Null) => return Ok(Value::Null),
                Some(Value::Num(d)) if d.fract() == 0.0 && (0.0..=6.0).contains(d) => *d as usize,
                Some(_) => return fail("round cần số lẻ từ 0 đến 6."),
            };
            checked(js_round(numeric(x)?, digits))
        }
        "substr" => {
            let chars: Vec<char> = text(x).chars().collect();
            let start = integer(&values[1], "substr cần vị trí nguyên.")?;
            let n = chars.len() as i64;
            let from = match start {
                s if s > 0 => s - 1,
                s if s < 0 => (n + s).max(0),
                _ => 0,
            }
            .min(n) as usize;
            let len = match values.get(2) {
                Some(v) => {
                    let l = integer(v, "substr cần độ dài nguyên không âm.")?;
                    if l < 0 {
                        return fail("substr cần độ dài nguyên không âm.");
                    }
                    l as usize
                }
                None => chars.len(),
            };
            bounded(chars[from..].iter().take(len).collect())
        }
        "left" | "right" => {
            let chars: Vec<char> = text(x).chars().collect();
            let n = integer(&values[1], "Cần số ký tự nguyên không âm.")?;
            if n < 0 {
                return fail("Cần số ký tự nguyên không âm.");
            }
            let n = (n as usize).min(chars.len());
            let part = if name == "left" {
                &chars[..n]
            } else {
                &chars[chars.len() - n..]
            };
            bounded(part.iter().collect())
        }
        "replace" => {
            let (s, from, to) = (text(x), text(&values[1]), text(&values[2]));
            bounded(if from.is_empty() {
                s
            } else {
                s.replace(&from, &to)
            })
        }
        "strpos" => {
            let (s, sub) = (text(x), text(&values[1]));
            Ok(Value::Num(
                s.find(&sub).map_or(0, |i| s[..i].chars().count() + 1) as f64,
            ))
        }
        "floor" => checked(numeric(x)?.floor()),
        "ceil" => checked(numeric(x)?.ceil()),
        "sqrt" => {
            let n = numeric(x)?;
            if n < 0.0 {
                return fail("Căn bậc hai của số âm.");
            }
            checked(n.sqrt())
        }
        "power" => checked(numeric(x)?.powf(numeric(&values[1])?)),
        "year" | "month" | "day" | "hour" | "minute" | "second" => {
            let index = ["year", "month", "day", "hour", "minute", "second"]
                .iter()
                .position(|n| *n == name)
                .unwrap_or_default();
            Ok(Value::Num(f64::from(stamp(x)?.parts[index])))
        }
        "format_date" => {
            let s = stamp(x)?;
            let Value::Text(pattern) = &values[1] else {
                return fail("format_date cần mẫu dạng text.");
            };
            bounded(format_date(&s.parts, pattern))
        }
        "add_days" => {
            let days = integer(&values[1], "add_days cần số ngày nguyên.")?;
            if days.abs() > 3_650_000 {
                return fail("Ngày ngoài phạm vi.");
            }
            iso_utc(stamp(x)?.epoch_ms + days * DAY_MS)
        }
        "days_between" => {
            let (a, b) = (stamp(x)?, stamp(&values[1])?);
            checked((b.epoch_ms - a.epoch_ms) as f64 / DAY_MS as f64)
        }
        _ => fail("Hàm không hỗ trợ."),
    }
}

/// `to_real` text grammar: `^[-+]?(?:\d+(?:\.\d*)?|\.\d+)(?:e[-+]?\d+)?$`i.
fn real(s: &str) -> Option<f64> {
    let body = s.strip_prefix(['-', '+']).unwrap_or(s);
    let chars: Vec<char> = body.chars().collect();
    let n = scan_number(&chars);
    (n > 0 && n == chars.len())
        .then(|| s.parse::<f64>().ok())
        .flatten()
        .filter(|v| v.is_finite())
}

/// Read a timestamp field for callers outside the evaluator (rules use it for ranges).
#[must_use]
pub fn timestamp_millis(value: &str) -> Option<i64> {
    stamp(&Value::Text(value.to_owned()))
        .ok()
        .map(|s| s.epoch_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers by value: the harness JSON parser need not round-trip floats exactly.
    fn same(a: &Json, b: &Json) -> bool {
        match (a.as_f64(), b.as_f64()) {
            (Some(x), Some(y)) => (x - y).abs() <= 1e-12 * x.abs().max(1.0),
            _ => a == b,
        }
    }

    #[test]
    fn shared_contract_cases() {
        let doc: Json =
            serde_json::from_str(include_str!("../../../contracts/expressions/cases.json"))
                .expect("cases.json");
        let mut failures = Vec::new();
        for case in doc["cases"].as_array().expect("cases") {
            let expr = case["expr"].as_str().expect("expr");
            let fields: Option<Vec<String>> = case["fields"].as_array().map(|f| {
                f.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            });
            let parsed = parse(expr, fields.as_deref());
            if case["parse_error"] == Json::Bool(true) {
                if parsed.is_ok() {
                    failures.push(format!("{expr}: expected parse error"));
                }
                continue;
            }
            let ast = match parsed {
                Ok(ast) => ast,
                Err(e) => {
                    failures.push(format!("{expr}: parse {e}"));
                    continue;
                }
            };
            let empty = Map::new();
            let attrs = case["attrs"].as_object().unwrap_or(&empty);
            let geometry: Option<BTreeMap<String, f64>> = case["geometry"].as_object().map(|g| {
                g.iter()
                    .filter_map(|(k, v)| v.as_f64().map(|f| (k.clone(), f)))
                    .collect()
            });
            let ctx = Context {
                attrs,
                geometry: geometry.as_ref(),
                now: case["now"].as_str(),
            };
            match (evaluate(&ast, &ctx), case["error"] == Json::Bool(true)) {
                (Ok(v), false) if same(&v.to_json(), &case["result"]) => {}
                (Err(_), true) => {}
                (got, _) => failures.push(format!("{expr}: got {got:?}, case {case}")),
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn geometry_use_is_detected() {
        assert!(parse("round($area, 2)", None).unwrap().uses_geometry());
        assert!(!parse("upper(\"a\")", None).unwrap().uses_geometry());
    }
}
