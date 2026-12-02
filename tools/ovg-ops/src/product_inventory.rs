//! Native `tools/product_inventory.py`: read-only static inventory of a pinned Git tree
//! (not a runtime acceptance test). Writes `files.csv`, `static-surfaces.csv`,
//! `summary.json`, `registry.json` and prints the summary exactly as the script did.
//!
//! The Python script used `ast` to find FastAPI/MCP decorators. Rust has no Python
//! parser in the lock, so a small token-level scanner reproduces the same rows.
//! shortcut: syntax errors are only detected for lexical faults (unterminated string,
//! unbalanced bracket), not full Python grammar, and `ast.unparse` is emulated for
//! names, strings, f-strings, numbers, attributes, calls, subscripts and arithmetic;
//! anything else falls back to the space-joined source tokens. Upgrade to a real
//! parser (rustpython-parser) if routes use unusual first arguments.
//!
//! UNVERIFIED: not compiled or run.

use crate::args;
use crate::fsutil::repo_root;
use ovg_pyjson::{dumps, dumps_with, INDENT2_UTF8, J};
use regex::Regex;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::LazyLock;

const METHODS: [&str; 9] = [
    "get",
    "post",
    "put",
    "patch",
    "delete",
    "head",
    "options",
    "websocket",
    "api_route",
];

static UI_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"<(?:button|Button|IconButton|MenuItem|input|select|textarea|a)\b|\bon(?:Click|Submit|Change|KeyDown)\s*=",
    )
    .expect("static pattern")
});

#[derive(Debug, Clone)]
pub struct Row {
    pub kind: &'static str,
    pub path: String,
    pub line: usize,
    pub name: String,
    pub detail: String,
}

// ---------------------------------------------------------------- fnmatch

/// `fnmatch.fnmatchcase`: `*` (also across `/`), `?`, `[seq]`, `[!seq]`.
pub fn matches(path: &str, patterns: &[String]) -> bool {
    let text: Vec<char> = path.chars().collect();
    patterns.iter().any(|pattern| {
        let pat: Vec<char> = pattern.chars().collect();
        glob(&pat, &text)
    })
}

fn glob(pat: &[char], text: &[char]) -> bool {
    let Some((&head, rest)) = pat.split_first() else {
        return text.is_empty();
    };
    match head {
        '*' => (0..=text.len()).any(|skip| glob(rest, &text[skip..])),
        '?' => !text.is_empty() && glob(rest, &text[1..]),
        '[' => match class_end(pat) {
            Some(end) => {
                !text.is_empty()
                    && class_has(&pat[1..end], text[0])
                    && glob(&pat[end + 1..], &text[1..])
            }
            None => text.first() == Some(&'[') && glob(rest, &text[1..]),
        },
        c => text.first() == Some(&c) && glob(rest, &text[1..]),
    }
}

/// Index of the closing `]` of the class starting at `pat[0] == '['`.
fn class_end(pat: &[char]) -> Option<usize> {
    let mut i = 1;
    if pat.get(i) == Some(&'!') {
        i += 1;
    }
    if pat.get(i) == Some(&']') {
        i += 1;
    }
    (i..pat.len()).find(|&j| pat[j] == ']')
}

fn class_has(body: &[char], c: char) -> bool {
    let (negate, body) = match body.split_first() {
        Some(('!', rest)) => (true, rest),
        _ => (false, body),
    };
    let mut found = false;
    let mut i = 0;
    while i < body.len() {
        if i + 2 < body.len() && body[i + 1] == '-' {
            found |= body[i] <= c && c <= body[i + 2];
            i += 3;
        } else {
            found |= body[i] == c;
            i += 1;
        }
    }
    found != negate
}

pub fn is_test(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    [".py", ".ts", ".tsx", ".js", ".mjs", ".cs", ".rs"]
        .iter()
        .any(|ext| path.ends_with(ext))
        && (format!("/{path}").contains("/tests/")
            || name.starts_with("test_")
            || name.contains(".test.")
            || name.contains(".spec.")
            || name.ends_with("_test.py"))
}

// ---------------------------------------------------------------- python lexer

#[derive(Debug, Clone, PartialEq)]
enum K {
    Name,
    Num,
    Str,
    Op,
}

#[derive(Debug, Clone)]
struct Tok {
    k: K,
    /// Name/Num/Op text; for strings the raw body between the quotes.
    s: String,
    line: usize,
    /// Lower-cased string prefix (`""`, `"f"`, `"rb"`, ...).
    prefix: String,
}

impl Tok {
    fn is(&self, k: K, s: &str) -> bool {
        self.k == k && self.s == s
    }
    fn op(&self, s: &str) -> bool {
        self.is(K::Op, s)
    }
}

type Lexed = Result<Vec<Vec<Tok>>, (usize, String)>;

const TWO_CHAR_OPS: [&str; 17] = [
    "==", "!=", "<=", ">=", "->", ":=", "**", "//", "<<", ">>", "+=", "-=", "*=", "/=", "%=", "|=",
    "&=",
];

