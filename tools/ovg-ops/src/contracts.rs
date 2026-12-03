//! Native `tools/check_contracts.py`: structural validation of the integrated OpenAPI
//! contracts (the six SDK-generated ones plus `foundation` and `collaboration-scope`) and the
//! presence of the permission registry and the generated SDK types of the six.
//!
//! No YAML or JSON-Schema crate is in Cargo.lock, so this carries a block/flow YAML
//! subset reader (enough for contracts/openapi/*.yaml: block maps and sequences, flow
//! maps/sequences, quoted and plain scalars, `|`/`>` block scalars, comments) and a
//! hand-written OpenAPI structural check.
//! shortcut: not the full OpenAPI meta-schema (no per-keyword JSON-Schema semantics,
//! no `$dynamicRef`, no remote `$ref`); upgrade by adding a locked validator crate.
//!
//! UNVERIFIED: not compiled or run.

use crate::args;
use crate::fsutil::repo_root;
use ovg_pyjson::J;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const CONTRACTS: [&str; 6] = [
    "auth-session",
    "tenant-core",
    "service-admin",
    "spatial-catalog",
    "map-workspace",
    "import-export",
];
/// Contracts that are validated but have no generated SDK types (`generate:contracts` does
/// not emit them): the Foundation health/record contract and the hand-written-client
/// collaboration scope contract (regions, data branches, feature versions, project lifecycle).
const VALIDATED_ONLY: [&str; 2] = ["foundation", "collaboration-scope"];
const METHODS: [&str; 8] = [
    "get", "put", "post", "delete", "options", "head", "patch", "trace",
];
const SCHEMA_TYPES: [&str; 7] = [
    "string", "number", "integer", "boolean", "array", "object", "null",
];

pub fn openapi_files(root: &Path) -> Vec<PathBuf> {
    CONTRACTS
        .iter()
        .chain(VALIDATED_ONLY.iter())
        .map(|name| root.join(format!("contracts/openapi/{name}-api.yaml")))
        .collect()
}

pub fn generated_files(root: &Path) -> Vec<PathBuf> {
    CONTRACTS
        .iter()
        .map(|name| root.join(format!("packages/client-sdk/src/generated/{name}.ts")))
        .collect()
}

pub fn validate_contracts(root: &Path) -> Vec<String> {
    let mut errors = Vec::new();
    for path in openapi_files(root) {
        let shown = crate::fsutil::rel_posix(root, &path);
        if !path.exists() {
            errors.push(format!("missing OpenAPI contract: {shown}"));
            continue;
        }
        match load_document(&path) {
            Ok(spec) => {
                let base = path.parent().unwrap_or(root);
                errors.extend(
                    validate_spec(&spec, base)
                        .into_iter()
                        .map(|error| format!("{shown}: {error}")),
                );
            }
            Err(error) => errors.push(format!("{shown}: {error}")),
        }
    }
    if !root
        .join("contracts/permissions/permission-registry.md")
        .exists()
    {
        errors.push("missing permission-registry.md".to_owned());
    }
    for path in generated_files(root) {
        if !path.exists() {
            errors.push(format!(
                "missing generated contract types: {}",
                crate::fsutil::rel_posix(root, &path)
            ));
        }
    }
    errors
}

pub fn run(rest: &[String]) -> i32 {
    let parsed = match args::parse(rest, &["root"], &[]) {
        Ok(parsed) => parsed,
        Err(message) => {
            eprintln!("usage: ovg-ops check-contracts [--root DIR]\nerror: {message}");
            return 2;
        }
    };
    let root = match repo_root(parsed.opt("root")) {
        Ok(root) => root,
        Err(message) => {
            eprintln!("{message}");
            return 2;
        }
    };
    let errors = validate_contracts(&root);
    if !errors.is_empty() {
        for error in errors {
            println!("CONTRACT ERROR: {error}");
        }
        return 1;
    }
    println!("OpenAPI contracts: OK");
    0
}

// ---------------------------------------------------------------- document loading

fn load_document(path: &Path) -> Result<J, String> {
    let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
    if path.extension().is_some_and(|ext| ext == "json") {
        return ovg_pyjson::parse(&text);
    }
    parse_yaml(&text)
}

// ---------------------------------------------------------------- YAML subset reader

struct Line {
    indent: usize,
    text: String,
    raw: String,
}

fn strip_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut quote: Option<u8> = None;
    let mut index = 0;
    while index < bytes.len() {
        let c = bytes[index];
        match quote {
            Some(q) => {
                if c == b'\\' && q == b'"' {
                    index += 1;
                } else if c == q {
                    quote = None;
                }
            }
            None => {
                let starts_token = index == 0
                    || matches!(bytes[index - 1], b' ' | b':' | b'-' | b',' | b'[' | b'{');
                if (c == b'"' || c == b'\'') && starts_token {
                    quote = Some(c);
                } else if c == b'#' && (index == 0 || bytes[index - 1] == b' ') {
                    return &line[..index];
                }
            }
        }
        index += 1;
    }
    line
}

