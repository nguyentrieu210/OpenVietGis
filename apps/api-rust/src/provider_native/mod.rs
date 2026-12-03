//! Native E12 external provider engine: Rust port of the retained Python
//! reference (`domains/external_sources/{domain,provider,tile_provider,
//! geotiff_provider,cog_provider}.py`) with the same operator-profile
//! approval, limits, error codes/messages and output fields.
//!
//! Fetching is injected (`Fetch`/`RangeFetch`) so the format logic is tested
//! with fixtures; production uses `transport` (a request target the HTTP client
//! would re-encode takes `raw_target`). Every outcome is final; no variant is
//! delegated to an interpreter.
mod json;
mod png;
mod raw_target;
#[cfg(test)]
mod replay_compare;
mod tiff;
mod tile;
pub(crate) mod transport;
mod xml;

use axum::http::StatusCode;
use json::{PyStr, J};
use serde_json::{json, Map, Value};
use unicode_general_category::{get_general_category, GeneralCategory};

pub(super) const XML_MAX: usize = 512 * 1024;
pub(super) const MAP_MAX: usize = 2 * 1024 * 1024;
pub(super) const GEOJSON_MAX: usize = 512 * 1024;
const FEATURE_LIMIT: usize = 100;
pub(super) const MAP_SIZE: u32 = 256;
pub(super) const RADIUS: f64 = 6378137.0;
pub(super) const HALF: f64 = std::f64::consts::PI * RADIUS;

pub(super) type BBox = [f64; 4];

#[derive(Debug)]
pub(crate) enum Fail {
    /// Final customer-safe error: 403, 422 or 502 with `{code,message,details?}`.
    Domain(StatusCode, Value),
}

pub(crate) fn unavailable() -> Fail {
    Fail::Domain(
        StatusCode::BAD_GATEWAY,
        json!({
            "code": "PROVIDER_UNAVAILABLE",
            "message": "external provider response could not be verified",
            "details": {"availability": "unavailable"}
        }),
    )
}

pub(super) fn forbidden(code: &str, message: &str) -> Fail {
    Fail::Domain(
        StatusCode::FORBIDDEN,
        json!({"code": code, "message": message}),
    )
}

fn disabled(code: &str, message: &str, availability: &str) -> Fail {
    Fail::Domain(
        StatusCode::FORBIDDEN,
        json!({"code": code, "message": message, "details": {"availability": availability}}),
    )
}

pub(super) fn invalid(code: &str, message: &str) -> Fail {
    Fail::Domain(
        StatusCode::UNPROCESSABLE_ENTITY,
        json!({"code": code, "message": message}),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Media {
    Xml,
    Png,
    Json,
    Tiff,
}

pub(crate) struct RangeResponse {
    pub data: Vec<u8>,
    pub total: u64,
    pub etag: String,
}

/// Python `Fetch(url, expected, limit)`.
pub(crate) type Fetch<'a> = dyn FnMut(&str, Media, usize) -> Result<Vec<u8>, Fail> + 'a;
/// Python `RangeFetch(url, first, last, etag, total, timeout)`.
pub(crate) type RangeFetch<'a> =
    dyn FnMut(&str, u64, u64, Option<&str>, Option<u64>, f64) -> Result<RangeResponse, Fail> + 'a;

// ------------------------------------------------------------ Python text

fn py_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// `str.strip()`
pub(super) fn py_strip(s: &str) -> &str {
    s.trim_matches(py_space)
}

/// `repr(str)`
fn py_repr(s: &str) -> String {
    let mut out = Vec::new();
    let _ = crate::legacy_json::quoted::<()>(s, |b| {
        out.extend_from_slice(b);
        Ok(())
    });
    String::from_utf8(out).unwrap_or_default()
}

/// `repr()` of a JSON-decoded value (list and dict keep the decoded order).
fn py_repr_value(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::String(s) => py_repr(s),
        Value::Number(n) if n.is_f64() => {
            crate::transfers::codec::py_float(n.as_f64().unwrap_or_default())
        }
        Value::Number(n) => n.to_string(),
        Value::Array(items) => {
            let items: Vec<_> = items.iter().map(py_repr_value).collect();
            format!("[{}]", items.join(", "))
        }
        Value::Object(map) => {
            let items: Vec<_> = map
                .iter()
                .map(|(k, v)| format!("{}: {}", py_repr(k), py_repr_value(v)))
                .collect();
            format!("{{{}}}", items.join(", "))
        }
    }
}

/// Unicode decimal digit value (Python `int()`/`float()` accept all Nd).
fn nd_digit(c: char) -> Option<char> {
    if c.is_ascii_digit() {
        return Some(c);
    }
    if get_general_category(c) != GeneralCategory::DecimalNumber {
        return None;
    }
    // Nd characters form contiguous runs starting at zero.
    let mut k = 0;
    let mut code = u32::from(c);
    while code > 0
        && char::from_u32(code - 1)
            .is_some_and(|p| get_general_category(p) == GeneralCategory::DecimalNumber)
    {
        k += 1;
        code -= 1;
    }
    char::from_digit(k % 10, 10)
}

/// Normalise Python numeric literal text: strip, Unicode digits to ASCII,
/// underscores only between digits.
fn py_numeric(text: &str) -> Option<String> {
    let chars: Vec<char> = py_strip(text).chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if c == '_' {
            let digit = |j: Option<&char>| j.and_then(|c| nd_digit(*c)).is_some();
            if !(i > 0 && digit(chars.get(i - 1)) && digit(chars.get(i + 1))) {
                return None;
            }
            continue;
        }
        let c = nd_digit(c).unwrap_or(c);
        if !c.is_ascii() || py_space(c) {
            return None;
        }
        out.push(c);
    }
    Some(out)
}

/// `float(text)`
pub(super) fn py_float_text(text: &str) -> Option<f64> {
    py_numeric(text)?.parse().ok()
}

/// `int(text)`; values beyond i128 saturate (never equal to any limit here).
pub(super) fn py_int_text(text: &str) -> Option<i128> {
    let s = py_numeric(text)?;
    let digits = s.strip_prefix(['+', '-']).unwrap_or(&s);
    if digits.is_empty() || digits.len() > 4300 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(s.parse().unwrap_or(if s.starts_with('-') {
        i128::MIN
    } else {
        i128::MAX
    }))
}

/// `str.split()`
pub(super) fn py_split(s: &str) -> impl Iterator<Item = &str> {
    s.split(py_space).filter(|p| !p.is_empty())
}