/// Logical lines (bracket-balanced, newline terminated) of tokens.
fn lex(source: &str) -> Lexed {
    let chars: Vec<char> = source.chars().collect();
    let mut lines: Vec<Vec<Tok>> = Vec::new();
    let mut current: Vec<Tok> = Vec::new();
    let mut depth: i32 = 0;
    let mut line = 1usize;
    let mut i = 0usize;
    let mut open_at: Vec<usize> = Vec::new();
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\n' => {
                if depth == 0 && !current.is_empty() {
                    lines.push(std::mem::take(&mut current));
                }
                line += 1;
                i += 1;
            }
            '\\' if chars.get(i + 1) == Some(&'\n') => {
                line += 1;
                i += 2;
            }
            '#' => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            c if c.is_whitespace() => i += 1,
            '"' | '\'' => {
                i = lex_string(&chars, i, "", &mut line, &mut current)?;
            }
            c if c.is_alphabetic() || c == '_' => {
                let start = i;
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                let word: String = chars[start..i].iter().collect();
                let lower = word.to_ascii_lowercase();
                let is_prefix = matches!(
                    lower.as_str(),
                    "r" | "u" | "b" | "f" | "br" | "rb" | "fr" | "rf"
                );
                if is_prefix && matches!(chars.get(i), Some('"' | '\'')) {
                    i = lex_string(&chars, i, &lower, &mut line, &mut current)?;
                } else {
                    current.push(Tok {
                        k: K::Name,
                        s: word,
                        line,
                        prefix: String::new(),
                    });
                }
            }
            c if c.is_ascii_digit()
                || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit)) =>
            {
                let start = i;
                i += 1;
                while i < chars.len() {
                    let d = chars[i];
                    let exp_sign = (d == '+' || d == '-')
                        && matches!(chars[i - 1], 'e' | 'E')
                        && !chars[start..i].iter().any(|x| matches!(x, 'x' | 'X'));
                    if d.is_alphanumeric() || d == '_' || d == '.' || exp_sign {
                        i += 1;
                    } else {
                        break;
                    }
                }
                current.push(Tok {
                    k: K::Num,
                    s: chars[start..i].iter().collect(),
                    line,
                    prefix: String::new(),
                });
            }
            _ => {
                let two: String = chars[i..(i + 2).min(chars.len())].iter().collect();
                let text = if TWO_CHAR_OPS.contains(&two.as_str()) {
                    i += 2;
                    two
                } else {
                    i += 1;
                    c.to_string()
                };
                match c {
                    '(' | '[' | '{' => {
                        depth += 1;
                        open_at.push(line);
                    }
                    ')' | ']' | '}' => {
                        depth -= 1;
                        open_at.pop();
                        if depth < 0 {
                            return Err((line, format!("unmatched '{c}'")));
                        }
                    }
                    _ => {}
                }
                current.push(Tok {
                    k: K::Op,
                    s: text,
                    line,
                    prefix: String::new(),
                });
            }
        }
    }
    if depth > 0 {
        return Err((
            open_at.last().copied().unwrap_or(line),
            "bracket was never closed".to_owned(),
        ));
    }
    if !current.is_empty() {
        lines.push(current);
    }
    Ok(lines)
}

/// Reads one string literal starting at the opening quote; returns the next index.
fn lex_string(
    chars: &[char],
    start: usize,
    prefix: &str,
    line: &mut usize,
    out: &mut Vec<Tok>,
) -> Result<usize, (usize, String)> {
    let quote = chars[start];
    let triple = chars.get(start + 1) == Some(&quote) && chars.get(start + 2) == Some(&quote);
    let begin_line = *line;
    let mut i = start + if triple { 3 } else { 1 };
    let body_start = i;
    loop {
        let Some(&c) = chars.get(i) else {
            return Err((begin_line, "unterminated string literal".to_owned()));
        };
        if c == '\\' {
            if chars.get(i + 1) == Some(&'\n') {
                *line += 1;
            }
            i += 2;
            continue;
        }
        if c == '\n' {
            if !triple {
                return Err((begin_line, "unterminated string literal".to_owned()));
            }
            *line += 1;
        }
        if c == quote {
            if !triple {
                break;
            }
            if chars.get(i + 1) == Some(&quote) && chars.get(i + 2) == Some(&quote) {
                break;
            }
        }
        i += 1;
    }
    out.push(Tok {
        k: K::Str,
        s: chars[body_start..i].iter().collect(),
        line: begin_line,
        prefix: prefix.to_owned(),
    });
    Ok(i + if triple { 3 } else { 1 })
}