pub fn parse_yaml(text: &str) -> Result<J, String> {
    let mut lines: Vec<Line> = Vec::new();
    for raw in text.lines() {
        if raw.contains('\t') && raw.trim_start_matches(' ').starts_with('\t') {
            return Err("tab indentation is not valid YAML".to_owned());
        }
        let stripped = strip_comment(raw).trim_end();
        if stripped.trim().is_empty() || stripped.trim() == "---" {
            // shortcut: blank lines inside block scalars are dropped, folding paragraphs together.
            continue;
        }
        let indent = stripped.len() - stripped.trim_start_matches(' ').len();
        lines.push(Line {
            indent,
            text: stripped[indent..].to_owned(),
            raw: raw.to_owned(),
        });
    }
    if lines.is_empty() {
        return Ok(J::Null);
    }
    let mut pos = 0;
    let indent = lines[0].indent;
    let value = parse_node(&mut lines, &mut pos, indent, &mut Vec::new())?;
    if pos < lines.len() {
        return Err(format!("unexpected content: {}", lines[pos].text));
    }
    Ok(value)
}

fn is_seq_item(text: &str) -> bool {
    text == "-" || text.starts_with("- ")
}

/// JSON-pointer style location (`#/a/b/0`) used in reader errors.
fn pointer(path: &[String]) -> String {
    let mut out = "#".to_owned();
    for segment in path {
        out.push('/');
        out.push_str(segment);
    }
    out
}

/// PyYAML and most readers silently keep the last duplicate; for a contract that hides a
/// copy-paste mistake, so every duplicate mapping key is an error that names its location.
fn duplicate_key(path: &[String], key: &str) -> String {
    format!("duplicate key `{key}` in mapping at {}", pointer(path))
}

fn parse_node(
    lines: &mut Vec<Line>,
    pos: &mut usize,
    indent: usize,
    path: &mut Vec<String>,
) -> Result<J, String> {
    let text = lines[*pos].text.clone();
    if is_seq_item(&text) {
        return parse_seq(lines, pos, indent, path);
    }
    if split_key(&text).is_some() {
        return parse_map(lines, pos, indent, path);
    }
    let value = gather_scalar(lines, pos, indent);
    parse_inline(&value, path)
}

fn parse_seq(
    lines: &mut Vec<Line>,
    pos: &mut usize,
    indent: usize,
    path: &mut Vec<String>,
) -> Result<J, String> {
    let mut items = Vec::new();
    while *pos < lines.len() && lines[*pos].indent == indent && is_seq_item(&lines[*pos].text) {
        path.push(items.len().to_string());
        let rest = lines[*pos].text[1..].trim_start().to_owned();
        if rest.is_empty() {
            *pos += 1;
            if *pos < lines.len() && lines[*pos].indent > indent {
                let child = lines[*pos].indent;
                items.push(parse_node(lines, pos, child, path)?);
            } else {
                items.push(J::Null);
            }
            path.pop();
            continue;
        }
        let offset = lines[*pos].text.len() - rest.len();
        lines[*pos].indent = indent + offset;
        lines[*pos].text = rest.clone();
        if split_key(&rest).is_none() && !is_seq_item(&rest) {
            let joined = gather_scalar(lines, pos, indent);
            items.push(parse_inline(&joined, path)?);
        } else {
            let child = lines[*pos].indent;
            items.push(parse_node(lines, pos, child, path)?);
        }
        path.pop();
    }
    Ok(J::Arr(items))
}

fn parse_map(
    lines: &mut Vec<Line>,
    pos: &mut usize,
    indent: usize,
    path: &mut Vec<String>,
) -> Result<J, String> {
    let mut entries: Vec<(String, J)> = Vec::new();
    while *pos < lines.len() && lines[*pos].indent == indent && !is_seq_item(&lines[*pos].text) {
        let text = lines[*pos].text.clone();
        let Some((key, rest)) = split_key(&text) else {
            return Err(format!("expected a mapping entry, found: {text}"));
        };
        if entries.iter().any(|(existing, _)| *existing == key) {
            return Err(duplicate_key(path, &key));
        }
        path.push(key.clone());
        let rest = rest.trim().to_owned();
        let value = if rest.is_empty() {
            *pos += 1;
            if *pos < lines.len()
                && (lines[*pos].indent > indent
                    || (lines[*pos].indent == indent && is_seq_item(&lines[*pos].text)))
            {
                let child = lines[*pos].indent;
                parse_node(lines, pos, child, path)?
            } else {
                J::Null
            }
        } else if rest.starts_with('|') || rest.starts_with('>') {
            *pos += 1;
            block_scalar(lines, pos, indent, &rest)
        } else {
            lines[*pos].text = rest;
            let joined = gather_scalar(lines, pos, indent);
            parse_inline(&joined, path)?
        };
        path.pop();
        entries.push((key, value));
    }
    Ok(J::Obj(entries))
}

