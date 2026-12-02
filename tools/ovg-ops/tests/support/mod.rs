//! Shared helpers for the ported Python gate/config tests: binary runner, scratch dirs,
//! a tiny YAML subset reader and base64. UNVERIFIED: written without being compiled.
//!
//! shortcut: no YAML crate is in Cargo.lock, so `parse_yaml` reads only the subset the
//! repository's workflows, compose files and pnpm workspace use (block maps/sequences,
//! flow sequences of scalars, quoted/plain scalars, `|`/`>` block scalars, `#` comments).
//! Every scalar is a string (like PyYAML `BaseLoader`). Anchors, flow maps and multi-line
//! plain scalars are not supported; replace with a real YAML crate if one is vendored.

#![allow(dead_code)]

use std::fs;
use std::ops::Index;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

// ------------------------------------------------------------------ process / fs

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

pub fn ops(args: &[&str]) -> Output {
    ops_in(None, &[], args)
}

pub fn ops_in(dir: Option<&Path>, envs: &[(&str, &str)], args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ovg-ops"));
    command.args(args);
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    for (key, value) in envs {
        command.env(key, value);
    }
    command.output().expect("run ovg-ops")
}

pub fn out(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

pub fn err(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

static COUNTER: AtomicUsize = AtomicUsize::new(0);

pub fn scratch(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("ovg-ops-port-{}-{name}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

pub fn write(path: &Path, content: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    fs::write(path, content).expect("write");
}

/// Repository file as text with LF line endings.
pub fn read(relative: &str) -> String {
    fs::read_to_string(root().join(relative))
        .unwrap_or_else(|error| panic!("{relative}: {error}"))
        .replace("\r\n", "\n")
}

pub fn exists(relative: &str) -> bool {
    root().join(relative).exists()
}

/// Run a git command in `dir`, panicking on failure; returns trimmed stdout.
pub fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(["-c", "user.name=ovg-test", "-c", "user.email=ovg-test@localhost"])
        .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

// ------------------------------------------------------------------------ JSON

/// Parsed repository JSON file.
pub fn json(relative: &str) -> ovg_pyjson::J {
    ovg_pyjson::parse(&read(relative)).unwrap_or_else(|error| panic!("{relative}: {error}"))
}

/// `scripts.<name>` of a package.json, or panic.
pub fn npm_script(package: &str, name: &str) -> String {
    json(package)
        .get("scripts")
        .and_then(|scripts| scripts.get(name))
        .and_then(ovg_pyjson::J::as_str)
        .unwrap_or_else(|| panic!("{package}: script {name} missing"))
        .to_owned()
}

pub fn npm_script_names(package: &str) -> Vec<String> {
    json(package)
        .get("scripts")
        .and_then(|scripts| scripts.keys())
        .map(|keys| keys.into_iter().map(str::to_owned).collect())
        .unwrap_or_default()
}

// ---------------------------------------------------------------------- base64

pub fn b64(text: &str) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in text.as_bytes().chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |acc, (i, b)| acc | (u32::from(*b) << (16 - 8 * i as u32)));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[((n >> (18 - 6 * i as u32)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

// ------------------------------------------------------------------------- URL

pub struct Url {
    pub scheme: String,
    pub username: String,
    pub hostname: String,
    pub port: Option<u16>,
    pub path: String,
}

/// `urllib.parse.urlsplit` fields used by the CI assertions.
pub fn urlsplit(value: &str) -> Url {
    let (scheme, rest) = value.split_once("://").expect("url scheme");
    let (authority, path) = match rest.find(['/', '?', '#']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let path = path.split(['?', '#']).next().unwrap_or("");
    let (userinfo, host) = match authority.rsplit_once('@') {
        Some((user, host)) => (user, host),
        None => ("", authority),
    };
    let (hostname, port) = match host.rsplit_once(':') {
        Some((name, port)) => (name, port.parse().ok()),
        None => (host, None),
    };
    Url {
        scheme: scheme.to_owned(),
        username: userinfo.split(':').next().unwrap_or("").to_owned(),
        hostname: hostname.to_owned(),
        port,
        path: path.to_owned(),
    }
}

// ------------------------------------------------------------------------ YAML

#[derive(Debug, Clone, PartialEq)]
pub enum Y {
    Str(String),
    Seq(Vec<Y>),
    Map(Vec<(String, Y)>),
}

impl Y {
    pub fn get(&self, key: &str) -> Option<&Y> {
        match self {
            Y::Map(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn has(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// Scalar text, or "" for a collection.
    pub fn s(&self) -> &str {
        match self {
            Y::Str(text) => text,
            _ => "",
        }
    }

    pub fn seq(&self) -> &[Y] {
        match self {
            Y::Seq(items) => items,
            _ => &[],
        }
    }

    pub fn strs(&self) -> Vec<&str> {
        self.seq().iter().map(Y::s).collect()
    }

    pub fn entries(&self) -> &[(String, Y)] {
        match self {
            Y::Map(entries) => entries,
            _ => &[],
        }
    }

    /// `run` text of every step that has one, in order (Python `[s["run"] for s in steps if "run" in s]`).
    pub fn run_commands(&self) -> Vec<String> {
        self.get("steps")
            .map(|steps| {
                steps
                    .seq()
                    .iter()
                    .filter_map(|step| step.get("run").map(|run| run.s().to_owned()))
                    .collect()
            })
            .unwrap_or_default()
    }
}

impl Index<&str> for Y {
    type Output = Y;
    fn index(&self, key: &str) -> &Y {
        self.get(key)
            .unwrap_or_else(|| panic!("missing YAML key {key:?}"))
    }
}

impl Index<usize> for Y {
    type Output = Y;
    fn index(&self, index: usize) -> &Y {
        self.seq()
            .get(index)
            .unwrap_or_else(|| panic!("missing YAML index {index}"))
    }
}

pub fn yaml(relative: &str) -> Y {
    parse_yaml(&read(relative))
}

/// Parse only the top-level `key:` block of a document (keeps an unrelated unsupported
/// construct elsewhere in a large workflow from breaking the test).
pub fn yaml_top(relative: &str, key: &str) -> Y {
    let text = read(relative);
    let block = top_block(&text, key);
    assert!(!block.is_empty(), "{relative}: top-level key {key} missing");
    parse_yaml(&block)[key].clone()
}

pub fn top_block(text: &str, key: &str) -> String {
    let plain = format!("{key}:");
    let double = format!("\"{key}\":");
    let single = format!("'{key}':");
    let mut out: Vec<&str> = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        let header = [&plain, &double, &single]
            .iter()
            .any(|h| line.trim_end().starts_with(h.as_str()));
        if !inside {
            if header && !line.starts_with(' ') {
                inside = true;
                out.push(line);
            }
            continue;
        }
        let top_level = !line.is_empty()
            && !line.starts_with(' ')
            && !line.starts_with('#')
            && !line.starts_with('-');
        if top_level {
            break;
        }
        out.push(line);
    }
    out.join("\n")
}

pub fn parse_yaml(text: &str) -> Y {
    let lines: Vec<String> = text
        .replace("\r\n", "\n")
        .split('\n')
        .map(|line| line.replace('\t', "    "))
        .collect();
    let mut parser = YamlParser { lines, pos: 0 };
    if parser.peek().is_some_and(|(_, text)| text == "---") {
        parser.pos += 1;
    }
    match parser.peek() {
        None => Y::Map(Vec::new()),
        Some(_) => parser.node(0),
    }
}

struct YamlParser {
    lines: Vec<String>,
    pos: usize,
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

fn is_seq_marker(text: &str) -> bool {
    text == "-" || text.starts_with("- ")
}

/// Byte index of the quote that closes the quoted scalar starting at `text[0]`.
fn closing_quote(text: &str, quote: char) -> Option<usize> {
    let mut chars = text.char_indices().skip(1).peekable();
    while let Some((i, c)) = chars.next() {
        if quote == '"' && c == '\\' {
            chars.next();
        } else if c == quote {
            if quote == '\'' && chars.peek().is_some_and(|(_, next)| *next == '\'') {
                chars.next();
            } else {
                return Some(i);
            }
        }
    }
    None
}

fn unquote(value: &str) -> String {
    let Some(quote) = value.chars().next().filter(|c| *c == '"' || *c == '\'') else {
        return value.to_owned();
    };
    if closing_quote(value, quote) != Some(value.len() - 1) {
        return value.to_owned();
    }
    let inner = &value[1..value.len() - 1];
    if quote == '\'' {
        return inner.replace("''", "'");
    }
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some('/') => out.push('/'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

fn strip_comment(value: &str) -> String {
    let value = value.trim();
    if let Some(quote) = value.chars().next().filter(|c| *c == '"' || *c == '\'') {
        return match closing_quote(value, quote) {
            Some(end) => value[..=end].to_owned(),
            None => value.to_owned(),
        };
    }
    match value.find(" #") {
        Some(i) => value[..i].trim_end().to_owned(),
        None => value.to_owned(),
    }
}

fn scalar(value: &str) -> String {
    unquote(&strip_comment(value))
}

/// `key: rest` split at the first `:` followed by a space or the end, outside quotes.
fn entry_split(text: &str) -> Option<(String, String)> {
    if text.starts_with(['[', '{', '#']) || is_seq_marker(text) {
        return None;
    }
    if let Some(quote) = text.chars().next().filter(|c| *c == '"' || *c == '\'') {
        let end = closing_quote(text, quote)?;
        let after = &text[end + 1..];
        let rest = after.strip_prefix(':')?;
        if !(rest.is_empty() || rest.starts_with(' ')) {
            return None;
        }
        return Some((unquote(&text[..=end]), rest.trim().to_owned()));
    }
    let bytes = text.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b':' && (i + 1 == bytes.len() || bytes[i + 1] == b' ') {
            return Some((text[..i].trim().to_owned(), text[i + 1..].trim().to_owned()));
        }
    }
    None
}

/// Parse `[a, "b", [c]]` starting at `chars[*i] == '['`; `None` when unbalanced.
fn parse_flow(chars: &[char], i: &mut usize) -> Option<Y> {
    *i += 1;
    let mut items = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let flush = |current: &mut String, quoted: &mut bool, items: &mut Vec<Y>| {
        if !current.trim().is_empty() || *quoted {
            items.push(Y::Str(unquote(current.trim())));
        }
        current.clear();
        *quoted = false;
    };
    while *i < chars.len() {
        let c = chars[*i];
        match c {
            '[' => {
                items.push(parse_flow(chars, i)?);
                continue;
            }
            ']' => {
                flush(&mut current, &mut quoted, &mut items);
                *i += 1;
                return Some(Y::Seq(items));
            }
            ',' => flush(&mut current, &mut quoted, &mut items),
            '"' | '\'' if current.trim().is_empty() => {
                quoted = true;
                current.push(c);
                *i += 1;
                while *i < chars.len() {
                    let d = chars[*i];
                    current.push(d);
                    if c == '"' && d == '\\' {
                        *i += 1;
                        if *i < chars.len() {
                            current.push(chars[*i]);
                        }
                    } else if d == c {
                        if c == '\'' && chars.get(*i + 1) == Some(&'\'') {
                            *i += 1;
                            current.push('\'');
                        } else {
                            break;
                        }
                    }
                    *i += 1;
                }
            }
            _ => current.push(c),
        }
        *i += 1;
    }
    None
}

impl YamlParser {
    /// Next non-blank, non-comment line as (indent, trimmed text); not consumed.
    fn peek(&mut self) -> Option<(usize, String)> {
        while self.pos < self.lines.len() {
            let trimmed = self.lines[self.pos].trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                self.pos += 1;
            } else {
                return Some((indent_of(&self.lines[self.pos]), trimmed.to_owned()));
            }
        }
        None
    }

    fn node(&mut self, min: usize) -> Y {
        let Some((indent, text)) = self.peek() else {
            return Y::Str(String::new());
        };
        if indent < min {
            return Y::Str(String::new());
        }
        if is_seq_marker(&text) {
            return self.sequence(indent);
        }
        if text.starts_with('[') {
            self.pos += 1;
            return self.flow(text);
        }
        if entry_split(&text).is_some() {
            return self.map(indent);
        }
        self.pos += 1;
        Y::Str(scalar(&text))
    }

    fn sequence(&mut self, indent: usize) -> Y {
        let mut items = Vec::new();
        while let Some((at, text)) = self.peek() {
            if at != indent || !is_seq_marker(&text) {
                break;
            }
            let rest = text[1..].trim_start();
            if rest.is_empty() {
                self.pos += 1;
                items.push(self.node(indent + 1));
            } else {
                // Re-read the item body as a line at its own column (handles `- key: v`).
                let column = indent + (text.len() - rest.len());
                self.lines[self.pos] = format!("{}{}", " ".repeat(column), rest);
                items.push(self.node(indent + 1));
            }
        }
        Y::Seq(items)
    }

    fn map(&mut self, indent: usize) -> Y {
        let mut entries: Vec<(String, Y)> = Vec::new();
        while let Some((at, text)) = self.peek() {
            if at != indent || is_seq_marker(&text) {
                break;
            }
            let Some((key, value)) = entry_split(&text) else {
                break;
            };
            self.pos += 1;
            let value = self.value(indent, &value);
            entries.push((key, value));
        }
        Y::Map(entries)
    }

    fn value(&mut self, indent: usize, raw: &str) -> Y {
        let value = strip_comment(raw);
        if value.is_empty() {
            return match self.peek() {
                Some((at, _)) if at > indent => self.node(indent + 1),
                Some((at, text)) if at == indent && is_seq_marker(&text) => self.sequence(indent),
                _ => Y::Str(String::new()),
            };
        }
        if value.starts_with('|') || value.starts_with('>') {
            return Y::Str(self.block(indent, &value));
        }
        if value.starts_with('[') {
            return self.flow(value);
        }
        Y::Str(scalar(&value))
    }

    fn flow(&mut self, first: String) -> Y {
        let mut text = first;
        loop {
            let chars: Vec<char> = text.chars().collect();
            let mut at = 0;
            if let Some(parsed) = parse_flow(&chars, &mut at) {
                return parsed;
            }
            if self.pos >= self.lines.len() {
                return Y::Seq(Vec::new());
            }
            text.push(' ');
            text.push_str(self.lines[self.pos].trim());
            self.pos += 1;
        }
    }

    fn block(&mut self, indent: usize, header: &str) -> String {
        let literal = header.starts_with('|');
        let strip = header.contains('-');
        let mut raw: Vec<String> = Vec::new();
        let mut block_indent: Option<usize> = None;
        while self.pos < self.lines.len() {
            let line = &self.lines[self.pos];
            if line.trim().is_empty() {
                raw.push(String::new());
                self.pos += 1;
                continue;
            }
            let at = indent_of(line);
            if at <= indent {
                break;
            }
            let base = *block_indent.get_or_insert(at);
            raw.push(line[base.min(at)..].to_owned());
            self.pos += 1;
        }
        while raw.last().is_some_and(String::is_empty) {
            raw.pop();
        }
        let mut out = String::new();
        if literal {
            out = raw.join("\n");
        } else {
            let mut after_text = false;
            for line in &raw {
                if line.is_empty() {
                    out.push('\n');
                    after_text = false;
                } else {
                    if after_text {
                        out.push(' ');
                    }
                    out.push_str(line);
                    after_text = true;
                }
            }
        }
        if !strip {
            out.push('\n');
        }
        out
    }
}

// ------------------------------------------------------------------------ glob

/// Existing directories matching a pnpm workspace pattern (`*` per segment only).
pub fn workspace_dirs(pattern: &str) -> Vec<PathBuf> {
    assert!(!pattern.contains("**"), "unsupported workspace glob {pattern}");
    let mut current = vec![root()];
    for segment in pattern.split('/') {
        let mut next = Vec::new();
        for base in current {
            if segment == "*" {
                for entry in fs::read_dir(&base).into_iter().flatten().flatten() {
                    if entry.path().is_dir() {
                        next.push(entry.path());
                    }
                }
            } else {
                next.push(base.join(segment));
            }
        }
        current = next;
    }
    current.sort();
    current
}

/// Posix path of `path` relative to the repository root.
pub fn rel(path: &Path) -> String {
    path.strip_prefix(root())
        .unwrap_or(path)
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}