/// Python string-literal decoding for a non-bytes, non-f literal.
fn decode_literal(body: &str, raw: bool) -> String {
    if raw {
        return body.to_owned();
    }
    let chars: Vec<char> = body.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '\\' || i + 1 >= chars.len() {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let e = chars[i + 1];
        i += 2;
        let hex = |n: usize, i: &mut usize| -> Option<char> {
            let digits: String = chars.get(*i..*i + n)?.iter().collect();
            let code = u32::from_str_radix(&digits, 16).ok()?;
            *i += n;
            char::from_u32(code)
        };
        match e {
            '\n' => {}
            '\\' => out.push('\\'),
            '\'' => out.push('\''),
            '"' => out.push('"'),
            'a' => out.push('\u{7}'),
            'b' => out.push('\u{8}'),
            'f' => out.push('\u{c}'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'v' => out.push('\u{b}'),
            'x' | 'u' | 'U' => {
                let n = match e {
                    'x' => 2,
                    'u' => 4,
                    _ => 8,
                };
                match hex(n, &mut i) {
                    Some(ch) => out.push(ch),
                    None => {
                        out.push('\\');
                        out.push(e);
                    }
                }
            }
            '0'..='7' => {
                let mut value = e.to_digit(8).unwrap_or(0);
                let mut taken = 1;
                while taken < 3 && i < chars.len() && chars[i].is_digit(8) {
                    value = value * 8 + chars[i].to_digit(8).unwrap_or(0);
                    i += 1;
                    taken += 1;
                }
                out.push(char::from_u32(value).unwrap_or('\u{fffd}'));
            }
            other => {
                out.push('\\');
                out.push(other);
            }
        }
    }
    out
}

/// Python `repr(str)`.
fn py_repr(value: &str) -> String {
    let quote = if value.contains('\'') && !value.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::from(quote);
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

// ---------------------------------------------------------------- ast.unparse subset

enum E {
    Atom(String),
    /// left, operator, own precedence, left need, right need, right
    Bin(Box<E>, &'static str, u8, u8, u8, Box<E>),
    Un(&'static str, u8, Box<E>),
}

const ATOM: u8 = 17;
const FACTOR: u8 = 14;

fn render(e: &E, need: u8) -> String {
    let (text, own) = match e {
        E::Atom(s) => return s.clone(),
        E::Bin(l, op, own, lneed, rneed, r) => (
            format!("{} {} {}", render(l, *lneed), op, render(r, *rneed)),
            *own,
        ),
        E::Un(op, own, x) => (format!("{op}{}", render(x, *own)), *own),
    };
    if need > own {
        format!("({text})")
    } else {
        text
    }
}

struct Pr<'a> {
    t: &'a [Tok],
    i: usize,
}

fn binop(text: &str) -> Option<(&'static str, u8)> {
    Some(match text {
        "|" => ("|", 8),
        "^" => ("^", 9),
        "&" => ("&", 10),
        "<<" => ("<<", 11),
        ">>" => (">>", 11),
        "+" => ("+", 12),
        "-" => ("-", 12),
        "*" => ("*", 13),
        "/" => ("/", 13),
        "//" => ("//", 13),
        "%" => ("%", 13),
        "@" => ("@", 13),
        _ => return None,
    })
}

impl Pr<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }

    fn bin(&mut self, min: u8) -> Option<E> {
        let mut left = self.unary()?;
        while let Some(tok) = self.peek() {
            let Some((op, prec)) = (tok.k == K::Op).then(|| binop(&tok.s)).flatten() else {
                break;
            };
            if prec < min {
                break;
            }
            self.i += 1;
            let right = self.bin(prec + 1)?;
            left = E::Bin(Box::new(left), op, prec, prec, prec + 1, Box::new(right));
        }
        Some(left)
    }

    fn unary(&mut self) -> Option<E> {
        if let Some(tok) = self.peek() {
            if tok.k == K::Op && matches!(tok.s.as_str(), "-" | "+" | "~") {
                let op = match tok.s.as_str() {
                    "-" => "-",
                    "+" => "+",
                    _ => "~",
                };
                self.i += 1;
                return Some(E::Un(op, FACTOR, Box::new(self.unary()?)));
            }
        }
        let base = self.postfix()?;
        if self.peek().is_some_and(|t| t.op("**")) {
            self.i += 1;
            let exponent = self.unary()?;
            return Some(E::Bin(Box::new(base), "**", 15, 16, 15, Box::new(exponent)));
        }
        Some(base)
    }

    fn postfix(&mut self) -> Option<E> {
        let mut text = {
            let base = self.primary()?;
            render(&base, ATOM)
        };
        loop {
            match self.peek() {
                Some(t) if t.op(".") => {
                    let name = self.t.get(self.i + 1).filter(|n| n.k == K::Name)?;
                    text = format!("{text}.{}", name.s);
                    self.i += 2;
                }
                Some(t) if t.op("(") || t.op("[") => {
                    let (open, close) = if t.op("(") { ("(", ")") } else { ("[", "]") };
                    let end = matching(self.t, self.i)?;
                    let inner = &self.t[self.i + 1..end];
                    let parts = split_args(inner)
                        .into_iter()
                        .map(unparse_call_arg)
                        .collect::<Option<Vec<_>>>()?;
                    text = format!("{text}{open}{}{close}", parts.join(", "));
                    self.i = end + 1;
                }
                _ => break,
            }
        }
        Some(E::Atom(text))
    }

    fn primary(&mut self) -> Option<E> {
        let tok = self.peek()?.clone();
        match tok.k {
            K::Name => {
                if matches!(
                    tok.s.as_str(),
                    "not" | "and" | "or" | "if" | "else" | "lambda" | "for" | "in" | "is" | "await"
                ) {
                    return None;
                }
                self.i += 1;
                Some(E::Atom(tok.s))
            }
            K::Num => {
                self.i += 1;
                Some(E::Atom(tok.s))
            }
            K::Str => {
                let mut group = Vec::new();
                while self.peek().is_some_and(|t| t.k == K::Str) {
                    group.push(self.t[self.i].clone());
                    self.i += 1;
                }
                Some(E::Atom(unparse_strings(&group)?))
            }
            K::Op if tok.s == "(" => {
                let end = matching(self.t, self.i)?;
                let inner = &self.t[self.i + 1..end];
                let mut sub = Pr { t: inner, i: 0 };
                let e = sub.bin(0)?;
                (sub.i == inner.len()).then_some(())?;
                self.i = end + 1;
                Some(e)
            }
            _ => None,
        }
    }
}

/// Index of the bracket closing the one at `open`.
fn matching(t: &[Tok], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, tok) in t.iter().enumerate().skip(open) {
        if tok.k == K::Op {
            match tok.s.as_str() {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

/// Splits on top-level commas; an empty trailing piece (trailing comma) is dropped.
fn split_args(t: &[Tok]) -> Vec<&[Tok]> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (i, tok) in t.iter().enumerate() {
        if tok.k == K::Op {
            match tok.s.as_str() {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth -= 1,
                "," if depth == 0 => {
                    out.push(&t[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
        }
    }
    if start < t.len() {
        out.push(&t[start..]);
    }
    out
}

fn unparse_call_arg(arg: &[Tok]) -> Option<String> {
    if arg.len() > 2 && arg[0].k == K::Name && arg[1].op("=") {
        return Some(format!("{}={}", arg[0].s, unparse(&arg[2..])?));
    }
    if let Some(first) = arg.first() {
        if first.op("*") || first.op("**") {
            return Some(format!("{}{}", first.s, unparse(&arg[1..])?));
        }
    }
    unparse(arg)
}

fn unparse(t: &[Tok]) -> Option<String> {
    let mut pr = Pr { t, i: 0 };
    let e = pr.bin(0)?;
    (pr.i == t.len()).then(|| render(&e, 0))
}

/// Adjacent string literals as one expression (plain constant or f-string).
fn unparse_strings(group: &[Tok]) -> Option<String> {
    if group.iter().any(|t| t.prefix.contains('b')) {
        return None;
    }
    if group.iter().any(|t| t.prefix.contains('f')) {
        let mut body = String::new();
        for tok in group {
            if tok.prefix.contains('f') {
                body.push_str(&fstring_body(&tok.s, tok.prefix.contains('r'))?);
            } else {
                let value = decode_literal(&tok.s, tok.prefix.contains('r'));
                body.push_str(&value.replace('{', "{{").replace('}', "}}"));
            }
        }
        // Constant parts were escaped as text; the quote choice follows `repr`.
        let quoted = py_repr(&body);
        return Some(format!("f{quoted}"));
    }
    let value: String = group
        .iter()
        .map(|t| decode_literal(&t.s, t.prefix.contains('r')))
        .collect();
    Some(py_repr(&value))
}

/// Body of an f-string with expressions re-rendered like `ast.unparse`.
fn fstring_body(body: &str, raw: bool) -> Option<String> {
    let chars: Vec<char> = body.chars().collect();
    let mut out = String::new();
    let mut literal = String::new();
    let flush = |literal: &mut String, out: &mut String| {
        let value = decode_literal(literal, raw);
        out.push_str(&value.replace('{', "{{").replace('}', "}}"));
        literal.clear();
    };
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '{' if chars.get(i + 1) == Some(&'{') => {
                literal.push_str("{");
                i += 2;
            }
            '}' if chars.get(i + 1) == Some(&'}') => {
                literal.push('}');
                i += 2;
            }
            '{' => {
                flush(&mut literal, &mut out);
                let mut depth = 1;
                let mut j = i + 1;
                while j < chars.len() && depth > 0 {
                    match chars[j] {
                        '{' => depth += 1,
                        '}' => depth -= 1,
                        _ => {}
                    }
                    j += 1;
                }
                if depth != 0 {
                    return None;
                }
                let field: String = chars[i + 1..j - 1].iter().collect();
                let (expr, rest) = split_field(&field);
                let lexed = lex(expr.trim()).ok()?;
                let tokens: Vec<Tok> = lexed.into_iter().flatten().collect();
                let rendered = unparse(&tokens)?;
                out.push('{');
                out.push_str(&rendered);
                out.push_str(rest);
                out.push('}');
                i = j;
            }
            c => {
                literal.push(c);
                i += 1;
            }
        }
    }
    flush(&mut literal, &mut out);
    Some(out)
}

/// Splits `expr!r:spec` at the first top-level `!` or `:` (not `!=`).
fn split_field(field: &str) -> (&str, &str) {
    let mut depth = 0i32;
    let bytes = field.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'!' if depth == 0 && bytes.get(i + 1) != Some(&b'=') => {
                return (&field[..i], &field[i..])
            }
            b':' if depth == 0 => return (&field[..i], &field[i..]),
            _ => {}
        }
    }
    (field, "")
}

fn raw_join(t: &[Tok]) -> String {
    t.iter()
        .map(|tok| match tok.k {
            K::Str => format!("{}{}", tok.prefix, py_repr(&tok.s)),
            _ => tok.s.clone(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

// ---------------------------------------------------------------- candidates

/// Decorated `def`s: `@x.get(...)` (apps/api) and `@mcp.tool(...)` (apps/mcp), plus
/// the two literal MCP registries of `workspace_tools.py` / `advanced_tools.py`.
pub fn python_candidates(source: &str, path: &str) -> Result<Vec<Row>, (usize, String)> {
    let lines = lex(source)?;
    let mut rows: Vec<Row> = Vec::new();
    let mut pending: Vec<&[Tok]> = Vec::new();
    for line in &lines {
        let first = &line[0];
        if first.op("@") {
            pending.push(&line[1..]);
            continue;
        }
        let def_at = if first.is(K::Name, "def") {
            Some(0)
        } else if first.is(K::Name, "async") && line.get(1).is_some_and(|t| t.is(K::Name, "def")) {
            Some(1)
        } else {
            None
        };
        if let (Some(at), false) = (def_at, pending.is_empty()) {
            if let Some(name) = line.get(at + 1).filter(|t| t.k == K::Name) {
                for decorator in &pending {
                    if let Some(row) = decorator_row(decorator, &name.s, path) {
                        rows.push(row);
                    }
                }
            }
        }
        pending.clear();
    }
    if path == "apps/mcp/workspace_tools.py" {
        for line in &lines {
            for (i, tok) in line.iter().enumerate() {
                let called = tok.is(K::Name, "tool") && line.get(i + 1).is_some_and(|t| t.op("("));
                let prev_ok = i == 0 || !(line[i - 1].op(".") || line[i - 1].is(K::Name, "def"));
                if !(called && prev_ok) {
                    continue;
                }
                let strings: Vec<&Tok> =
                    line[i + 2..].iter().take_while(|t| t.k == K::Str).collect();
                let after = line.get(i + 2 + strings.len());
                let plain = !strings.is_empty()
                    && strings.iter().all(|t| !t.prefix.contains(['f', 'b']))
                    && after.is_some_and(|t| t.op(",") || t.op(")"));
                if plain {
                    let key: String = strings
                        .iter()
                        .map(|t| decode_literal(&t.s, t.prefix.contains('r')))
                        .collect();
                    rows.push(Row {
                        kind: "mcp_tool",
                        path: path.to_owned(),
                        line: tok.line,
                        name: key,
                        detail: "static wrapper registration".to_owned(),
                    });
                }
            }
        }
    }
    if path == "apps/mcp/advanced_tools.py" {
        for line in &lines {
            registry_rows(line, path, &mut rows);
        }
    }
    rows.sort_by(|a, b| (a.line, &a.name).cmp(&(b.line, &b.name)));
    Ok(rows)
}

fn decorator_row(decorator: &[Tok], function: &str, path: &str) -> Option<Row> {
    // Dotted chain `a.b.c`, optionally followed by one call `(...)` that ends the expression.
    let mut chain: Vec<&str> = Vec::new();
    let mut i = 0;
    while decorator.get(i).is_some_and(|t| t.k == K::Name) {
        chain.push(&decorator[i].s);
        i += 1;
        if decorator.get(i).is_some_and(|t| t.op(".")) {
            i += 1;
        } else {
            break;
        }
    }
    if chain.len() < 2 {
        return None;
    }
    let (call_args, line) = match decorator.get(i) {
        None => (None, decorator[0].line),
        Some(t) if t.op("(") && matching(decorator, i) == Some(decorator.len() - 1) => (
            Some(&decorator[i + 1..decorator.len() - 1]),
            decorator[0].line,
        ),
        _ => return None,
    };
    let method = chain[chain.len() - 1];
    let kind = if path.starts_with("apps/mcp/") && method == "tool" {
        "mcp_tool"
    } else if path.starts_with("apps/api/") && METHODS.contains(&method) {
        "http_route"
    } else {
        return None;
    };
    let route = match call_args.and_then(|args| split_args(args).first().copied()) {
        Some(first)
            if !(first.len() > 1 && first[0].k == K::Name && first[1].op("="))
                && !first[0].op("**") =>
        {
            unparse(first).unwrap_or_else(|| raw_join(first))
        }
        _ => String::new(),
    };
    Some(Row {
        kind,
        path: path.to_owned(),
        line,
        name: function.to_owned(),
        detail: if route.is_empty() {
            method.to_owned()
        } else {
            format!("{method} {route}")
        },
    })
}

/// `TOOLS = { "key": ..., ... }` (plain assignment of a dict display).
fn registry_rows(line: &[Tok], path: &str, rows: &mut Vec<Row>) {
    let mut open = None;
    for i in 0..line.len().saturating_sub(2) {
        if line[i].is(K::Name, "TOOLS") && line[i + 1].op("=") && line[i + 2].op("{") {
            open = Some(i + 2);
            break;
        }
    }
    let Some(open) = open else { return };
    let Some(close) = matching(line, open) else {
        return;
    };
    if close != line.len() - 1 {
        return;
    }
    let inner = &line[open + 1..close];
    // A dict comprehension is not a `Dict` node.
    let mut depth = 0i32;
    for tok in inner {
        if tok.k == K::Op {
            match tok.s.as_str() {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth -= 1,
                _ => {}
            }
        } else if depth == 0 && tok.is(K::Name, "for") {
            return;
        }
    }
    for entry in split_args(inner) {
        let strings: Vec<&Tok> = entry.iter().take_while(|t| t.k == K::Str).collect();
        if strings.is_empty()
            || strings.iter().any(|t| t.prefix.contains(['f', 'b']))
            || !entry.get(strings.len()).is_some_and(|t| t.op(":"))
        {
            continue;
        }
        let key: String = strings
            .iter()
            .map(|t| decode_literal(&t.s, t.prefix.contains('r')))
            .collect();
        rows.push(Row {
            kind: "mcp_tool",
            path: path.to_owned(),
            line: strings[0].line,
            name: key,
            detail: "static TOOLS registry".to_owned(),
        });
    }
}

/// `str.splitlines()` after universal-newline translation.
fn splitlines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, c) in text.char_indices() {
        if matches!(
            c,
            '\n' | '\u{b}'
                | '\u{c}'
                | '\u{1c}'
                | '\u{1d}'
                | '\u{1e}'
                | '\u{85}'
                | '\u{2028}'
                | '\u{2029}'
        ) {
            out.push(&text[start..i]);
            start = i + c.len_utf8();
        }
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// MCP tool rows from the Rust server (replaces the Python AST scan of apps/mcp/*.py): the frozen
/// contract (one row per top-level tool name), the native registry's inline tools, and the two
/// stdio servers' tool lists. Names only; the parity binary `ovg-mcp-parity` checks the schemas.
pub fn mcp_rust_candidates(source: &str, path: &str) -> Vec<Row> {
    let (pattern, detail) = match path {
        "apps/mcp-rust/contracts/workspace-tools.json" => (r#"^ {4}"name": "([A-Za-z0-9_]+)""#, "frozen contract"),
        "apps/mcp-rust/src/tools.rs" => (r#"json!\(\{"name":"((?:gis|cad)_[A-Za-z0-9_]+)","description""#, "registry"),
        "apps/mcp-rust/src/bridge.rs" => (r#"^\s+tool\("((?:gis|cad)_[A-Za-z0-9_]+)""#, "stdio live"),
        "apps/mcp-rust/src/gis_client.rs" => (r#"^\s+ro_tool\("(gis_[A-Za-z0-9_]+)""#, "stdio readonly"),
        _ => return Vec::new(),
    };
    let re = Regex::new(pattern).expect("static pattern");
    source
        .lines()
        .enumerate()
        .filter_map(|(i, line)| {
            re.captures(line).map(|c| Row {
                kind: "mcp_tool",
                path: path.to_owned(),
                line: i + 1,
                name: c[1].to_owned(),
                detail: detail.to_owned(),
            })
        })
        .collect()
}

pub fn ui_candidates(source: &str, path: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    for (index, line) in splitlines(source).into_iter().enumerate() {
        for m in UI_PATTERN.find_iter(line) {
            rows.push(Row {
                kind: "ui_candidate",
                path: path.to_owned(),
                line: index + 1,
                name: m.as_str().to_owned(),
                detail: "lexical match".to_owned(),
            });
        }
    }
    rows
}

// ---------------------------------------------------------------- generation

fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .map_err(|error| format!("git: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(output.stdout)
}

fn csv_field(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

fn csv_line(fields: &[String]) -> String {
    let mut line = fields
        .iter()
        .map(|f| csv_field(f))
        .collect::<Vec<_>>()
        .join(",");
    line.push('\n');
    line
}

fn set_key(entries: &mut Vec<(String, J)>, key: &str, value: J) {
    match entries.iter().position(|entry| entry.0 == key) {
        Some(at) => entries[at].1 = value,
        None => entries.push((key.to_owned(), value)),
    }
}

fn str_list(row: &J, key: &str) -> Result<Vec<String>, String> {
    row.get(key)
        .and_then(J::as_array)
        .ok_or_else(|| format!("KeyError: {key}"))?
        .iter()
        .map(|item| {
            item.as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("{key}: pattern must be a string"))
        })
        .collect()
}

fn count_pairs(keys: Vec<String>, sorted: bool) -> J {
    let mut pairs: Vec<(String, i64)> = Vec::new();
    for key in keys {
        match pairs.iter().position(|entry| entry.0 == key) {
            Some(at) => pairs[at].1 += 1,
            None => pairs.push((key, 1)),
        }
    }
    if sorted {
        pairs.sort();
    }
    J::Obj(pairs.into_iter().map(|(k, v)| (k, J::i(v))).collect())
}

fn row_json(row: &Row) -> J {
    J::obj(vec![
        ("kind", J::s(row.kind)),
        ("path", J::s(&row.path)),
        ("line", J::i(row.line as i64)),
        ("name", J::s(&row.name)),
        ("detail", J::s(&row.detail)),
    ])
}

fn generate(root: &Path, commit: &str, out: &Path) -> Result<J, String> {
    let sha = String::from_utf8_lossy(&git(
        root,
        &["rev-parse", "--verify", &format!("{commit}^{{commit}}")],
    )?)
    .trim()
    .to_owned();
    let listing = git(root, &["ls-tree", "-r", "--name-only", "-z", &sha])?;
    let mut paths: Vec<String> = listing
        .split(|b| *b == 0)
        .map(|part| String::from_utf8_lossy(part).into_owned())
        .collect();
    while paths.last().is_some_and(String::is_empty) {
        paths.pop();
    }
    let mut unique = paths.clone();
    unique.sort();
    unique.dedup();
    if unique.len() != paths.len() {
        return Err("AssertionError: duplicate paths in tree".to_owned());
    }

    let registry_path = root.join("fixtures/product-inventory/capabilities.json");
    let registry = ovg_pyjson::parse(
        &fs::read_to_string(&registry_path)
            .map_err(|e| format!("{}: {e}", registry_path.display()))?,
    )?;
    let registry = registry
        .as_array()
        .ok_or("capabilities.json must be an array")?;
    let mut ids: Vec<&str> = Vec::new();
    for row in registry {
        ids.push(row.get("id").and_then(J::as_str).ok_or("KeyError: id")?);
    }
    let mut dedup = ids.clone();
    dedup.sort();
    dedup.dedup();
    if dedup.len() != ids.len() {
        return Err("ValueError: duplicate capability IDs".to_owned());
    }

    let mut capabilities: Vec<J> = Vec::new();
    let mut priorities: Vec<String> = Vec::new();
    let mut source_present = 0i64;
    let mut without_tests: Vec<J> = Vec::new();
    for row in registry {
        let source_patterns = str_list(row, "source_patterns")?;
        let test_patterns = str_list(row, "test_patterns")?;
        let sources: Vec<J> = paths
            .iter()
            .filter(|p| !is_test(p) && matches(p, &source_patterns))
            .map(|p| J::s(p))
            .collect();
        let tests: Vec<J> = paths
            .iter()
            .filter(|p| is_test(p) && matches(p, &test_patterns))
            .map(|p| J::s(p))
            .collect();
        let mut entries = row.as_object().cloned().unwrap_or_default();
        let present = !sources.is_empty();
        if present {
            source_present += 1;
        }
        if tests.is_empty() {
            without_tests.push(J::s(row.get("id").and_then(J::as_str).unwrap_or_default()));
        }
        set_key(&mut entries, "source_candidates", J::Arr(sources));
        set_key(&mut entries, "test_candidates", J::Arr(tests));
        set_key(
            &mut entries,
            "status",
            J::s(if present { "SOURCE_PRESENT" } else { "PLANNED" }),
        );
        set_key(&mut entries, "runtime_status", J::s("NOT_RUN"));
        priorities.push(match row.get("priority") {
            Some(J::Str(s)) => s.clone(),
            Some(J::Int(n)) => n.clone(),
            _ => return Err("KeyError: priority".to_owned()),
        });
        capabilities.push(J::Obj(entries));
    }

    let mut candidates: Vec<Row> = Vec::new();
    let mut errors: Vec<J> = Vec::new();
    for path in &paths {
        let scan_py = path.ends_with(".py")
            && (path.starts_with("apps/api/") || path.starts_with("apps/mcp/"))
            && !is_test(path);
        let scan_ui = (path.ends_with(".tsx") || path.ends_with(".jsx"))
            && (path.starts_with("apps/web-next/") || path.starts_with("modules/"))
            && !is_test(path);
        let scan_mcp_rust = matches!(
            path.as_str(),
            "apps/mcp-rust/contracts/workspace-tools.json"
                | "apps/mcp-rust/src/tools.rs"
                | "apps/mcp-rust/src/bridge.rs"
                | "apps/mcp-rust/src/gis_client.rs"
        );
        if !(scan_py || scan_ui || scan_mcp_rust) {
            continue;
        }
        let bytes = git(root, &["show", &format!("{sha}:{path}")])?;
        let text = String::from_utf8(bytes).map_err(|_| format!("UnicodeDecodeError: {path}"))?;
        let source = text.replace("\r\n", "\n").replace('\r', "\n");
        if scan_py {
            match python_candidates(&source, path) {
                Ok(rows) => candidates.extend(rows),
                Err((line, error)) => errors.push(J::obj(vec![
                    ("path", J::s(path)),
                    ("line", J::i(line as i64)),
                    ("error", J::s(&error)),
                ])),
            }
        } else if scan_mcp_rust {
            candidates.extend(mcp_rust_candidates(&source, path));
        } else {
            candidates.extend(ui_candidates(&source, path));
        }
    }

    fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let mut files_csv = csv_line(&["path".into(), "area".into(), "test_candidate".into()]);
    for p in &paths {
        let area = p.split('/').take(2).collect::<Vec<_>>().join("/");
        files_csv.push_str(&csv_line(&[p.clone(), area, is_test(p).to_string()]));
    }
    let mut surfaces_csv = csv_line(&["kind", "path", "line", "name", "detail"].map(String::from));
    for r in &candidates {
        surfaces_csv.push_str(&csv_line(&[
            r.kind.to_owned(),
            r.path.clone(),
            r.line.to_string(),
            r.name.clone(),
            r.detail.clone(),
        ]));
    }
    write(&out.join("files.csv"), &files_csv)?;
    write(&out.join("static-surfaces.csv"), &surfaces_csv)?;

    let mut areas: Vec<String> = paths
        .iter()
        .map(|p| p.split('/').next().unwrap_or_default().to_owned())
        .collect();
    areas.sort();
    let summary = J::obj(vec![
        ("source_sha", J::s(&sha)),
        ("files", J::i(paths.len() as i64)),
        (
            "test_files",
            J::i(paths.iter().filter(|p| is_test(p)).count() as i64),
        ),
        ("area_counts", count_pairs(areas, true)),
        (
            "static_surfaces",
            count_pairs(candidates.iter().map(|r| r.kind.to_owned()).collect(), true),
        ),
        ("capabilities", J::i(capabilities.len() as i64)),
        ("priority_counts", count_pairs(priorities, false)),
        ("source_present", J::i(source_present)),
        ("groups_without_test_candidates", J::Arr(without_tests)),
        ("runtime_verified", J::i(0)),
        ("parse_errors", J::Arr(errors)),
    ]);
    for (name, value) in [
        ("summary.json", &summary),
        ("registry.json", &J::Arr(capabilities)),
    ] {
        write(&out.join(name), &(dumps_with(value, INDENT2_UTF8) + "\n"))?;
    }
    Ok(summary)
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn run(rest: &[String]) -> i32 {
    let parsed = match args::parse(rest, &["commit", "out", "root"], &[]) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("error: {error}");
            return 2;
        }
    };
    let (commit, out) = match (parsed.req("commit"), parsed.req_path("out")) {
        (Ok(commit), Ok(out)) => (commit.to_owned(), out),
        (Err(error), _) | (_, Err(error)) => {
            eprintln!("error: {error}");
            return 2;
        }
    };
    let result = repo_root(parsed.opt("root")).and_then(|root| generate(&root, &commit, &out));
    match result {
        Ok(summary) => {
            println!("{}", dumps(&summary));
            i32::from(summary.get("parse_errors").is_some_and(J::truthy))
        }
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes() {
        let rows = python_candidates(
            "@router.get(BASE + \"/items\")\nasync def list_items(): pass\n",
            "apps/api/example.py",
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "list_items");
        assert_eq!(rows[0].line, 1);
        assert_eq!(rows[0].detail, "get BASE + '/items'");
    }

    #[test]
    fn mcp_decorator_and_wrapper() {
        let rows = python_candidates(
            "@mcp.tool()\ndef gis_one(): pass\ntool(\"gis_two\", Model)\n",
            "apps/mcp/workspace_tools.py",
        )
        .unwrap();
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["gis_one", "gis_two"]);
    }

    #[test]
    fn mcp_rust_tool_rows() {
        let contract = "[\n  {\n    \"name\": \"gis_one\",\n    \"inputSchema\": {\n      \"properties\": {\n              \"name\": \"nested\"\n      }\n    }\n  }\n]\n";
        let rows = mcp_rust_candidates(contract, "apps/mcp-rust/contracts/workspace-tools.json");
        assert_eq!(rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["gis_one"]);
        assert_eq!(rows[0].line, 3);

        let registry = "json!({\"name\":\"cad_state\",\"description\":\"x\"}),\nlet cycle=json!({\"name\":\"bad\",\"graph\":{}});\n";
        let rows = mcp_rust_candidates(registry, "apps/mcp-rust/src/tools.rs");
        assert_eq!(rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["cad_state"]);

        let live = "        tool(\"gis_live_view\", \"d\", json!({}), &[], true),\n";
        assert_eq!(mcp_rust_candidates(live, "apps/mcp-rust/src/bridge.rs")[0].name, "gis_live_view");
        let ro = "        ro_tool(\"gis_get_project\", \"d\", json!({}), &[]),\n";
        assert_eq!(mcp_rust_candidates(ro, "apps/mcp-rust/src/gis_client.rs")[0].name, "gis_get_project");
        assert!(mcp_rust_candidates(ro, "apps/mcp-rust/src/other.rs").is_empty());
    }

    #[test]
    fn mcp_literal_registry() {
        let rows = python_candidates(
            "TOOLS = {\"gis_example\": (Model, \"example\")}\n",
            "apps/mcp/advanced_tools.py",
        )
        .unwrap();
        assert_eq!(rows[0].name, "gis_example");
    }

    #[test]
    fn f_string_and_keyword_routes() {
        let source = "@router.post(f\"{BASE}/x/{item_id}\", status_code=201)\ndef a(): pass\n@router.get(path=\"/k\")\ndef b(): pass\n";
        let rows = python_candidates(source, "apps/api/e.py").unwrap();
        assert_eq!(rows[0].detail, "post f'{BASE}/x/{item_id}'");
        assert_eq!(rows[1].detail, "get");
    }

    #[test]
    fn lexical_errors_are_reported() {
        assert!(python_candidates("x = (1,\n", "apps/api/e.py").is_err());
    }

    #[test]
    fn ui_candidates_match_tags_and_handlers() {
        let rows = ui_candidates(
            "<button onClick={run}>Run</button>\n",
            "apps/web-next/src/Test.tsx",
        );
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|r| r.line == 1));
    }

    #[test]
    fn classification() {
        assert!(is_test("apps/api/tests/integration/test_case.py"));
        assert!(is_test("apps/web/src/Thing.test.tsx"));
        assert!(!is_test("tests/e2e/visual.spec.ts-snapshots/fixture.png"));
        assert!(matches("apps/api/x.py", &["apps/api/*".to_owned()]));
        assert!(matches("a/b.ts", &["*.t[a-z]".to_owned()]));
        assert!(!matches("a/b.ts", &["*.t[!s]".to_owned()]));
    }
}