/// Bracket depth of a flow collection, ignoring quoted text.
fn flow_depth(text: &str) -> i32 {
    let mut level = 0;
    let mut quote: Option<char> = None;
    let mut prev = ' ';
    for c in text.chars() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
            }
            None => {
                if (c == '"' || c == '\'') && matches!(prev, ' ' | ':' | ',' | '[' | '{') {
                    quote = Some(c);
                } else if c == '{' || c == '[' {
                    level += 1;
                } else if c == '}' || c == ']' {
                    level -= 1;
                }
            }
        }
        prev = c;
    }
    level
}

/// Joins the current line with the continuation lines of a multi-line scalar or flow collection.
fn gather_scalar(lines: &[Line], pos: &mut usize, indent: usize) -> String {
    let mut value = lines[*pos].text.clone();
    *pos += 1;
    if value.starts_with('{') || value.starts_with('[') {
        while flow_depth(&value) > 0 && *pos < lines.len() {
            value.push(' ');
            value.push_str(lines[*pos].text.trim());
            *pos += 1;
        }
    } else {
        while *pos < lines.len() && lines[*pos].indent > indent {
            value.push(' ');
            value.push_str(lines[*pos].text.trim());
            *pos += 1;
        }
    }
    value
}

fn block_scalar(lines: &[Line], pos: &mut usize, indent: usize, header: &str) -> J {
    let literal = header.starts_with('|');
    let strip = header.contains('-');
    let mut collected: Vec<String> = Vec::new();
    while *pos < lines.len() && lines[*pos].indent > indent {
        collected.push(lines[*pos].raw.trim().to_owned());
        *pos += 1;
    }
    let mut text = if literal {
        collected.join("\n")
    } else {
        collected.join(" ")
    };
    if !strip && !text.is_empty() {
        text.push('\n');
    }
    J::Str(text)
}

/// `key: rest` for a block mapping line, or `None` when the line is not a mapping entry.
fn split_key(text: &str) -> Option<(String, String)> {
    if text.starts_with('{') || text.starts_with('[') || is_seq_item(text) {
        return None;
    }
    let bytes = text.as_bytes();
    if bytes[0] == b'"' || bytes[0] == b'\'' {
        let quote = bytes[0];
        let mut index = 1;
        while index < bytes.len() {
            if bytes[index] == b'\\' && quote == b'"' {
                index += 2;
                continue;
            }
            if bytes[index] == quote {
                if quote == b'\'' && bytes.get(index + 1) == Some(&b'\'') {
                    index += 2;
                    continue;
                }
                break;
            }
            index += 1;
        }
        let after = text.get(index + 1..)?;
        let rest = after.strip_prefix(':')?;
        if !(rest.is_empty() || rest.starts_with(' ')) {
            return None;
        }
        let key = unquote(&text[..=index]).ok()?;
        return Some((key, rest.to_owned()));
    }
    let mut search = 0;
    while let Some(found) = text[search..].find(':') {
        let at = search + found;
        let after = &text[at + 1..];
        if after.is_empty() || after.starts_with(' ') {
            return Some((text[..at].trim().to_owned(), after.to_owned()));
        }
        search = at + 1;
    }
    None
}

fn unquote(token: &str) -> Result<String, String> {
    let mut chars = token.chars();
    let quote = chars.next().ok_or("empty scalar")?;
    let body: Vec<char> = token[1..token.len() - 1].chars().collect();
    let mut out = String::new();
    let mut index = 0;
    while index < body.len() {
        let c = body[index];
        if quote == '\'' {
            if c == '\'' && body.get(index + 1) == Some(&'\'') {
                out.push('\'');
                index += 2;
                continue;
            }
            out.push(c);
        } else if c == '\\' {
            index += 1;
            match body.get(index) {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('0') => out.push('\0'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('/') => out.push('/'),
                Some(other) => {
                    out.push('\\');
                    out.push(*other);
                }
                None => return Err("dangling escape".to_owned()),
            }
        } else {
            out.push(c);
        }
        index += 1;
    }
    Ok(out)
}

fn plain_scalar(text: &str) -> J {
    let text = text.trim();
    match text {
        "" | "~" | "null" | "Null" | "NULL" => return J::Null,
        "true" | "True" | "TRUE" => return J::Bool(true),
        "false" | "False" | "FALSE" => return J::Bool(false),
        _ => {}
    }
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
        return J::Int(text.trim_start_matches('+').to_owned());
    }
    let float_ok = !digits.is_empty()
        && digits.bytes().any(|b| b.is_ascii_digit())
        && digits
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'-' | b'+'))
        && text.parse::<f64>().is_ok();
    if float_ok {
        return J::Float(text.trim_start_matches('+').to_owned());
    }
    J::Str(text.to_owned())
}