/// `urllib.parse.urlencode` (quote_plus, safe="").
fn urlencode(params: &[(&str, &str)]) -> String {
    let quote = |s: &str| {
        let mut out = String::new();
        for b in s.bytes() {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => {
                    out.push(char::from(b))
                }
                b' ' => out.push('+'),
                _ => out.push_str(&format!("%{b:02X}")),
            }
        }
        out
    };
    params
        .iter()
        .map(|(k, v)| format!("{}={}", quote(k), quote(v)))
        .collect::<Vec<_>>()
        .join("&")
}

/// `math.isclose`
pub(super) fn isclose(a: f64, b: f64, rel: f64, abs: f64) -> bool {
    if a == b {
        return true;
    }
    if a.is_infinite() || b.is_infinite() {
        return false;
    }
    let diff = (b - a).abs();
    diff <= (rel * b).abs() || diff <= (rel * a).abs() || diff <= abs
}

// ------------------------------------------------------------------- URLs

/// `urllib.parse.urlsplit` for ASCII input without brackets in the netloc.
pub(super) struct Split<'a> {
    pub scheme: String,
    pub netloc: &'a str,
    pub path: &'a str,
    pub query: &'a str,
    pub fragment: &'a str,
}

pub(super) fn urlsplit(url: &str) -> Split<'_> {
    let mut rest = url;
    let mut scheme = String::new();
    if let Some(i) = url.find(':') {
        let candidate = &url[..i];
        if i > 0
            && candidate.as_bytes()[0].is_ascii_alphabetic()
            && candidate
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))
        {
            scheme = candidate.to_ascii_lowercase();
            rest = &url[i + 1..];
        }
    }
    let mut netloc = "";
    if let Some(tail) = rest.strip_prefix("//") {
        let end = tail.find(['/', '?', '#']).unwrap_or(tail.len());
        netloc = &tail[..end];
        rest = &tail[end..];
    }
    let (rest, fragment) = rest.split_once('#').unwrap_or((rest, ""));
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    Split {
        scheme,
        netloc,
        path,
        query,
        fragment,
    }
}

impl Split<'_> {
    fn hostinfo(&self) -> (&str, Option<&str>) {
        let host = self.netloc.rsplit_once('@').map_or(self.netloc, |(_, h)| h);
        // `_hostinfo`: a bracketed host ends at `]`; the port follows its colon.
        let (name, port) = match host.split_once('[') {
            Some((_, bracketed)) => {
                let (name, rest) = bracketed.split_once(']').unwrap_or((bracketed, ""));
                (name, rest.split_once(':').map_or("", |(_, port)| port))
            }
            None => host.split_once(':').unwrap_or((host, "")),
        };
        (name, (!port.is_empty()).then_some(port))
    }
    /// `.hostname`: lowercased up to a `%` zone separator.
    pub fn hostname(&self) -> Option<String> {
        let (name, _) = self.hostinfo();
        if name.is_empty() {
            return None;
        }
        Some(match name.split_once('%') {
            Some((a, b)) => format!("{}%{b}", a.to_ascii_lowercase()),
            None => name.to_ascii_lowercase(),
        })
    }
    /// `.port`; `Err` where Python raises ValueError.
    pub fn port(&self) -> Result<Option<u32>, ()> {
        match self.hostinfo().1 {
            None => Ok(None),
            Some(p) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => {
                match p.parse::<u64>() {
                    Ok(v) if v <= 65535 => Ok(Some(v as u32)),
                    _ => Err(()),
                }
            }
            Some(_) => Err(()),
        }
    }
    fn has_userinfo(&self) -> bool {
        self.netloc.contains('@')
    }
}

fn printable_ascii(s: &str) -> bool {
    s.bytes().all(|b| b > 32 && b != 127 && b.is_ascii())
}

fn has_brackets(s: &str) -> bool {
    s.contains(['[', ']'])
}

/// CPython 3.13 `ipaddress.IPv6Address(text)` acceptance, zone id included.
fn python_ipv6(text: &str) -> bool {
    if text.contains('/') {
        return false;
    }
    let addr = match text.split_once('%') {
        None => text,
        Some((_, scope)) if scope.is_empty() || scope.contains('%') => return false,
        Some((addr, _)) => addr,
    };
    let mut parts: Vec<String> = addr.split(':').map(str::to_owned).collect();
    if addr.is_empty() || parts.len() < 3 {
        return false;
    }
    if parts.last().is_some_and(|p| p.contains('.')) {
        let Some(v4) = parts.pop().as_deref().and_then(strict_ipv4) else {
            return false;
        };
        let n = u32::from(v4);
        parts.push(format!("{:x}", n >> 16));
        parts.push(format!("{:x}", n & 0xffff));
    }
    if parts.len() > 9 {
        return false;
    }
    let last = parts.len() - 1;
    let mut skip = None;
    #[allow(clippy::needless_range_loop)]
    for i in 1..last {
        if parts[i].is_empty() {
            if skip.is_some() {
                return false;
            }
            skip = Some(i);
        }
    }
    let (hi, lo) = match skip {
        Some(i) => {
            let (mut hi, mut lo) = (i, last - i);
            if parts[0].is_empty() {
                hi -= 1;
                if hi != 0 {
                    return false;
                }
            }
            if parts[last].is_empty() {
                lo -= 1;
                if lo != 0 {
                    return false;
                }
            }
            if hi + lo > 7 {
                return false;
            }
            (hi, lo)
        }
        None => {
            if parts.len() != 8 || parts[0].is_empty() || parts[last].is_empty() {
                return false;
            }
            (8, 0)
        }
    };
    let hextet =
        |h: &String| !h.is_empty() && h.len() <= 4 && h.bytes().all(|b| b.is_ascii_hexdigit());
    parts[..hi].iter().all(hextet) && parts[parts.len() - lo..].iter().all(hextet)
}

/// `urlsplit`'s bracket rules (CPython 3.13): balanced brackets, nothing before
/// `[` or between `]` and the port, and an IPv6 or IPvFuture host.
fn bracketed_netloc_valid(netloc: &str) -> bool {
    if netloc.contains('[') != netloc.contains(']') {
        return false;
    }
    let host_port = netloc.rsplit_once('@').map_or(netloc, |(_, h)| h);
    let host = match host_port.split_once('[') {
        Some((before, bracketed)) => {
            let (host, rest) = bracketed.split_once(']').unwrap_or((bracketed, ""));
            if !before.is_empty() || !(rest.is_empty() || rest.starts_with(':')) {
                return false;
            }
            host
        }
        None => host_port.split_once(':').map_or(host_port, |(h, _)| h),
    };
    // CPython 3.13.18 `_check_bracketed_host`: `startswith(('v', 'V'))` then
    // `A[vV][a-fA-F0-9]+..+Z` (probed: both `[v1.x]` and `[V1.x]` are accepted).
    match host.strip_prefix(['v', 'V']) {
        Some(future) => {
            let digits = future.bytes().take_while(u8::is_ascii_hexdigit).count();
            digits > 0
                && future[digits..]
                    .strip_prefix('.')
                    .is_some_and(|r| !r.is_empty())
        }
        None => python_ipv6(host),
    }
}