/// A scalar or a (possibly nested) flow collection on one logical line.
fn parse_inline(text: &str, path: &[String]) -> Result<J, String> {
    let text = text.trim();
    let mut flow = Flow {
        chars: text.chars().collect(),
        pos: 0,
        path: path.to_vec(),
    };
    let value = flow.value(false)?;
    flow.skip_ws();
    if flow.pos != flow.chars.len() {
        return Err(format!("unexpected trailing text in: {text}"));
    }
    Ok(value)
}

struct Flow {
    chars: Vec<char>,
    pos: usize,
    /// Location of the value being read, for duplicate-key errors inside flow mappings.
    path: Vec<String>,
}

impl Flow {
    fn skip_ws(&mut self) {
        while self.chars.get(self.pos).is_some_and(|c| c.is_whitespace()) {
            self.pos += 1;
        }
    }

    fn quoted(&mut self) -> Result<String, String> {
        let quote = self.chars[self.pos];
        let start = self.pos;
        self.pos += 1;
        while self.pos < self.chars.len() {
            let c = self.chars[self.pos];
            if c == '\\' && quote == '"' {
                self.pos += 2;
                continue;
            }
            if c == quote {
                if quote == '\'' && self.chars.get(self.pos + 1) == Some(&'\'') {
                    self.pos += 2;
                    continue;
                }
                self.pos += 1;
                let token: String = self.chars[start..self.pos].iter().collect();
                return unquote(&token);
            }
            self.pos += 1;
        }
        Err("unterminated quoted scalar".to_owned())
    }

    fn plain(&mut self, in_flow: bool) -> String {
        let start = self.pos;
        while let Some(&c) = self.chars.get(self.pos) {
            if in_flow {
                if matches!(c, ',' | '}' | ']') {
                    break;
                }
                if c == ':'
                    && self
                        .chars
                        .get(self.pos + 1)
                        .is_none_or(|n| n.is_whitespace() || matches!(n, ',' | '}' | ']'))
                {
                    break;
                }
            }
            self.pos += 1;
        }
        self.chars[start..self.pos].iter().collect::<String>()
    }

    fn value(&mut self, in_flow: bool) -> Result<J, String> {
        self.skip_ws();
        match self.chars.get(self.pos) {
            Some('{') => self.map(),
            Some('[') => self.seq(),
            Some('"' | '\'') => Ok(J::Str(self.quoted()?)),
            _ => Ok(plain_scalar(&self.plain(in_flow))),
        }
    }

    fn seq(&mut self) -> Result<J, String> {
        self.pos += 1;
        let mut items = Vec::new();
        loop {
            self.skip_ws();
            match self.chars.get(self.pos) {
                Some(']') => {
                    self.pos += 1;
                    return Ok(J::Arr(items));
                }
                None => return Err("unterminated flow sequence".to_owned()),
                _ => {}
            }
            items.push(self.value(true)?);
            self.skip_ws();
            if self.chars.get(self.pos) == Some(&',') {
                self.pos += 1;
            }
        }
    }

    fn map(&mut self) -> Result<J, String> {
        self.pos += 1;
        let mut entries: Vec<(String, J)> = Vec::new();
        loop {
            self.skip_ws();
            match self.chars.get(self.pos) {
                Some('}') => {
                    self.pos += 1;
                    return Ok(J::Obj(entries));
                }
                None => return Err("unterminated flow mapping".to_owned()),
                _ => {}
            }
            let key = match self.chars.get(self.pos) {
                Some('"' | '\'') => self.quoted()?,
                _ => self.plain(true).trim().to_owned(),
            };
            self.skip_ws();
            let value = if self.chars.get(self.pos) == Some(&':') {
                self.pos += 1;
                self.value(true)?
            } else {
                J::Null
            };
            if entries.iter().any(|(existing, _)| *existing == key) {
                return Err(duplicate_key(&self.path, &key));
            }
            entries.push((key, value));
            self.skip_ws();
            if self.chars.get(self.pos) == Some(&',') {
                self.pos += 1;
            }
        }
    }
}