/// `endpoint_is_public_profile`
pub(super) fn public_profile(endpoint: &str) -> bool {
    if endpoint.len() > 1000 || !printable_ascii(endpoint) {
        return false;
    }
    let p = urlsplit(endpoint);
    if has_brackets(p.netloc) {
        return false; // hostname never equals a bracketed netloc
    }
    let (Some(host), Ok(port)) = (p.hostname(), p.port()) else {
        return false;
    };
    let suffix = match port {
        Some(0) | None => String::new(),
        Some(port) => format!(":{port}"),
    };
    p.scheme == "https"
        && p.netloc == format!("{host}{suffix}")
        && matches!(port, None | Some(443))
        && p.path.starts_with('/')
        && !endpoint.contains(['?', '#'])
        && !p.path.contains(['%', '\\'])
        && !p.path.contains("//")
        && !p.path.split('/').any(|s| s == "." || s == "..")
}

// ---------------------------------------------------------------- context

struct Conn {
    lifecycle: Value,
    endpoint_url: String,
    protocol: Protocol,
    layer: Value,
    attribution: Value,
    license_text: Value,
    crs_codes: Vec<Value>,
}

struct Allow {
    hostname: Value,
    allowed_schemes: Vec<Value>,
    allowed_ports: Vec<Value>,
    secret_ref_name: Value,
    enabled: Value,
}

/// `tuple(value)` of a JSON-decoded value; `None` where Python raises.
fn py_tuple(v: &Value) -> Option<Vec<Value>> {
    match v {
        Value::Array(items) => Some(items.clone()),
        Value::String(s) => Some(s.chars().map(|c| json!(c.to_string())).collect()),
        Value::Object(m) => Some(m.keys().map(|k| json!(k)).collect()),
        _ => None,
    }
}

/// Python `==` between a JSON-decoded scalar and an int/str probe.
fn py_eq(v: &Value, probe: &Value) -> bool {
    let num = |v: &Value| match v {
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::Number(n) => n.as_f64(),
        _ => None,
    };
    match (v, probe) {
        (Value::String(a), Value::String(b)) => a == b,
        _ => matches!((num(v), num(probe)), (Some(a), Some(b)) if a == b),
    }
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// The worker's `record()` conversion: required dataclass fields, UUIDs and
/// ISO datetimes. Any failure is the generic 502 the driver emits.
fn records(context: &Value) -> Option<(Conn, Allow)> {
    fn fields(raw: &Value, names: &[&str]) -> Option<()> {
        for name in names {
            let value = raw.get(*name)?;
            if *name == "id" || name.ends_with("_id") {
                uuid::Uuid::parse_str(value.as_str()?).ok()?;
            } else if name.ends_with("_at") {
                let s = value.as_str()?;
                chrono::DateTime::parse_from_rfc3339(s)
                    .map(|_| ())
                    .or_else(|_| {
                        chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f").map(|_| ())
                    })
                    .ok()?;
            }
        }
        Some(())
    }
    let c = context.get("connection")?;
    let a = context.get("allowlist")?;
    fields(
        c,
        &[
            "id",
            "organization_id",
            "project_id",
            "allowlist_id",
            "name",
            "protocol",
            "endpoint_url",
            "layer_identifier",
            "attribution",
            "license_text",
            "crs_codes",
            "capabilities",
            "read_only",
            "cache_generation",
            "lifecycle",
            "created_by_actor_id",
            "created_at",
            "updated_at",
        ],
    )?;
    fields(
        a,
        &[
            "id",
            "organization_id",
            "hostname",
            "allowed_schemes",
            "allowed_ports",
            "secret_ref_name",
            "enabled",
            "created_by_actor_id",
            "created_at",
        ],
    )?;
    let conn = Conn {
        lifecycle: c["lifecycle"].clone(),
        // `.strip()` on a non-string raises in the reference.
        endpoint_url: c["endpoint_url"].as_str()?.to_owned(),
        protocol: Protocol::parse(c["protocol"].as_str()?)?,
        layer: c["layer_identifier"].clone(),
        attribution: c["attribution"].clone(),
        license_text: c["license_text"].clone(),
        crs_codes: py_tuple(&c["crs_codes"])?,
    };
    let allow = Allow {
        hostname: a["hostname"].clone(),
        allowed_schemes: py_tuple(&a["allowed_schemes"])?,
        allowed_ports: py_tuple(&a["allowed_ports"])?,
        secret_ref_name: a["secret_ref_name"].clone(),
        enabled: a["enabled"].clone(),
    };
    Some((conn, allow))
}

// ----------------------------------------------------------- domain.py

const FORBIDDEN_SUFFIXES: [&str; 6] = [
    "localhost",
    ".localhost",
    ".local",
    ".internal",
    ".home.arpa",
    "metadata.google.internal",
];

/// `ipaddress.ip_address(text)` for IPv4 text (callers exclude ':').
fn strict_ipv4(text: &str) -> Option<std::net::Ipv4Addr> {
    let parts: Vec<&str> = text.split('.').collect();
    if parts.len() != 4 {
        return None;
    }
    let mut octets = [0u8; 4];
    for (o, p) in octets.iter_mut().zip(parts) {
        if p.is_empty()
            || p.len() > 3
            || !p.bytes().all(|b| b.is_ascii_digit())
            || (p.len() > 1 && p.starts_with('0'))
        {
            return None;
        }
        *o = p.parse().ok()?;
    }
    Some(octets.into())
}

/// CPython 3.13 `IPv4Address.is_private`.
pub(super) fn v4_private(ip: std::net::Ipv4Addr) -> bool {
    let v = u32::from(ip);
    let net =
        |base: [u8; 4], bits: u32| v >> (32 - bits) == u32::from_be_bytes(base) >> (32 - bits);
    let listed = [
        ([0, 0, 0, 0], 8),
        ([10, 0, 0, 0], 8),
        ([127, 0, 0, 0], 8),
        ([169, 254, 0, 0], 16),
        ([172, 16, 0, 0], 12),
        ([192, 0, 0, 0], 24),
        ([192, 0, 0, 170], 31),
        ([192, 0, 2, 0], 24),
        ([192, 168, 0, 0], 16),
        ([198, 18, 0, 0], 15),
        ([198, 51, 100, 0], 24),
        ([203, 0, 113, 0], 24),
        ([240, 0, 0, 0], 4),
        ([255, 255, 255, 255], 32),
    ];
    listed.iter().any(|&(b, n)| net(b, n)) && !net([192, 0, 0, 9], 32) && !net([192, 0, 0, 10], 32)
}

/// `validate_safe_hostname`
fn safe_hostname(hostname: &str) -> Result<String, Fail> {
    let clean = py_strip(hostname).to_lowercase();
    let clean = clean.trim_end_matches('.').to_owned();
    if clean.is_empty() || clean.contains(['/', '@', ':', ' ']) {
        return Err(invalid("INVALID_HOSTNAME", "invalid external hostname"));
    }
    if FORBIDDEN_SUFFIXES.iter().any(|s| clean.ends_with(s)) {
        return Err(forbidden(
            "SSRF_BLOCKED",
            &format!("SSRF blocked forbidden internal host {}", py_repr(&clean)),
        ));
    }
    if let Some(ip) = strict_ipv4(&clean) {
        let v = ip.octets();
        if v4_private(ip)
            || v[0] == 127
            || (v[0] == 169 && v[1] == 254)
            || v[0] >= 224
            || ip.is_unspecified()
        {
            return Err(forbidden(
                "SSRF_BLOCKED",
                &format!("SSRF blocked non-public IP address {}", py_repr(&clean)),
            ));
        }
    }
    if !clean.contains('.') {
        return Err(forbidden(
            "SSRF_BLOCKED",
            "SSRF blocked single-label internal hostname",
        ));
    }
    Ok(clean)
}

/// `validate_endpoint_against_allowlist` (enabled is checked by the caller).
fn validate_endpoint(endpoint_url: &str, allow: &Allow) -> Result<(), Fail> {
    let clean = py_strip(endpoint_url);
    if clean.is_empty() || clean.chars().count() > 1000 || !printable_ascii(clean) {
        return Err(invalid("INVALID_URL", "invalid endpoint URL"));
    }
    let parsed = urlsplit(clean);
    // `urlparse` raises ValueError (CPython 3.13 rules) for an invalid bracketed authority.
    if has_brackets(parsed.netloc) && !bracketed_netloc_valid(parsed.netloc) {
        return Err(invalid("INVALID_URL", "invalid endpoint URL"));
    }
    let port = parsed
        .port()
        .map_err(|_| invalid("INVALID_URL", "invalid endpoint URL"))?;
    if parsed.has_userinfo() {
        return Err(forbidden(
            "URL_CREDENTIALS_FORBIDDEN",
            "credentials must not be embedded in external URLs; use secret_ref_name",
        ));
    }
    if clean.contains(['?', '#']) {
        return Err(forbidden(
            "URL_PARAMETERS_FORBIDDEN",
            "endpoint query strings and fragments are not supported",
        ));
    }
    let scheme = parsed.scheme.as_str();
    if scheme != "http" && scheme != "https" {
        return Err(invalid(
            "INVALID_SCHEME",
            "only http/https external endpoints are permitted",
        ));
    }
    let Some(hostname) = parsed.hostname() else {
        return Err(invalid("INVALID_URL", "endpoint URL requires a hostname"));
    };
    let host = safe_hostname(&hostname)?;
    let port = port.unwrap_or(if scheme == "https" { 443 } else { 80 });
    if !py_eq(&allow.hostname, &json!(host)) {
        return Err(forbidden(
            "HOST_NOT_ALLOWLISTED",
            &format!(
                "host {} does not match allowlisted host {}",
                py_repr(&host),
                py_repr_value(&allow.hostname)
            ),
        ));
    }
    if !allow
        .allowed_schemes
        .iter()
        .any(|s| py_eq(s, &json!(scheme)))
    {
        return Err(forbidden(
            "SCHEME_NOT_ALLOWLISTED",
            &format!(
                "scheme {} is not allowlisted for {}",
                py_repr(scheme),
                py_repr(&host)
            ),
        ));
    }
    if !allow.allowed_ports.iter().any(|p| py_eq(p, &json!(port))) {
        return Err(forbidden(
            "PORT_NOT_ALLOWLISTED",
            &format!("port {port} is not allowlisted for {}", py_repr(&host)),
        ));
    }
    Ok(())
}

// --------------------------------------------------------------- profiles

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Protocol {
    Wms,
    WmtsXyz,
    CogGeotiff,
    Wfs,
}

impl Protocol {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "wms" => Self::Wms,
            "wmts_xyz" => Self::WmtsXyz,
            "cog_geotiff" => Self::CogGeotiff,
            "wfs_ogc_features" => Self::Wfs,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct TileProfile {
    pub xyz: bool,
    pub z: u32,
    pub x: u64,
    pub y: u64,
    pub template: String,
    pub matrix_set: String,
    pub matrix: String,
    pub style: String,
}

impl TileProfile {
    pub fn bbox(&self) -> BBox {
        let step = 2.0 * HALF / 2f64.powi(self.z as i32);
        let left = -HALF + step * self.x as f64;
        let top = HALF - step * self.y as f64;
        [left, top - step, left + step, top]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct CogProfile {
    pub source_bbox: BBox,
    pub source_width: u64,
    pub source_height: u64,
    pub allow_viewport: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Profile {
    pub endpoint: String,
    pub protocol: Protocol,
    pub layer: String,
    pub crs: i64,
    pub bbox: BBox,
    pub attribution: PyStr,
    pub license_text: PyStr,
    pub tile: Option<TileProfile>,
    pub cog: Option<CogProfile>,
}

/// `_bbox`
pub(super) fn bbox(v: &[f64], crs: i64) -> Option<BBox> {
    let [a, b, c, d] = <[f64; 4]>::try_from(v).ok()?;
    let (xl, yl) = if crs == 4326 {
        (180.0, 90.0)
    } else {
        (20037508.35, 20037508.35)
    };
    (-xl <= a && a < c && c <= xl && -yl <= b && b < d && d <= yl).then_some([a, b, c, d])
}

/// `_bbox` over decoded JSON: exactly four int/float (not bool) values.
pub(super) fn j_bbox(raw: Option<&J>, crs: i64) -> Option<BBox> {
    let Some(J::Arr(items)) = raw else {
        return None;
    };
    let values: Option<Vec<f64>> = items
        .iter()
        .map(|v| match v {
            J::Int(i) => Some(*i as f64),
            J::Float(f) => Some(*f),
            _ => None, // bool, or int beyond float range / limits
        })
        .collect();
    bbox(&values?, crs)
}

pub(super) fn contains(outer: &BBox, inner: &BBox) -> bool {
    outer[0] <= inner[0]
        && inner[0] < inner[2]
        && inner[2] <= outer[2]
        && outer[1] <= inner[1]
        && inner[1] < inner[3]
        && inner[3] <= outer[3]
}

pub(super) fn near_bbox(a: &BBox, b: &BBox) -> bool {
    a.iter().zip(b).all(|(x, y)| isclose(*x, *y, 0.0, 1e-5))
}

fn ident(s: &str) -> bool {
    (1..=200).contains(&s.chars().count())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.:".contains(&b))
}

fn identifier(j: Option<&J>) -> Option<String> {
    j?.str()
        .filter(|s| !s.lone && ident(&s.s))
        .map(|s| s.s.clone())
}

fn keys_within(obj: &J, allowed: &[&str]) -> bool {
    matches!(obj, J::Obj(items) if items.iter().all(|(k, _)| allowed.iter().any(|a| k.is(a))))
}

fn present(obj: &J, key: &str) -> bool {
    !matches!(obj.get(key), None | Some(J::Null))
}

const TILE_KEYS: [&str; 8] = [
    "kind",
    "z",
    "x",
    "y",
    "template",
    "matrix_set",
    "matrix",
    "style",
];

/// `_tile_profile`
fn tile_profile(raw: Option<&J>, endpoint: &str, approved: &BBox) -> Option<TileProfile> {
    let raw = raw.filter(|r| matches!(r, J::Obj(_)))?;
    let kind = raw.get("kind")?.str()?;
    let z = raw.get("z")?.int().filter(|z| (0..=20).contains(z))?;
    let coord = |k| raw.get(k)?.int().filter(|v| (0..1i128 << z).contains(v));
    let (x, y) = (coord("x")?, coord("y")?);
    let mut tile = TileProfile {
        xyz: kind.is("xyz"),
        z: z as u32,
        x: x as u64,
        y: y as u64,
        template: String::new(),
        matrix_set: String::new(),
        matrix: String::new(),
        style: String::new(),
    };
    if !tile.xyz && !kind.is("wmts") {
        return None;
    }
    if !keys_within(raw, &TILE_KEYS) {
        return None;
    }
    if tile.xyz {
        let template = raw.get("template")?.str().filter(|t| !t.lone)?.s.clone();
        if ["{z}", "{x}", "{y}"]
            .iter()
            .any(|t| template.matches(t).count() != 1)
        {
            return None;
        }
        let rendered = tile_url(&template, &tile);
        if rendered.contains(['{', '}'])
            || !public_profile(&rendered)
            || urlsplit(&rendered).netloc != urlsplit(endpoint).netloc
            || ["matrix_set", "matrix", "style"]
                .iter()
                .any(|k| present(raw, k))
        {
            return None;
        }
        tile.template = template;
    } else {
        if present(raw, "template") {
            return None;
        }
        tile.matrix_set = identifier(raw.get("matrix_set"))?;
        tile.matrix = identifier(raw.get("matrix"))?;
        tile.style = identifier(raw.get("style"))?;
    }
    near_bbox(&tile.bbox(), approved).then_some(tile)
}

pub(super) fn tile_url(template: &str, tile: &TileProfile) -> String {
    template
        .replace("{z}", &tile.z.to_string())
        .replace("{x}", &tile.x.to_string())
        .replace("{y}", &tile.y.to_string())
}

/// `_cog_profile`
fn cog_profile(raw: &J, crs: i64, approved: &BBox) -> Option<CogProfile> {
    let J::Obj(items) = raw else { return None };
    let keys = [
        "source_bbox",
        "source_width",
        "source_height",
        "allow_viewport",
    ];
    if items.len() != 4 || !keys_within(raw, &keys) {
        return None;
    }
    let source_bbox = j_bbox(raw.get("source_bbox"), crs)?;
    let dim = |k| raw.get(k)?.int().filter(|v| (1..=32768).contains(v));
    let (width, height) = (dim("source_width")?, dim("source_height")?);
    let J::Bool(allow_viewport) = raw.get("allow_viewport")? else {
        return None;
    };
    contains(&source_bbox, approved).then_some(CogProfile {
        source_bbox,
        source_width: width as u64,
        source_height: height as u64,
        allow_viewport: *allow_viewport,
    })
}

const REQUIRED: [&str; 7] = [
    "endpoint",
    "protocol",
    "layer",
    "crs",
    "bbox",
    "attribution",
    "license_text",
];

fn profile_entry(entry: &J) -> Option<Profile> {
    let mut allowed = REQUIRED.to_vec();
    allowed.extend(["tile", "cog"]);
    if !keys_within(entry, &allowed) || REQUIRED.iter().any(|k| entry.get(k).is_none()) {
        return None;
    }
    let protocol = Protocol::parse(&entry.get("protocol")?.str().filter(|s| !s.lone)?.s)?;
    let endpoint = entry
        .get("endpoint")?
        .str()
        .filter(|s| !s.lone && public_profile(&s.s))?;
    let crs = entry
        .get("crs")?
        .int()
        .filter(|c| [4326, 3857].contains(c))? as i64;
    let layer = identifier(entry.get("layer"))?;
    let attribution = entry.get("attribution")?.str()?.clone();
    let license_text = entry.get("license_text")?.str()?.clone();
    let text_ok = |s: &PyStr| (1..=300).contains(&py_strip(&s.s).chars().count());
    if (protocol == Protocol::Wfs && crs != 4326)
        || (protocol == Protocol::WmtsXyz && crs != 3857)
        || (protocol != Protocol::WmtsXyz && present(entry, "tile"))
        || (protocol != Protocol::CogGeotiff && present(entry, "cog"))
        || !text_ok(&attribution)
        || !text_ok(&license_text)
        || attribution.is("External Provider")
        || license_text.s.starts_with("Provider License Terms")
    {
        return None;
    }
    let bbox = j_bbox(entry.get("bbox"), crs)?;
    let tile = match protocol {
        Protocol::WmtsXyz => Some(tile_profile(entry.get("tile"), &endpoint.s, &bbox)?),
        _ => None,
    };
    let cog = match entry.get("cog") {
        Some(raw) if present(entry, "cog") => Some(cog_profile(raw, crs, &bbox)?),
        _ => None,
    };
    Some(Profile {
        endpoint: endpoint.s.clone(),
        protocol,
        layer,
        crs,
        bbox,
        attribution,
        license_text,
        tile,
        cog,
    })
}

/// `load_profiles`: invalid deployment policy is fail-closed, never a wildcard.
fn load_profiles(raw: &str) -> Vec<Profile> {
    if raw.chars().count() > 64 * 1024 {
        return Vec::new();
    }
    let Some(J::Arr(entries)) = json::parse(raw) else {
        return Vec::new();
    };
    if entries.len() > 100 {
        return Vec::new();
    }
    entries
        .iter()
        .map(profile_entry)
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default()
}

/// `approved_profile`
fn approved_profile(conn: &Conn, allow: &Allow, profiles: &str) -> Result<Profile, Fail> {
    if conn.lifecycle != json!("active") {
        return Err(disabled(
            "PROVIDER_REVOKED",
            "external source is revoked",
            "revoked",
        ));
    }
    if !truthy(&allow.enabled) {
        return Err(disabled(
            "PROVIDER_DISABLED",
            "external source is disabled",
            "disabled",
        ));
    }
    if truthy(&allow.secret_ref_name) {
        return Err(disabled(
            "PROVIDER_DISABLED",
            "credentialed provider is unsupported",
            "disabled",
        ));
    }
    validate_endpoint(&conn.endpoint_url, allow)?;
    let text_eq = |v: &Value, s: &PyStr| v.as_str().is_some_and(|v| s.is(v));
    let matches: Vec<Profile> = load_profiles(profiles)
        .into_iter()
        .filter(|p| {
            p.endpoint == conn.endpoint_url
                && p.protocol == conn.protocol
                && conn.layer.as_str() == Some(p.layer.as_str())
                && conn.crs_codes.iter().any(|c| py_eq(c, &json!(p.crs)))
                && text_eq(&conn.attribution, &p.attribution)
                && text_eq(&conn.license_text, &p.license_text)
        })
        .collect();
    match <[Profile; 1]>::try_from(matches) {
        Ok([profile]) => Ok(profile),
        Err(_) => Err(disabled(
            "PROVIDER_DISABLED",
            "no matching operator-approved provider profile",
            "disabled",
        )),
    }
}

pub(super) fn request_url(profile: &Profile, params: &[(&str, &str)]) -> String {
    format!("{}?{}", profile.endpoint, urlencode(params))
}

fn bbox_param(b: &BBox) -> String {
    b.iter()
        .map(|v| crate::transfers::codec::py_float(*v))
        .collect::<Vec<_>>()
        .join(",")
}

// -------------------------------------------------------------- WMS / WFS

fn xml_bbox(element: xml::El, crs: i64) -> Result<BBox, Fail> {
    let values: Option<Vec<f64>> = ["minx", "miny", "maxx", "maxy"]
        .iter()
        .map(|k| py_float_text(xml::attr(element, k)?))
        .collect();
    values.and_then(|v| bbox(&v, crs)).ok_or_else(unavailable)
}

fn validate_wms(doc: &roxmltree::Document, profile: &Profile) -> Result<(), Fail> {
    let root = doc.root_element();
    if xml::tag(root) != "WMT_MS_Capabilities" || xml::attr(root, "version") != Some("1.1.1") {
        return Err(unavailable());
    }
    let capability = xml::child(root, "Capability")?;
    let getmap = xml::child(xml::child(capability, "Request")?, "GetMap")?;
    let png = xml::children(getmap, "Format")
        .into_iter()
        .any(|f| py_strip(&xml::text(f).unwrap_or_default()) == "image/png");
    if !png {
        return Err(unavailable());
    }
    let expected = format!("EPSG:{}", profile.crs);
    let mut valid = 0;
    // The reference only asks whether the inherited SRS set contains the
    // expected code; carry that boolean instead of copying token sets per
    // child (copies are O(layers x tokens) memory on hostile capabilities).
    let mut stack: Vec<(xml::El, bool, Option<BBox>)> = xml::children(capability, "Layer")
        .into_iter()
        .map(|l| (l, false, None))
        .collect();
    while let Some((layer, inherited, mut extent)) = stack.pop() {
        let has_expected = inherited
            || xml::children(layer, "SRS")
                .into_iter()
                .any(|s| py_split(&xml::text(s).unwrap_or_default()).any(|t| t == expected));
        for b in xml::children(layer, "BoundingBox") {
            if xml::attr(b, "SRS") == Some(expected.as_str()) {
                extent = Some(xml_bbox(b, profile.crs)?);
            }
        }
        let names = xml::children(layer, "Name");
        if names.len() == 1 && py_strip(&xml::text(names[0]).unwrap_or_default()) == profile.layer {
            match extent {
                Some(e) if has_expected && contains(&e, &profile.bbox) => valid += 1,
                _ => return Err(unavailable()),
            }
        }
        for child in xml::children(layer, "Layer") {
            stack.push((child, has_expected, extent));
        }
    }
    if valid != 1 {
        return Err(unavailable());
    }
    Ok(())
}

fn wms_preview(profile: &Profile, fetch: &mut Fetch) -> Result<Map<String, Value>, Fail> {
    let caps = fetch(
        &request_url(
            profile,
            &[
                ("SERVICE", "WMS"),
                ("VERSION", "1.1.1"),
                ("REQUEST", "GetCapabilities"),
            ],
        ),
        Media::Xml,
        XML_MAX,
    )?;
    validate_wms(&xml::parse(&caps)?, profile)?;
    let (srs, bbox) = (format!("EPSG:{}", profile.crs), bbox_param(&profile.bbox));
    let size = MAP_SIZE.to_string();
    let raw = fetch(
        &request_url(
            profile,
            &[
                ("SERVICE", "WMS"),
                ("VERSION", "1.1.1"),
                ("REQUEST", "GetMap"),
                ("LAYERS", &profile.layer),
                ("STYLES", ""),
                ("SRS", &srs),
                ("BBOX", &bbox),
                ("WIDTH", &size),
                ("HEIGHT", &size),
                ("FORMAT", "image/png"),
                ("TRANSPARENT", "TRUE"),
            ],
        ),
        Media::Png,
        MAP_MAX,
    )?;
    png::verified_png(&raw)
}

fn validate_wfs(doc: &roxmltree::Document, profile: &Profile) -> Result<(), Fail> {
    let root = doc.root_element();
    if xml::tag(root) != "WFS_Capabilities" || xml::attr(root, "version") != Some("1.0.0") {
        return Err(unavailable());
    }
    let capability = xml::child(root, "Capability")?;
    let request = xml::child(capability, "Request")?;
    let formats = xml::child(xml::child(request, "GetFeature")?, "ResultFormat")?;
    let geojson = formats
        .children()
        .filter(|n| n.is_element())
        .any(|f| ["geojson", "json"].contains(&xml::tag(f).to_lowercase().as_str()));
    if !geojson {
        return Err(unavailable());
    }
    let feature_types = xml::child(root, "FeatureTypeList")?;
    let mut matching = Vec::new();
    for feature in xml::children(feature_types, "FeatureType") {
        if xml::value(feature, "Name")? == profile.layer {
            matching.push(feature);
        }
    }
    let [feature] = matching[..] else {
        return Err(unavailable());
    };
    if xml::value(feature, "SRS")? != "EPSG:4326" {
        return Err(unavailable());
    }
    let mut ops = xml::children(feature_types, "Operations");
    ops.extend(xml::children(feature, "Operations"));
    if !ops.iter().any(|op| !xml::children(*op, "Query").is_empty()) {
        return Err(unavailable());
    }
    let extent = xml_bbox(xml::child(feature, "LatLongBoundingBox")?, 4326)?;
    if !contains(&extent, &profile.bbox) {
        return Err(unavailable());
    }
    Ok(())
}

/// Python `==` between decoded JSON values (int/float/bool numeric).
fn j_eq(a: &J, b: &J) -> bool {
    let num = |v: &J| match v {
        J::Bool(b) => Some((i128::from(*b), None)),
        J::Int(i) => Some((*i, None)),
        J::Float(f) => Some((0, Some(*f))),
        _ => None,
    };
    match (a, b) {
        (J::Arr(x), J::Arr(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| j_eq(p, q)),
        (J::Obj(x), J::Obj(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.iter().any(|(k2, v2)| k == k2 && j_eq(v, v2)))
        }
        (J::Str(x), J::Str(y)) => x == y,
        (J::Null, J::Null) => true,
        (J::BigInt(x), J::BigInt(y)) => x == y,
        (J::BigInt(_), _) | (_, J::BigInt(_)) => false, // later rejected as outside the bbox
        _ => match (num(a), num(b)) {
            (Some((i, None)), Some((j, None))) => i == j,
            (Some((_, Some(f))), Some((_, Some(g)))) => f == g,
            (Some((i, None)), Some((_, Some(f)))) | (Some((_, Some(f))), Some((i, None))) => {
                f.fract() == 0.0 && f.abs() < 1e38 && f as i128 == i
            }
            _ => false,
        },
    }
}

/// `_validate_geometry`
fn validate_geometry(geometry: Option<&J>, b: &BBox) -> Option<()> {
    let geometry = geometry?;
    let J::Obj(items) = geometry else { return None };
    if items.len() != 2 || !keys_within(geometry, &["type", "coordinates"]) {
        return None;
    }
    let kind = geometry.get("type")?.str().filter(|s| !s.lone)?;
    let depth = match kind.s.as_str() {
        "Point" => 0,
        "MultiPoint" | "LineString" => 1,
        "MultiLineString" | "Polygon" => 2,
        "MultiPolygon" => 3,
        _ => return None,
    };
    let coords = geometry.get("coordinates")?;
    let J::Arr(list) = coords else { return None };
    let line = |v: &J, ring: bool| match v {
        J::Arr(p) if p.len() >= if ring { 4 } else { 2 } => {
            (!ring || j_eq(&p[0], &p[p.len() - 1])).then_some(())
        }
        _ => None,
    };
    match kind.s.as_str() {
        "LineString" => line(coords, false)?,
        "MultiLineString" => list.iter().try_for_each(|i| line(i, false))?,
        "Polygon" => list.iter().try_for_each(|i| line(i, true))?,
        "MultiPolygon" => list.iter().try_for_each(|polygon| match polygon {
            J::Arr(rings) if !rings.is_empty() => rings.iter().try_for_each(|r| line(r, true)),
            _ => None,
        })?,
        _ => {}
    }
    let mut points = 0;
    let mut stack = vec![(coords, depth)];
    while let Some((value, depth)) = stack.pop() {
        let J::Arr(items) = value else { return None };
        if items.is_empty() {
            return None;
        }
        if depth > 0 {
            stack.extend(items.iter().map(|x| (x, depth - 1)));
            continue;
        }
        points += 1;
        let coord = |v: &J| match v {
            J::Int(i) => Some(*i as f64),
            J::Float(f) => Some(*f),
            _ => None, // bool/str, or int beyond any approved bound
        };
        let (Some(x), Some(y), 2) = (coord(&items[0]), items.get(1).and_then(coord), items.len())
        else {
            return None;
        };
        if points > 10000 || !(b[0] <= x && x <= b[2] && b[1] <= y && y <= b[3]) {
            return None;
        }
    }
    Some(())
}

/// Output conversion. A lone surrogate makes the reference driver's own
/// stdout undecodable (502), so it is rejected here as well.
fn j_value(j: J) -> Option<Value> {
    Some(match j {
        J::Null => Value::Null,
        J::Bool(b) => Value::Bool(b),
        J::Int(i) => match i64::try_from(i) {
            Ok(i) => Value::from(i),
            // Beyond i64: u64 identity, else f64, as serde_json reads the digits.
            Err(_) => serde_json::from_str(&i.to_string()).ok()?,
        },
        J::BigInt(text) => serde_json::from_str(&text).ok()?,
        J::Float(f) => json!(f),
        J::Str(s) if s.lone => return None,
        J::Str(s) => Value::String(s.s),
        J::Arr(items) => Value::Array(items.into_iter().map(j_value).collect::<Option<_>>()?),
        J::Obj(items) => Value::Object(
            items
                .into_iter()
                .map(|(k, v)| Some(((!k.lone).then_some(k.s)?, j_value(v)?)))
                .collect::<Option<_>>()?,
        ),
    })
}

/// `_feature_collection`
fn feature_collection(raw: &[u8], profile: &Profile) -> Option<Map<String, Value>> {
    if raw.len() > GEOJSON_MAX {
        return None;
    }
    let data = json::parse(std::str::from_utf8(raw).ok()?)?;
    if !data
        .get("type")
        .is_some_and(|t| t.is_str("FeatureCollection"))
    {
        return None;
    }
    let members = [
        "type",
        "features",
        "numberReturned",
        "totalFeatures",
        "numberMatched",
    ];
    if !keys_within(&data, &members) {
        return None;
    }
    let Some(J::Arr(features)) = data.get("features") else {
        return None;
    };
    if features.len() > FEATURE_LIMIT {
        return None;
    }
    if let Some(n) = data.get("numberReturned") {
        if n.int() != Some(features.len() as i128) {
            return None;
        }
    }
    let mut totals = Vec::new();
    for name in ["numberMatched", "totalFeatures"] {
        let Some(count) = data.get(name).filter(|c| !c.is_str("unknown")) else {
            continue;
        };
        let count = count
            .int()
            .filter(|c| (features.len() as i128..=(1 << 53) - 1).contains(c))?;
        if !totals.contains(&count) {
            totals.push(count);
        }
    }
    if totals.len() > 1 {
        return None;
    }
    let matched = totals.first().copied();
    for feature in features {
        if !feature.get("type").is_some_and(|t| t.is_str("Feature"))
            || !keys_within(feature, &["type", "id", "geometry", "properties"])
        {
            return None;
        }
        validate_geometry(feature.get("geometry"), &profile.bbox)?;
        let Some(J::Obj(props)) = feature.get("properties") else {
            return None;
        };
        if props.len() > 50 {
            return None;
        }
        for (name, value) in props {
            let ok = name.s.chars().count() <= 128
                && match value {
                    J::Str(s) => s.s.chars().count() <= 2000,
                    J::Float(f) => f.is_finite(),
                    J::Int(i) => i.abs() < (1 << 53),
                    J::Bool(_) | J::Null => true,
                    _ => false,
                };
            if !ok {
                return None;
            }
        }
        match feature.get("id") {
            None | Some(J::Null) => {}
            Some(J::Str(s)) if s.s.chars().count() <= 128 => {}
            Some(J::Int(i)) if i.to_string().len() <= 128 => {}
            Some(J::BigInt(text)) if text.len() <= 128 => {}
            _ => return None,
        }
    }
    // Everything is validated: move the features into the output, no copies.
    let J::Obj(members) = data else { return None };
    let (_, J::Arr(features)) = members.into_iter().find(|(k, _)| k.is("features"))? else {
        return None;
    };
    let safe = features
        .into_iter()
        .map(j_value)
        .collect::<Option<Vec<_>>>()?;
    let returned = safe.len();
    let coverage = match matched {
        None => "unknown",
        Some(m) if m > returned as i128 => "partial",
        _ => "provider_reported_complete",
    };
    // `json!` would deep-copy `safe` through the serializer.
    let mut collection = json!({"type": "FeatureCollection"});
    collection["features"] = Value::Array(safe);
    let mut out = Map::new();
    out.insert("feature_collection".into(), collection);
    out.insert(
        "feature_result".into(),
        json!({
            "returned": returned,
            "provider_reported_matched": matched.map(|m| m as i64),
            "request_limit": FEATURE_LIMIT,
            "limit_reached": returned == FEATURE_LIMIT,
            "coverage": coverage,
            "continuation_available": false,
        }),
    );
    Some(out)
}

fn wfs_preview(profile: &Profile, fetch: &mut Fetch) -> Result<Map<String, Value>, Fail> {
    let caps = fetch(
        &request_url(
            profile,
            &[
                ("SERVICE", "WFS"),
                ("VERSION", "1.0.0"),
                ("REQUEST", "GetCapabilities"),
            ],
        ),
        Media::Xml,
        XML_MAX,
    )?;
    validate_wfs(&xml::parse(&caps)?, profile)?;
    let bbox = bbox_param(&profile.bbox);
    let limit = FEATURE_LIMIT.to_string();
    let raw = fetch(
        &request_url(
            profile,
            &[
                ("SERVICE", "WFS"),
                ("VERSION", "1.0.0"),
                ("REQUEST", "GetFeature"),
                ("TYPENAME", &profile.layer),
                ("SRSNAME", "EPSG:4326"),
                ("BBOX", &bbox),
                ("MAXFEATURES", &limit),
                ("OUTPUTFORMAT", "application/json"),
            ],
        ),
        Media::Json,
        GEOJSON_MAX,
    )?;
    feature_collection(&raw, profile).ok_or_else(unavailable)
}

// ---------------------------------------------------------------- results

fn capabilities(protocol: Protocol) -> Value {
    let mut caps = json!({
        "metadata_read": true, "render": false, "feature_read": false, "query": false,
        "style": false, "edit": false, "export": false, "analysis": false, "offline": false
    });
    if protocol == Protocol::Wfs {
        caps["feature_read"] = json!(true);
        caps["query"] = json!(true); // only the fixed approved bounding-box sample query
    } else {
        caps["render"] = json!(true);
    }
    caps
}

fn result(profile: &Profile, scope: &str, bbox: Value, content: Map<String, Value>) -> Value {
    let mut out = json!({
        "availability": "available",
        "capabilities": capabilities(profile.protocol),
        "scope": scope,
        "layer_identifier": profile.layer,
        "crs": profile.crs,
        "bbox": bbox,
        "attribution": profile.attribution.s,
        "license_text": profile.license_text.s,
    });
    if let Value::Object(map) = &mut out {
        map.extend(content);
    }
    out
}

fn provider_preview(
    profile: &Profile,
    fetch: &mut Fetch,
    range: &mut RangeFetch,
) -> Result<Value, Fail> {
    let content = match profile.protocol {
        Protocol::Wms => wms_preview(profile, fetch)?,
        Protocol::Wfs => wfs_preview(profile, fetch)?,
        Protocol::WmtsXyz => tile::tile_preview(profile, fetch)?,
        Protocol::CogGeotiff if profile.cog.is_some() => {
            let full = profile.bbox.map(|v| json!(v));
            tiff::cog_preview(
                profile,
                range,
                &full,
                i64::from(MAP_SIZE),
                i64::from(MAP_SIZE),
            )?
        }
        Protocol::CogGeotiff => tiff::geotiff_preview(profile, fetch)?,
    };
    Ok(result(
        profile,
        "operator_approved_sample",
        json!(profile.bbox),
        content,
    ))
}

fn provider_viewport(
    profile: &Profile,
    range: &mut RangeFetch,
    viewport: &Value,
) -> Result<Value, Fail> {
    let crs = viewport.get("crs").ok_or_else(unavailable)?;
    let bbox = viewport
        .get("bbox")
        .and_then(Value::as_array)
        .ok_or_else(unavailable)?;
    let dim = |k| {
        viewport
            .get(k)
            .and_then(Value::as_i64)
            .ok_or_else(unavailable)
    };
    let (width, height) = (dim("width")?, dim("height")?);
    if profile.protocol != Protocol::CogGeotiff
        || !profile.cog.as_ref().is_some_and(|c| c.allow_viewport)
    {
        return Err(forbidden(
            "VIEWPORT_FORBIDDEN",
            "provider viewport not approved",
        ));
    }
    if !py_eq(crs, &json!(profile.crs)) {
        return Err(invalid("INVALID_VIEWPORT", "viewport CRS mismatch"));
    }
    let content = tiff::cog_preview(profile, range, bbox, width, height)?;
    Ok(result(
        profile,
        "operator_approved_viewport",
        Value::Array(bbox.clone()),
        content,
    ))
}

/// Native `provider_worker` driver: identical request/response contract.
pub(crate) fn prove_with(
    context: &Value,
    viewport: Option<&Value>,
    profiles: &str,
    fetch: &mut Fetch,
    range: &mut RangeFetch,
) -> Result<Value, Fail> {
    let (conn, allow) = records(context).ok_or_else(unavailable)?;
    let profile = approved_profile(&conn, &allow, profiles)?;
    // Floats need no pass through Python `repr` text: that is the shortest
    // round-trip form and serde_json (`float_roundtrip`) read it back unchanged.
    match viewport {
        None => provider_preview(&profile, fetch, range),
        Some(v) => provider_viewport(&profile, range, v),
    }
}

#[cfg(test)]
pub(super) mod tests;