// ---------------------------------------------------------------- OpenAPI structure

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok());
            if let Some(value) = hex {
                out.push(value);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn resolve_pointer<'a>(root: &'a J, pointer: &str) -> Option<&'a J> {
    let mut node = root;
    let body = pointer.strip_prefix('#').unwrap_or(pointer);
    if body.is_empty() {
        return Some(node);
    }
    for token in body.strip_prefix('/')?.split('/') {
        let token = percent_decode(token).replace("~1", "/").replace("~0", "~");
        node = match node {
            J::Obj(_) => node.get(&token)?,
            J::Arr(items) => items.get(token.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(node)
}

struct Checker<'a> {
    root: &'a J,
    base: &'a Path,
    errors: Vec<String>,
    operation_ids: BTreeSet<String>,
}

pub fn validate_spec(spec: &J, base: &Path) -> Vec<String> {
    let mut checker = Checker {
        root: spec,
        base,
        errors: Vec::new(),
        operation_ids: BTreeSet::new(),
    };
    checker.document();
    checker.errors
}

fn is_name(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn is_status(key: &str) -> bool {
    let b = key.as_bytes();
    key == "default"
        || (b.len() == 3
            && (b'1'..=b'5').contains(&b[0])
            && ((b[1].is_ascii_digit() && b[2].is_ascii_digit()) || &b[1..] == b"XX"))
}

fn path_template_names(path: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut rest = path;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else {
            break;
        };
        names.push(rest[open + 1..open + close].to_owned());
        rest = &rest[open + close + 1..];
    }
    names
}

impl Checker<'_> {
    fn err(&mut self, at: &str, message: &str) {
        self.errors.push(format!("{at}: {message}"));
    }

    fn document(&mut self) {
        let root = self.root;
        if root.as_object().is_none() {
            self.err("#", "document must be a mapping");
            return;
        }
        match root.get("openapi").and_then(J::as_str) {
            Some(version) if version.starts_with("3.") => {}
            _ => self.err("#/openapi", "expected a 3.x version string"),
        }
        match root.get("info") {
            Some(info) => {
                for field in ["title", "version"] {
                    if info.get(field).and_then(J::as_str).is_none() {
                        self.err("#/info", &format!("missing string field `{field}`"));
                    }
                }
            }
            None => self.err("#", "missing `info`"),
        }
        if root.get("paths").is_none()
            && root.get("components").is_none()
            && root.get("webhooks").is_none()
        {
            self.err("#", "expected `paths`, `components` or `webhooks`");
        }
        if let Some(paths) = root.get("paths") {
            self.paths(paths);
        }
        if let Some(components) = root.get("components") {
            self.components(components);
        }
        self.refs(root, "#");
    }

    fn paths(&mut self, paths: &J) {
        let Some(entries) = paths.as_object() else {
            self.err("#/paths", "must be a mapping");
            return;
        };
        for (path, item) in entries {
            let at = format!("#/paths/{path}");
            if !path.starts_with('/') && !path.starts_with("x-") {
                self.err(&at, "path must start with `/`");
                continue;
            }
            let Some(item_entries) = item.as_object() else {
                self.err(&at, "path item must be a mapping");
                continue;
            };
            let shared = item.get("parameters");
            for (key, operation) in item_entries {
                if METHODS.contains(&key.as_str()) {
                    self.operation(path, key, operation, shared);
                } else if !matches!(
                    key.as_str(),
                    "parameters" | "summary" | "description" | "servers" | "$ref"
                ) && !key.starts_with("x-")
                {
                    self.err(&at, &format!("unknown path item field `{key}`"));
                }
            }
        }
    }

    fn resolved<'s>(&'s self, node: &'s J) -> &'s J {
        if let Some(target) = node.get("$ref").and_then(J::as_str) {
            if target.starts_with('#') {
                return resolve_pointer(self.root, target).unwrap_or(node);
            }
        }
        node
    }

    fn parameters(&mut self, list: &J, at: &str) -> Vec<(String, String)> {
        let mut seen: Vec<(String, String)> = Vec::new();
        let Some(items) = list.as_array() else {
            self.err(at, "`parameters` must be a sequence");
            return seen;
        };
        for (index, item) in items.iter().enumerate() {
            let here = format!("{at}/{index}");
            let param = self.resolved(item).clone();
            let name = param.get("name").and_then(J::as_str);
            let place = param.get("in").and_then(J::as_str);
            let (Some(name), Some(place)) = (name, place) else {
                self.err(&here, "parameter needs string `name` and `in`");
                continue;
            };
            if !matches!(place, "query" | "header" | "path" | "cookie") {
                self.err(&here, &format!("invalid parameter location `{place}`"));
            }
            if place == "path" && !param.get("required").is_some_and(J::is_true) {
                self.err(
                    &here,
                    &format!("path parameter `{name}` must be required: true"),
                );
            }
            if param.get("schema").is_none() && param.get("content").is_none() {
                self.err(&here, "parameter needs `schema` or `content`");
            }
            if let Some(schema) = param.get("schema") {
                self.schema(schema, &format!("{here}/schema"));
            }
            let pair = (name.to_owned(), place.to_owned());
            if seen.contains(&pair) {
                self.err(&here, &format!("duplicate parameter `{name}` in `{place}`"));
            }
            seen.push(pair);
        }
        seen
    }

    fn operation(&mut self, path: &str, method: &str, operation: &J, shared: Option<&J>) {
        let at = format!("#/paths/{path}/{method}");
        if operation.as_object().is_none() {
            self.err(&at, "operation must be a mapping");
            return;
        }
        if let Some(id) = operation.get("operationId") {
            match id.as_str() {
                Some(id) if !self.operation_ids.insert(id.to_owned()) => {
                    self.err(&at, &format!("duplicate operationId `{id}`"));
                }
                Some(_) => {}
                None => self.err(&at, "operationId must be a string"),
            }
        }
        let mut declared = Vec::new();
        if let Some(shared) = shared {
            declared.extend(self.parameters(shared, &format!("#/paths/{path}/parameters")));
        }
        if let Some(own) = operation.get("parameters") {
            let own = self.parameters(own, &format!("{at}/parameters"));
            for pair in own {
                declared.retain(|existing| *existing != pair);
                declared.push(pair);
            }
        }
        let template = path_template_names(path);
        for name in &template {
            if !declared.iter().any(|(n, p)| n == name && p == "path") {
                self.err(
                    &at,
                    &format!("path variable `{name}` has no path parameter"),
                );
            }
        }
        for (name, place) in &declared {
            if place == "path" && !template.contains(name) {
                self.err(
                    &at,
                    &format!("path parameter `{name}` is not in the path template"),
                );
            }
        }
        if let Some(body) = operation.get("requestBody") {
            let body = self.resolved(body).clone();
            match body.get("content") {
                Some(content) => self.content(content, &format!("{at}/requestBody/content")),
                None if body.get("$ref").is_some() => {}
                None => self.err(&at, "requestBody needs `content`"),
            }
        }
        match operation.get("responses").and_then(J::as_object) {
            Some(responses) if !responses.is_empty() => {
                for (code, response) in responses {
                    let here = format!("{at}/responses/{code}");
                    if !is_status(code) && !code.starts_with("x-") {
                        self.err(&here, "invalid response status key");
                    }
                    let response = self.resolved(response).clone();
                    if response.get("$ref").is_none()
                        && response.get("description").and_then(J::as_str).is_none()
                    {
                        self.err(&here, "response needs a `description`");
                    }
                    if let Some(content) = response.get("content") {
                        self.content(content, &format!("{here}/content"));
                    }
                }
            }
            _ => self.err(&at, "`responses` must be a non-empty mapping"),
        }
        if let Some(security) = operation.get("security") {
            self.security(security, &at);
        }
    }

    fn security(&mut self, security: &J, at: &str) {
        let Some(requirements) = security.as_array() else {
            self.err(at, "`security` must be a sequence");
            return;
        };
        let schemes = self
            .root
            .get("components")
            .and_then(|c| c.get("securitySchemes"))
            .and_then(J::as_object);
        for requirement in requirements {
            let Some(entries) = requirement.as_object() else {
                self.err(at, "security requirement must be a mapping");
                continue;
            };
            for (name, _) in entries {
                if schemes.is_some_and(|known| !known.iter().any(|(k, _)| k == name)) {
                    self.err(at, &format!("unknown security scheme `{name}`"));
                }
            }
        }
    }

    fn content(&mut self, content: &J, at: &str) {
        let Some(types) = content.as_object() else {
            self.err(at, "`content` must be a mapping");
            return;
        };
        for (media, body) in types {
            if let Some(schema) = body.get("schema") {
                self.schema(schema, &format!("{at}/{media}/schema"));
            }
        }
    }

    fn components(&mut self, components: &J) {
        let Some(sections) = components.as_object() else {
            self.err("#/components", "must be a mapping");
            return;
        };
        for (section, body) in sections {
            if section.starts_with("x-") {
                continue;
            }
            let Some(entries) = body.as_object() else {
                self.err(&format!("#/components/{section}"), "must be a mapping");
                continue;
            };
            for (name, value) in entries {
                let at = format!("#/components/{section}/{name}");
                if !is_name(name) {
                    self.err(&at, "component name must match ^[a-zA-Z0-9._-]+$");
                }
                match section.as_str() {
                    "schemas" => self.schema(value, &at),
                    "securitySchemes" => {
                        let kind = value.get("type").and_then(J::as_str);
                        if value.get("$ref").is_none()
                            && !matches!(
                                kind,
                                Some("apiKey" | "http" | "oauth2" | "openIdConnect" | "mutualTLS")
                            )
                        {
                            self.err(&at, "invalid security scheme type");
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn schema(&mut self, node: &J, at: &str) {
        if matches!(node, J::Bool(_)) {
            return;
        }
        if node.as_object().is_none() {
            self.err(at, "schema must be a mapping");
            return;
        }
        if node.get("$ref").is_some() {
            return;
        }
        match node.get("type") {
            None => {}
            Some(J::Str(kind)) => {
                if !SCHEMA_TYPES.contains(&kind.as_str()) {
                    self.err(at, &format!("invalid schema type `{kind}`"));
                }
            }
            Some(J::Arr(kinds)) if !kinds.is_empty() => {
                for kind in kinds {
                    if !kind.as_str().is_some_and(|k| SCHEMA_TYPES.contains(&k)) {
                        self.err(at, "invalid entry in schema type list");
                    }
                }
            }
            Some(_) => self.err(at, "`type` must be a string or non-empty list"),
        }
        if let Some(values) = node.get("enum") {
            if !values.as_array().is_some_and(|v| !v.is_empty()) {
                self.err(at, "`enum` must be a non-empty sequence");
            }
        }
        if let Some(required) = node.get("required") {
            let ok = required
                .as_array()
                .is_some_and(|items| items.iter().all(|i| i.as_str().is_some()));
            if !ok {
                self.err(at, "`required` must be a sequence of strings");
            }
        }
        for numeric in ["minimum", "maximum", "multipleOf"] {
            if let Some(value) = node.get(numeric) {
                if !matches!(value, J::Int(_) | J::Float(_)) {
                    self.err(at, &format!("`{numeric}` must be a number"));
                }
            }
        }
        for count in [
            "minLength",
            "maxLength",
            "minItems",
            "maxItems",
            "minProperties",
            "maxProperties",
        ] {
            if let Some(value) = node.get(count) {
                if !value.as_i64().is_some_and(|n| n >= 0) {
                    self.err(at, &format!("`{count}` must be a non-negative integer"));
                }
            }
        }
        if let Some(properties) = node.get("properties") {
            match properties.as_object() {
                Some(entries) => {
                    for (name, child) in entries {
                        self.schema(child, &format!("{at}/properties/{name}"));
                    }
                }
                None => self.err(at, "`properties` must be a mapping"),
            }
        }
        if let Some(items) = node.get("items") {
            self.schema(items, &format!("{at}/items"));
        }
        if let Some(extra) = node.get("additionalProperties") {
            self.schema(extra, &format!("{at}/additionalProperties"));
        }
        for combiner in ["allOf", "anyOf", "oneOf"] {
            if let Some(list) = node.get(combiner) {
                match list.as_array() {
                    Some(items) if !items.is_empty() => {
                        for (index, child) in items.iter().enumerate() {
                            self.schema(child, &format!("{at}/{combiner}/{index}"));
                        }
                    }
                    _ => self.err(at, &format!("`{combiner}` must be a non-empty sequence")),
                }
            }
        }
        if let Some(negated) = node.get("not") {
            self.schema(negated, &format!("{at}/not"));
        }
    }

    /// Every `$ref` must resolve: local pointers inside this document, or a relative file.
    fn refs(&mut self, node: &J, at: &str) {
        match node {
            J::Obj(entries) => {
                for (key, value) in entries {
                    if key == "$ref" {
                        if let Some(target) = value.as_str() {
                            self.check_ref(target, at);
                        }
                    } else {
                        self.refs(value, &format!("{at}/{key}"));
                    }
                }
            }
            J::Arr(items) => {
                for (index, value) in items.iter().enumerate() {
                    self.refs(value, &format!("{at}/{index}"));
                }
            }
            _ => {}
        }
    }

    fn check_ref(&mut self, target: &str, at: &str) {
        if target.starts_with('#') {
            if resolve_pointer(self.root, target).is_none() {
                self.err(at, &format!("unresolvable $ref `{target}`"));
            }
            return;
        }
        if target.contains("://") {
            self.err(at, &format!("remote $ref `{target}` is not allowed"));
            return;
        }
        let (file, pointer) = target.split_once('#').unwrap_or((target, ""));
        let path = self.base.join(file);
        match load_document(&path) {
            Ok(document) => {
                if !pointer.is_empty()
                    && resolve_pointer(&document, &format!("#{pointer}")).is_none()
                {
                    self.err(at, &format!("unresolvable $ref `{target}`"));
                }
            }
            Err(error) => self.err(at, &format!("cannot load $ref `{target}`: {error}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    #[test]
    fn yaml_subset_reads_block_flow_and_scalars() {
        let doc = parse_yaml(
            "a:\n  - { x: 1, y: [a, \"b c\"] }\n  - plain text value\nb: >-\n  folded\n  text\n\"200\": { description: Redirect to provider }\nc: ~\n",
        )
        .unwrap();
        assert_eq!(doc.get("a").unwrap().as_array().unwrap().len(), 2);
        assert_eq!(doc.get("b").and_then(J::as_str), Some("folded text"));
        assert_eq!(
            doc.get("200")
                .and_then(|v| v.get("description"))
                .and_then(J::as_str),
            Some("Redirect to provider")
        );
        assert_eq!(doc.get("c"), Some(&J::Null));
    }

    #[test]
    fn rejects_unresolvable_ref_and_missing_responses() {
        let spec = parse_yaml(
            "openapi: 3.1.0\ninfo: { title: t, version: '1' }\npaths:\n  /a/{id}:\n    get:\n      operationId: a\n      responses: {}\n  /b:\n    get:\n      operationId: b\n      responses:\n        \"200\":\n          description: ok\n          content:\n            application/json:\n              schema: { $ref: \"#/components/schemas/Missing\" }\n",
        )
        .unwrap();
        let errors = validate_spec(&spec, Path::new("."));
        assert!(errors.iter().any(|e| e.contains("non-empty mapping")));
        assert!(errors.iter().any(|e| e.contains("path variable `id`")));
        assert!(errors.iter().any(|e| e.contains("Missing")));
    }

    #[test]
    fn accepts_a_minimal_valid_document() {
        let spec = parse_yaml(
            "openapi: 3.1.0\ninfo: { title: t, version: '1' }\npaths:\n  /a/{id}:\n    parameters:\n      - { in: path, name: id, required: true, schema: { type: string } }\n    get:\n      operationId: a\n      responses:\n        \"200\": { description: ok }\n",
        )
        .unwrap();
        assert_eq!(validate_spec(&spec, Path::new(".")), Vec::<String>::new());
    }

    #[test]
    fn integrated_contracts_validate() {
        assert_eq!(validate_contracts(&repo()), Vec::<String>::new());
    }

    #[test]
    fn validated_only_contracts_are_listed_without_generated_types() {
        let root = repo();
        for name in VALIDATED_ONLY {
            assert!(openapi_files(&root)
                .contains(&root.join(format!("contracts/openapi/{name}-api.yaml"))));
            assert!(!generated_files(&root)
                .contains(&root.join(format!("packages/client-sdk/src/generated/{name}.ts"))));
        }
    }

    #[test]
    fn duplicate_mapping_keys_are_errors_that_name_their_location() {
        // PyYAML keeps the last value silently; here it is a contract error with a path.
        let block = "components:\n  schemas:\n    CreatedDataBranch:\n      properties:\n        review_required: {type: boolean}\n        status: {type: string}\n        review_required: {type: boolean}\n";
        let error = parse_yaml(block).unwrap_err();
        assert_eq!(
            error,
            "duplicate key `review_required` in mapping at #/components/schemas/CreatedDataBranch/properties"
        );
        let top = parse_yaml("a: 1\nb: 2\na: 3\n").unwrap_err();
        assert_eq!(top, "duplicate key `a` in mapping at #");
        // inside a sequence item and inside a flow mapping
        let item = parse_yaml("list:\n  - name: x\n    name: y\n").unwrap_err();
        assert_eq!(item, "duplicate key `name` in mapping at #/list/0");
        let flow = parse_yaml("m:\n  k: {a: 1, a: 2}\n").unwrap_err();
        assert_eq!(flow, "duplicate key `a` in mapping at #/m/k");
        // the same key in different mappings is fine
        assert!(parse_yaml("x:\n  a: 1\ny:\n  a: 2\n").is_ok());
        // and validate_contracts reports the failing file
        let dir = std::env::temp_dir().join(format!("ovg-dup-key-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("contracts/openapi")).unwrap();
        std::fs::write(dir.join("contracts/openapi/foundation-api.yaml"), block).unwrap();
        let errors = validate_contracts(&dir);
        assert!(errors
            .iter()
            .any(|e| e.starts_with("contracts/openapi/foundation-api.yaml: duplicate key")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn collaboration_and_foundation_contracts_parse_with_the_subset_reader() {
        let root = repo();
        // Lower bounds: routes are added over time, so only a shrinking contract fails here.
        for (name, at_least) in [("collaboration-scope", 25), ("foundation", 4)] {
            let spec = load_document(&root.join(format!("contracts/openapi/{name}-api.yaml")))
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            let paths = spec.get("paths").and_then(J::as_object).map_or(0, Vec::len);
            assert!(
                paths >= at_least,
                "{name}: {paths} paths, expected at least {at_least}"
            );
            assert_eq!(
                validate_spec(&spec, &root.join("contracts/openapi")),
                Vec::<String>::new()
            );
        }
    }

    #[test]
    fn flow_maps_keep_commas_inside_descriptions_as_null_keys() {
        // collaboration-scope-api.yaml writes `{description: Up to 200 branches, newest first, ...}`;
        // YAML reads the middle segment as a key with a null value, and braces inside a block
        // description (`branch-merge-{branch_id}`) stay plain text.
        let doc = parse_yaml(
            "r: {description: Up to 200 branches, newest first, content: {a: 1}}
d: Submits branch-merge-{branch_id}-{draft_revision}. Retrying is safe.
",
        )
        .unwrap();
        let r = doc.get("r").unwrap();
        assert_eq!(
            r.get("description").and_then(J::as_str),
            Some("Up to 200 branches")
        );
        assert_eq!(r.get("newest first"), Some(&J::Null));
        assert!(r.get("content").and_then(|c| c.get("a")).is_some());
        assert_eq!(
            doc.get("d").and_then(J::as_str),
            Some("Submits branch-merge-{branch_id}-{draft_revision}. Retrying is safe.")
        );
    }

    #[test]
    fn covers_every_integrated_contract() {
        let root = repo();
        for name in CONTRACTS {
            assert!(openapi_files(&root)
                .contains(&root.join(format!("contracts/openapi/{name}-api.yaml"))));
            assert!(generated_files(&root)
                .contains(&root.join(format!("packages/client-sdk/src/generated/{name}.ts"))));
        }
    }
}
