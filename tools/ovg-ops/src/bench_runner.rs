//! Native `tools/benchmark/rust-platform/benchmark_runner.py` (Spec 064 T003/T020):
//! deterministic GIS dataset seeder and comparative HTTP benchmark runner. Same flags,
//! same dataset (Python `random.Random` Mersenne Twister and `uuid5` are reproduced so a
//! seed yields the identical rows and identifiers), same `spec064-benchmark-v1` JSON and
//! Markdown report.
//!
//! Differences from the Python script, all forced by retiring Python:
//! - `--spawn-python-isolated` (alias `--spawn-isolated`) now migrates with the native
//!   `ovg-migrate` (`OVG_MIGRATE_BIN`, default `target/debug/ovg-migrate`) and starts the
//!   native API (`OVG_API_BIN`, default `target/debug/openvietgis-api-rust`) instead of
//!   alembic + uvicorn.
//! - The Python session/CSRF helpers (`issue_session_token`, `make_csrf_token`) and
//!   `schema_revision_digest` are reimplemented here byte for byte.
//! - The HTTP load generator is a std keep-alive HTTP/1.1 client over loopback (the
//!   target guard only admits `http://127.0.0.1|localhost|::1:18890-18999`), one thread and
//!   one persistent connection per concurrent worker, like the httpx pool it replaces.
//! - `environment.python_version` is the constant `none (native ovg-ops runner)`.
//!
//! Linux process CPU sampling assumes CLK_TCK=100. A keep-alive connection that dies before
//! the first response byte is reopened once, even for POST.

use crate::args;
use crate::fsutil::repo_root;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use chrono::{Duration as TimeDelta, SecondsFormat, Utc};
use hmac::{Hmac, Mac};
use ovg_pyjson::{self as pyjson, J};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use sqlx::{Connection, Executor, PgConnection, Row};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SCALE_MAP: [(&str, usize); 5] = [
    ("1k", 1_000),
    ("10k", 10_000),
    ("30k", 30_000),
    ("100k", 100_000),
    ("1m", 1_000_000),
];

// Development-only fixture credentials of the isolated loopback benchmark database.
const DEFAULT_EDIT_FEATURES: usize = 50;
const DEFAULT_ADMIN_PG_URL: &str = "postgresql://openvietgis:openvietgis@127.0.0.1:54330/postgres"; // gitleaks:allow
const DEFAULT_BENCH_DB_NAME: &str = "openvietgis_bench_064";
const DEFAULT_RUNTIME_USER: &str = "openvietgis_runtime";
const DEFAULT_RUNTIME_PASS: &str = "openvietgis-runtime-dev"; // gitleaks:allow
const DEFAULT_SESSION_SECRET: &str = "openvietgis-bench-session-secret-064"; // gitleaks:allow
const DEFAULT_CSRF_SECRET: &str = "openvietgis-bench-csrf-secret-064"; // gitleaks:allow
const DEFAULT_BOOTSTRAP_SECRET: &str = "openvietgis-bench-bootstrap-secret-064"; // gitleaks:allow

const NAMESPACE_URL: [u8; 16] = [
    0x6b, 0xa7, 0xb8, 0x11, 0x9d, 0xad, 0x11, 0xd1, 0x80, 0xb4, 0x00, 0xc0, 0x4f, 0xd4, 0x30, 0xc8,
];

fn scale_count(tier: &str) -> Option<usize> {
    SCALE_MAP
        .iter()
        .find(|(name, _)| *name == tier)
        .map(|(_, count)| *count)
}

// ---------------------------------------------------------------- URL guards

struct Url {
    scheme: String,
    username: Option<String>,
    host: String,
    port: Option<u16>,
    path: String,
    query: String,
    fragment: String,
}

/// The subset of `urllib.parse.urlparse` the guards inspect.
fn urlparse(text: &str) -> Url {
    let (rest, fragment) = text.split_once('#').unwrap_or((text, ""));
    let (rest, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (scheme, rest) = match rest.split_once(':') {
        Some((scheme, after))
            if scheme
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) =>
        {
            (scheme.to_ascii_lowercase(), after)
        }
        _ => (String::new(), rest),
    };
    let (netloc, path) = match rest.strip_prefix("//") {
        Some(body) => match body.find('/') {
            Some(index) => (&body[..index], &body[index..]),
            None => (body, ""),
        },
        None => ("", rest),
    };
    let (userinfo, hostinfo) = match netloc.rsplit_once('@') {
        Some((user, host)) => (Some(user), host),
        None => (None, netloc),
    };
    let (host, port_text) = if let Some(inner) = hostinfo.strip_prefix('[') {
        match inner.split_once(']') {
            Some((host, after)) => (host, after.strip_prefix(':')),
            None => (inner, None),
        }
    } else {
        match hostinfo.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (hostinfo, None),
        }
    };
    Url {
        scheme,
        username: userinfo.map(|user| user.split(':').next().unwrap_or("").to_owned()),
        host: host.to_ascii_lowercase(),
        port: port_text.and_then(|port| port.parse::<u16>().ok()),
        path: path.to_owned(),
        query: query.to_owned(),
        fragment: fragment.to_owned(),
    }
}

fn loopback(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

fn assert_safe_admin_url(db_url: &str) -> Result<(), String> {
    let parsed = urlparse(db_url);
    if parsed.scheme != "postgresql"
        || !loopback(&parsed.host)
        || !matches!(parsed.port, Some(54330 | 54331))
        || parsed.path != "/postgres"
        || !parsed.query.is_empty()
        || !parsed.fragment.is_empty()
    {
        return Err(
            "Benchmark admin must use a dedicated loopback PostGIS port (54330 or 54331)"
                .to_owned(),
        );
    }
    Ok(())
}

fn assert_safe_bench_db(db_url: &str, isolated_port: u16) -> Result<String, String> {
    let parsed = urlparse(db_url);
    let db_name = parsed.path.trim_start_matches('/').to_owned();
    let name_ok = regex::Regex::new(r"^openvietgis_bench_[a-z0-9_]{1,44}$")
        .map(|pattern| pattern.is_match(&db_name))
        .unwrap_or(false);
    if parsed.scheme != "postgresql"
        || !loopback(&parsed.host)
        || !matches!(isolated_port, 54330 | 54332)
        || parsed.port != Some(isolated_port)
        || (isolated_port == 54332 && !db_name.starts_with("openvietgis_bench_spec065_"))
        || !parsed.query.is_empty()
        || !parsed.fragment.is_empty()
        || !name_ok
    {
        return Err("Refusing non-isolated benchmark database".to_owned());
    }
    Ok(db_name)
}

fn assert_safe_http_target(url: &str) -> Result<(), String> {
    let parsed = urlparse(url);
    if parsed.scheme != "http"
        || !loopback(&parsed.host)
        || !parsed
            .port
            .is_some_and(|port| (18890..19000).contains(&port))
        || parsed.username.is_some()
        || !(parsed.path.is_empty() || parsed.path == "/")
        || !parsed.query.is_empty()
        || !parsed.fragment.is_empty()
    {
        return Err(
            "Benchmark target must be an isolated loopback HTTP port 18890\u{2013}18999".to_owned(),
        );
    }
    Ok(())
}

// ------------------------------------------------- Python-compatible primitives

/// CPython `random.Random(int)`: MT19937 seeded through `init_by_array`.
struct Mt {
    state: [u32; 624],
    index: usize,
}

impl Mt {
    fn new(seed: i64) -> Mt {
        let mut magnitude = seed.unsigned_abs();
        let mut key: Vec<u32> = Vec::new();
        if magnitude == 0 {
            key.push(0);
        }
        while magnitude > 0 {
            key.push(magnitude as u32);
            magnitude >>= 32;
        }
        let mut state = [0u32; 624];
        state[0] = 19_650_218;
        for i in 1..624 {
            state[i] = 1_812_433_253u32
                .wrapping_mul(state[i - 1] ^ (state[i - 1] >> 30))
                .wrapping_add(i as u32);
        }
        let (mut i, mut j) = (1usize, 0usize);
        for _ in 0..624usize.max(key.len()) {
            let prev = state[i - 1] ^ (state[i - 1] >> 30);
            state[i] = (state[i] ^ prev.wrapping_mul(1_664_525))
                .wrapping_add(key[j])
                .wrapping_add(j as u32);
            i += 1;
            j += 1;
            if i >= 624 {
                state[0] = state[623];
                i = 1;
            }
            if j >= key.len() {
                j = 0;
            }
        }
        for _ in 0..623 {
            let prev = state[i - 1] ^ (state[i - 1] >> 30);
            state[i] = (state[i] ^ prev.wrapping_mul(1_566_083_941)).wrapping_sub(i as u32);
            i += 1;
            if i >= 624 {
                state[0] = state[623];
                i = 1;
            }
        }
        state[0] = 0x8000_0000;
        Mt { state, index: 624 }
    }

    fn next_u32(&mut self) -> u32 {
        if self.index >= 624 {
            for k in 0..624 {
                let y = (self.state[k] & 0x8000_0000) | (self.state[(k + 1) % 624] & 0x7fff_ffff);
                let mag = if y & 1 == 1 { 0x9908_b0df } else { 0 };
                self.state[k] = self.state[(k + 397) % 624] ^ (y >> 1) ^ mag;
            }
            self.index = 0;
        }
        let mut y = self.state[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^ (y >> 18)
    }

    /// `random.random()`: 53 bits from two 32-bit draws.
    fn random(&mut self) -> f64 {
        let a = (self.next_u32() >> 5) as f64;
        let b = (self.next_u32() >> 6) as f64;
        (a * 67_108_864.0 + b) / 9_007_199_254_740_992.0
    }
}

/// `round(value, digits)`: correctly rounded decimal expansion of the binary value.
fn round_to(value: f64, digits: usize) -> f64 {
    format!("{value:.digits$}").parse().unwrap_or(value)
}

/// `repr(float)` for the benchmark's value range (no exponent form needed).
fn pyf(value: f64) -> String {
    let text = format!("{value}");
    if text.contains('.') || text.contains('e') {
        text
    } else {
        format!("{text}.0")
    }
}

fn hex_of(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn fmt_uuid(b: &[u8; 16]) -> String {
    let h = hex_of(b);
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

fn uuid5(namespace: &[u8; 16], name: &str) -> String {
    let mut hasher = Sha1::new();
    hasher.update(namespace);
    hasher.update(name.as_bytes());
    let digest = hasher.finalize();
    let mut b = [0u8; 16];
    b.copy_from_slice(&digest[..16]);
    b[6] = (b[6] & 0x0f) | 0x50;
    b[8] = (b[8] & 0x3f) | 0x80;
    fmt_uuid(&b)
}

fn det_uuid(seed: i64, key: &str) -> String {
    uuid5(
        &NAMESPACE_URL,
        &format!("openvietgis/spec064-bench/seed-{seed}/{key}"),
    )
}

fn random_bytes(count: usize) -> Result<Vec<u8>, String> {
    let mut bytes = vec![0u8; count];
    getrandom::getrandom(&mut bytes).map_err(|error| format!("OS entropy unavailable: {error}"))?;
    Ok(bytes)
}

fn uuid4() -> Result<String, String> {
    let mut b = [0u8; 16];
    b.copy_from_slice(&random_bytes(16)?);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    Ok(fmt_uuid(&b))
}

fn uuid4_hex_prefix(chars: usize) -> Result<String, String> {
    Ok(uuid4()?.replace('-', "")[..chars].to_owned())
}

fn sha256_hex(text: &str) -> String {
    hex_of(&Sha256::digest(text.as_bytes()))
}

/// `(raw session token, sha256(secret), csrf token)` exactly as the API issues them.
fn make_session_and_csrf(
    session_id: &str,
    csrf_secret: &str,
) -> Result<(String, Vec<u8>, String), String> {
    let secret = format!("s_{}", URL_SAFE_NO_PAD.encode(random_bytes(32)?));
    let token = format!("ovgs_{}.{}", session_id.replace('-', ""), secret);
    let digest = Sha256::digest(secret.as_bytes()).to_vec();
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(csrf_secret.as_bytes())
        .map_err(|error| error.to_string())?;
    mac.update(token.as_bytes());
    let csrf = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
    Ok((token, digest, csrf))
}

// ------------------------------------------------------------------ JSON glue

fn jget<'a>(value: &'a J, path: &[&str]) -> &'a J {
    static NULL: J = J::Null;
    let mut current = value;
    for key in path {
        current = match current.get(key) {
            Some(next) => next,
            None => return &NULL,
        };
    }
    current
}

fn jstr(value: &J, path: &[&str]) -> Result<String, String> {
    jget(value, path)
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("manifest is missing {}", path.join(".")))
}

fn jnum(value: &J) -> f64 {
    match value {
        J::Int(text) | J::Float(text) => text.parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// Python `repr` of a decoded scalar (as written by an f-string).
fn jrepr(value: &J) -> String {
    match value {
        J::Str(text) => text.clone(),
        J::Bool(true) => "True".to_owned(),
        J::Bool(false) => "False".to_owned(),
        J::Null => "None".to_owned(),
        other => pyjson::dumps(other),
    }
}

fn jround(value: f64, digits: usize) -> J {
    J::Float(format!("{value:.digits$}"))
}

fn jfloat(value: f64) -> J {
    J::Float(pyf(value))
}

fn compact(value: &J) -> String {
    pyjson::dumps_with(value, pyjson::COMPACT_SORTED)
}

fn commas(value: i64) -> String {
    let digits = value.abs().to_string();
    let mut out = String::new();
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if value < 0 {
        format!("-{out}")
    } else {
        out
    }
}

fn utc_now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Micros, false)
}

// ----------------------------------------------------------- process monitor

fn read_proc_mem(pid: u32) -> (Option<f64>, Option<f64>) {
    let Ok(text) = fs::read_to_string(format!("/proc/{pid}/status")) else {
        return (None, None);
    };
    let mib = |key| {
        text.lines()
            .find_map(|line| line.strip_prefix(key))?
            .split_whitespace()
            .next()?
            .parse::<f64>()
            .ok()
            .map(|kib| kib / 1024.0)
    };
    (mib("VmRSS:"), mib("VmHWM:"))
}

fn read_proc_cpu(pid: u32) -> Option<f64> {
    let text = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (_, tail) = text.rsplit_once(')')?;
    let parts: Vec<&str> = tail.split_whitespace().collect();
    let tick = |index: usize| parts.get(index).and_then(|v| v.parse::<f64>().ok());
    Some((tick(11)? + tick(12)?) / 100.0)
}

fn update_peak(peak: &Mutex<Option<f64>>, rss: Option<f64>, hwm: Option<f64>) -> Option<f64> {
    let mut peak = peak.lock().unwrap();
    *peak = [*peak, rss, hwm].into_iter().flatten().reduce(f64::max);
    *peak
}

fn measurement(value: Option<f64>, digits: usize) -> J {
    value.map_or(J::Null, |value| jround(value, digits))
}

fn measurement_text(value: &J, unit: &str) -> String {
    match value {
        J::Null => "Unavailable".to_owned(),
        value => format!("{}{unit}", jrepr(value)),
    }
}

struct Monitor {
    pid: Option<u32>,
    idle_rss: Option<f64>,
    start_cpu: Option<f64>,
    peak: Arc<Mutex<Option<f64>>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Monitor {
    fn start(pid: Option<u32>) -> Monitor {
        let mut monitor = Monitor {
            pid,
            idle_rss: None,
            start_cpu: None,
            peak: Arc::new(Mutex::new(None)),
            stop: Arc::new(AtomicBool::new(false)),
            thread: None,
        };
        let Some(pid) = pid else {
            return monitor;
        };
        let (rss, hwm) = read_proc_mem(pid);
        monitor.idle_rss = rss;
        monitor.start_cpu = read_proc_cpu(pid);
        if update_peak(&monitor.peak, rss, hwm).is_none() {
            return monitor;
        }
        let (peak, stop) = (Arc::clone(&monitor.peak), Arc::clone(&monitor.stop));
        monitor.thread = Some(std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let (rss, hwm) = read_proc_mem(pid);
                update_peak(&peak, rss, hwm);
                std::thread::sleep(Duration::from_millis(100));
            }
        }));
        monitor
    }

    fn snapshot(&self) -> J {
        let (rss, hwm) = self.pid.map(read_proc_mem).unwrap_or_default();
        J::obj(vec![
            ("current_rss_mib", measurement(rss, 2)),
            (
                "peak_hwm_mib",
                measurement(update_peak(&self.peak, rss, hwm), 2),
            ),
        ])
    }

    fn stop(mut self) -> J {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        let (end_rss, end_hwm) = self.pid.map(read_proc_mem).unwrap_or_default();
        let peak = update_peak(&self.peak, end_rss, end_hwm);
        let cpu = self
            .start_cpu
            .zip(self.pid.and_then(read_proc_cpu))
            .map(|(start, end)| end - start)
            .filter(|elapsed| *elapsed >= 0.0);
        J::obj(vec![
            ("idle_rss_mib", measurement(self.idle_rss, 2)),
            ("end_rss_mib", measurement(end_rss, 2)),
            ("peak_rss_mib", measurement(peak, 2)),
            ("cpu_seconds", measurement(cpu, 3)),
        ])
    }
}

// --------------------------------------------------------------- HTTP client

struct Resp {
    status: u16,
    body: Vec<u8>,
}

impl Resp {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    fn json(&self) -> Result<J, String> {
        pyjson::parse(&self.text()).map_err(|error| format!("JSONDecodeError: {error}"))
    }
}

/// One persistent HTTP/1.1 connection (httpx pool member); not shared between threads.
struct Client {
    host: String,
    port: u16,
    cookie: String,
    csrf: String,
    timeout_s: u64,
    stream: Option<BufReader<TcpStream>>,
}

fn io_class(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => "ReadTimeout",
        std::io::ErrorKind::ConnectionRefused => "ConnectError",
        _ => "ReadError",
    }
    .to_owned()
}

impl Client {
    fn new(base_url: &str, cookie: &str, csrf: &str) -> Result<Client, String> {
        let parsed = urlparse(base_url);
        let port = parsed
            .port
            .ok_or_else(|| format!("no port in {base_url}"))?;
        Ok(Client {
            host: parsed.host,
            port,
            cookie: cookie.to_owned(),
            csrf: csrf.to_owned(),
            timeout_s: 120,
            stream: None,
        })
    }

    fn fork(&self) -> Client {
        Client {
            host: self.host.clone(),
            port: self.port,
            cookie: self.cookie.clone(),
            csrf: self.csrf.clone(),
            timeout_s: self.timeout_s,
            stream: None,
        }
    }

    fn connect(&self) -> Result<BufReader<TcpStream>, String> {
        let address = (self.host.as_str(), self.port)
            .to_socket_addrs()
            .map_err(|_| "ConnectError".to_owned())?
            .next()
            .ok_or_else(|| "ConnectError".to_owned())?;
        let stream = TcpStream::connect_timeout(&address, Duration::from_secs(10))
            .map_err(|_| "ConnectError".to_owned())?;
        let limit = Some(Duration::from_secs(self.timeout_s));
        stream
            .set_read_timeout(limit)
            .and_then(|()| stream.set_write_timeout(limit))
            .and_then(|()| stream.set_nodelay(true))
            .map_err(|error| io_class(&error))?;
        Ok(BufReader::new(stream))
    }

    fn get(&mut self, path: &str) -> Result<Resp, String> {
        self.send("GET", path, None)
    }

    fn post(&mut self, path: &str, body: String) -> Result<Resp, String> {
        self.send("POST", path, Some(body))
    }

    fn send(&mut self, method: &str, path: &str, body: Option<String>) -> Result<Resp, String> {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        let mut head = format!(
            "{method} {path} HTTP/1.1\r\nHost: {host}:{}\r\nConnection: keep-alive\r\nAccept: */*\r\n",
            self.port
        );
        if !self.cookie.is_empty() {
            head.push_str(&format!("Cookie: ovg_session={}\r\n", self.cookie));
        }
        if let Some(payload) = &body {
            head.push_str("Content-Type: application/json\r\n");
            if !self.csrf.is_empty() {
                head.push_str(&format!("x-openvietgis-csrf: {}\r\n", self.csrf));
            }
            head.push_str(&format!("Content-Length: {}\r\n", payload.len()));
        }
        head.push_str("\r\n");
        let mut request = head.into_bytes();
        if let Some(payload) = body {
            request.extend_from_slice(payload.as_bytes());
        }
        let reused = self.stream.is_some();
        match self.exchange(&request) {
            Err(error) if reused && error.starts_with("stale:") => {
                self.stream = None;
                self.exchange(&request)
                    .map_err(|e| e.trim_start_matches("stale:").to_owned())
            }
            other => other.map_err(|e| e.trim_start_matches("stale:").to_owned()),
        }
    }

    /// `stale:` marks a failure before the first response byte (reusable connection died).
    fn exchange(&mut self, request: &[u8]) -> Result<Resp, String> {
        if self.stream.is_none() {
            self.stream = Some(self.connect()?);
        }
        let result = self.exchange_open(request);
        if result.is_err() {
            self.stream = None;
        }
        result
    }

    fn exchange_open(&mut self, request: &[u8]) -> Result<Resp, String> {
        let Some(reader) = self.stream.as_mut() else {
            return Err("ConnectError".to_owned());
        };
        reader
            .get_mut()
            .write_all(request)
            .map_err(|error| format!("stale:{}", io_class(&error)))?;
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => return Err("stale:RemoteProtocolError".to_owned()),
            Ok(_) => {}
            Err(error) => {
                // A timed-out request may already be executing: never replay it.
                let class = io_class(&error);
                return Err(if class == "ReadTimeout" {
                    class
                } else {
                    format!("stale:{class}")
                });
            }
        }
        let status = line
            .split_whitespace()
            .nth(1)
            .and_then(|code| code.parse::<u16>().ok())
            .ok_or_else(|| "RemoteProtocolError".to_owned())?;
        let (mut chunked, mut length, mut close) = (false, None::<usize>, false);
        loop {
            line.clear();
            let read = reader
                .read_line(&mut line)
                .map_err(|error| io_class(&error))?;
            let header = line.trim_end();
            if read == 0 || header.is_empty() {
                break;
            }
            if let Some((name, value)) = header.split_once(':') {
                let (name, value) = (
                    name.trim().to_ascii_lowercase(),
                    value.trim().to_ascii_lowercase(),
                );
                match name.as_str() {
                    "transfer-encoding" if value.contains("chunked") => chunked = true,
                    "content-length" => length = value.parse().ok(),
                    "connection" if value.contains("close") => close = true,
                    _ => {}
                }
            }
        }
        let mut body = Vec::new();
        if status == 204 || status == 304 || (100..200).contains(&status) {
            // no body
        } else if chunked {
            loop {
                line.clear();
                reader
                    .read_line(&mut line)
                    .map_err(|error| io_class(&error))?;
                let size = usize::from_str_radix(line.trim().split(';').next().unwrap_or(""), 16)
                    .map_err(|_| "RemoteProtocolError".to_owned())?;
                if size == 0 {
                    loop {
                        line.clear();
                        let read = reader
                            .read_line(&mut line)
                            .map_err(|error| io_class(&error))?;
                        if read == 0 || line.trim_end().is_empty() {
                            break;
                        }
                    }
                    break;
                }
                let start = body.len();
                body.resize(start + size, 0);
                reader
                    .read_exact(&mut body[start..])
                    .map_err(|error| io_class(&error))?;
                let mut crlf = [0u8; 2];
                reader
                    .read_exact(&mut crlf)
                    .map_err(|error| io_class(&error))?;
            }
        } else if let Some(length) = length {
            body.resize(length, 0);
            reader
                .read_exact(&mut body)
                .map_err(|error| io_class(&error))?;
        } else {
            reader
                .read_to_end(&mut body)
                .map_err(|error| io_class(&error))?;
            close = true;
        }
        if close {
            self.stream = None;
        }
        Ok(Resp { status, body })
    }
}

// --------------------------------------------------------------- load steps

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    if sorted.len() == 1 {
        return sorted[0];
    }
    let rank = (p / 100.0) * (sorted.len() - 1) as f64;
    let (lo, hi) = (rank.floor() as usize, rank.ceil() as usize);
    if lo == hi {
        return sorted[lo];
    }
    sorted[lo] + (rank - lo as f64) * (sorted[hi] - sorted[lo])
}

type StatusCounts = Vec<(String, i64)>;

fn bump(counts: &mut StatusCounts, key: String) {
    match counts.iter_mut().find(|(name, _)| *name == key) {
        Some(slot) => slot.1 += 1,
        None => counts.push((key, 1)),
    }
}

fn summarize_latencies(
    latencies: &[f64],
    elapsed_s: f64,
    total: usize,
    errors: usize,
    status_counts: &StatusCounts,
    extra: Vec<(&str, J)>,
) -> J {
    let mut s = latencies.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mean = if s.is_empty() {
        0.0
    } else {
        s.iter().sum::<f64>() / s.len() as f64
    };
    let pct = |p: f64| if s.is_empty() { 0.0 } else { percentile(&s, p) };
    let mut entries: Vec<(&str, J)> = vec![
        ("requests", J::i(total as i64)),
        ("succeeded", J::i(total as i64 - errors as i64)),
        ("errors", J::i(errors as i64)),
        (
            "error_rate_pct",
            jround(
                if total > 0 {
                    errors as f64 / total as f64 * 100.0
                } else {
                    0.0
                },
                3,
            ),
        ),
        ("duration_s", jround(elapsed_s, 4)),
        (
            "throughput_rps",
            jround(
                if elapsed_s > 0.0 {
                    total as f64 / elapsed_s
                } else {
                    0.0
                },
                2,
            ),
        ),
        ("min_ms", jround(s.first().copied().unwrap_or(0.0), 3)),
        ("mean_ms", jround(mean, 3)),
        ("p50_ms", jround(pct(50.0), 3)),
        ("p95_ms", jround(pct(95.0), 3)),
        ("p99_ms", jround(pct(99.0), 3)),
        ("max_ms", jround(s.last().copied().unwrap_or(0.0), 3)),
        (
            "status_counts",
            J::Obj(
                status_counts
                    .iter()
                    .map(|(k, v)| (k.clone(), J::i(*v)))
                    .collect(),
            ),
        ),
    ];
    entries.extend(extra);
    J::obj(entries)
}

type Call<'a> = dyn Fn(&mut Client, usize) -> Result<Resp, String> + Sync + 'a;

struct Shared {
    counter: usize,
    latencies: Vec<f64>,
    errors: usize,
    status: StatusCounts,
}

/// `concurrency` threads drain `total` request indices, each on its own connection.
fn run_load_step(
    base: &Client,
    concurrency: usize,
    total: usize,
    call: &Call<'_>,
    expected: &[u16],
) -> J {
    let shared = Mutex::new(Shared {
        counter: 0,
        latencies: Vec::new(),
        errors: 0,
        status: Vec::new(),
    });
    let wall = Instant::now();
    std::thread::scope(|scope| {
        for _ in 0..concurrency {
            let mut client = base.fork();
            let shared = &shared;
            scope.spawn(move || loop {
                let index = {
                    let mut state = shared.lock().unwrap();
                    if state.counter >= total {
                        return;
                    }
                    state.counter += 1;
                    state.counter - 1
                };
                let started = Instant::now();
                let outcome = call(&mut client, index);
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                let mut state = shared.lock().unwrap();
                state.latencies.push(elapsed_ms);
                match outcome {
                    Ok(resp) => {
                        bump(&mut state.status, resp.status.to_string());
                        if !expected.contains(&resp.status) {
                            state.errors += 1;
                            if state.errors <= 2 {
                                let excerpt: String = resp.text().chars().take(200).collect();
                                println!(
                                    "  [warn] unexpected status={} body={excerpt}",
                                    resp.status
                                );
                            }
                        }
                    }
                    Err(class) => {
                        state.errors += 1;
                        bump(&mut state.status, format!("EXC:{class}"));
                    }
                }
            });
        }
    });
    let wall_s = wall.elapsed().as_secs_f64();
    let state = shared.into_inner().unwrap();
    summarize_latencies(
        &state.latencies,
        wall_s,
        total,
        state.errors,
        &state.status,
        vec![],
    )
}

// ------------------------------------------------------------------- seeding

fn lit(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

fn sql_err(error: sqlx::Error) -> String {
    error.to_string()
}

async fn exec(conn: &mut PgConnection, sql: &str) -> Result<(), String> {
    (&mut *conn).execute(sql).await.map(|_| ()).map_err(sql_err)
}

fn copy_escape(value: &str, out: &mut Vec<u8>) {
    for byte in value.bytes() {
        match byte {
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'\t' => out.extend_from_slice(b"\\t"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            other => out.push(other),
        }
    }
}

type FeatureRow = (String, String, String);

fn attrs_json(code: &str, ward: &str, metric: usize, active: bool) -> String {
    format!(r#"{{"code":"{code}","ward":"{ward}","metric_val":{metric},"active":{active}}}"#)
}

async fn copy_features(
    conn: &mut PgConnection,
    ids: [&str; 3],
    content_rev: &str,
    schema_rev: &str,
    rows: Box<dyn Iterator<Item = FeatureRow>>,
) -> Result<usize, String> {
    let mut copy = conn
        .copy_in_raw(
            "COPY spatial.reference_features (organization_id, project_id, source_id, \
             feature_id, attributes, geometry, geometry_state, content_revision, \
             schema_revision) FROM STDIN",
        )
        .await
        .map_err(sql_err)?;
    let (mut buffer, mut count) = (Vec::with_capacity(1 << 20), 0usize);
    for (feature_id, attributes, ewkt) in rows {
        let columns: [&str; 9] = [
            ids[0],
            ids[1],
            ids[2],
            &feature_id,
            &attributes,
            &ewkt,
            "present",
            content_rev,
            schema_rev,
        ];
        for (index, column) in columns.iter().enumerate() {
            if index > 0 {
                buffer.push(b'\t');
            }
            copy_escape(column, &mut buffer);
        }
        buffer.push(b'\n');
        count += 1;
        if buffer.len() >= 1 << 20 {
            copy.send(buffer.as_slice()).await.map_err(sql_err)?;
            buffer.clear();
        }
    }
    if !buffer.is_empty() {
        copy.send(buffer.as_slice()).await.map_err(sql_err)?;
    }
    copy.finish().await.map_err(sql_err)?;
    Ok(count)
}

fn gen_4326_polygons(seed: i64, count: usize) -> Box<dyn Iterator<Item = FeatureRow>> {
    let mut rng = Mt::new(seed + 101);
    Box::new((1..=count).map(move |i| {
        let lon = round_to(105.65 + rng.random() * 0.40, 6);
        let lat = round_to(20.85 + rng.random() * 0.30, 6);
        let d = 0.0005;
        let (lon_s, lat_s) = (pyf(lon), pyf(lat));
        let (lon_d, lat_d) = (format!("{:.6}", lon + d), format!("{:.6}", lat + d));
        let ewkt = format!(
            "SRID=4326;POLYGON(({lon_s} {lat_s}, {lon_d} {lat_s}, {lon_d} {lat_d}, {lon_s} {lat_d}, {lon_s} {lat_s}))"
        );
        let attrs = attrs_json(
            &format!("P4326-{i:06}"),
            &format!("HN-{:02}", (i % 24) + 1),
            (i * 17) % 10000,
            i % 5 != 0,
        );
        (format!("poly-{i:06}"), attrs, ewkt)
    }))
}

fn gen_4326_points(
    seed: i64,
    salt: i64,
    count: usize,
    prefix: String,
) -> Box<dyn Iterator<Item = FeatureRow>> {
    let mut rng = Mt::new(seed + salt);
    Box::new((1..=count).map(move |i| {
        let (lon, lat) = if i % 4 == 0 {
            (
                round_to(105.75 + rng.random() * 0.20, 6),
                round_to(20.90 + rng.random() * 0.20, 6),
            )
        } else {
            (
                round_to(105.00 + rng.random() * 2.00, 6),
                round_to(10.50 + rng.random() * 11.00, 6),
            )
        };
        let attrs = attrs_json(
            &format!("{}-{i:07}", prefix.to_uppercase()),
            &format!("VN-{:02}", (i % 63) + 1),
            (i * 31) % 50000,
            i % 3 != 0,
        );
        (
            format!("{prefix}-{i:07}"),
            attrs,
            format!("SRID=4326;POINT({} {})", pyf(lon), pyf(lat)),
        )
    }))
}

fn gen_vn5899_points(
    seed: i64,
    count: usize,
    (min_x, min_y, max_x, max_y): (f64, f64, f64, f64),
) -> Box<dyn Iterator<Item = FeatureRow>> {
    let mut rng = Mt::new(seed + 5899);
    Box::new((1..=count).map(move |i| {
        let x = round_to(min_x + rng.random() * (max_x - min_x), 3);
        let y = round_to(min_y + rng.random() * (max_y - min_y), 3);
        let attrs = attrs_json(
            &format!("VN5899-{i:06}"),
            &format!("QN-{:02}", (i % 14) + 1),
            (i * 13) % 10000,
            true,
        );
        (
            format!("vn5899-{i:06}"),
            attrs,
            format!("SRID=5899;POINT({} {})", pyf(x), pyf(y)),
        )
    }))
}

fn gen_vn3405_points(seed: i64, count: usize) -> Box<dyn Iterator<Item = FeatureRow>> {
    let mut rng = Mt::new(seed + 3405);
    Box::new((1..=count).map(move |i| {
        let easting = round_to(520000.0 + rng.random() * 100000.0, 3);
        let northing = round_to(2280000.0 + rng.random() * 80000.0, 3);
        let attrs = attrs_json(
            &format!("VN3405-{i:06}"),
            &format!("UTM48-{:02}", (i % 16) + 1),
            (i * 19) % 10000,
            true,
        );
        (
            format!("vn3405-{i:06}"),
            attrs,
            format!("SRID=3405;POINT({} {})", pyf(easting), pyf(northing)),
        )
    }))
}

fn extent_json(min_x: f64, min_y: f64, max_x: f64, max_y: f64, crs: i64) -> J {
    J::obj(vec![
        ("min_x", jfloat(min_x)),
        ("min_y", jfloat(min_y)),
        ("max_x", jfloat(max_x)),
        ("max_y", jfloat(max_y)),
        ("crs_code", J::i(crs)),
    ])
}

/// `schema_revision_digest` (`r003-schema-v1`) for the fixed four-field benchmark schema.
fn schema_revision(family: &str) -> String {
    // Sorted by field_id as the Python digest orders them.
    let fields = [
        ("active", "Active", 3, "boolean"),
        ("code", "Code", 0, "text"),
        ("metric_val", "Metric Value", 2, "integer"),
        ("ward", "Ward", 1, "text"),
    ];
    let manifest = J::obj(vec![
        ("manifest_type", J::s("r003-schema-v1")),
        ("schema_state", J::s("known")),
        ("geometry_family", J::s(family)),
        ("dimensions", J::s("XY")),
        (
            "fields",
            J::Arr(
                fields
                    .iter()
                    .map(|(id, name, ordinal, kind)| {
                        J::obj(vec![
                            ("field_id", J::s(id)),
                            ("name", J::s(name)),
                            ("ordinal", J::i(*ordinal)),
                            ("type", J::s(kind)),
                            ("nullable", J::Bool(false)),
                        ])
                    })
                    .collect(),
            ),
        ),
    ]);
    sha256_hex(&compact(&manifest))
}

struct LayerSpec {
    ref_key: String,
    name: String,
    kind: &'static str,
    crs: i64,
    family: &'static str,
    count: usize,
    extent: Option<J>,
    validation_state: &'static str,
    validation_reason: Option<J>,
}

async fn seed_layer(
    conn: &mut PgConnection,
    seed: i64,
    org: &str,
    proj: &str,
    spec: LayerSpec,
    rows: Box<dyn Iterator<Item = FeatureRow>>,
) -> Result<J, String> {
    let source_id = det_uuid(seed, &format!("source/{}", spec.ref_key));
    let layer_id = det_uuid(seed, &format!("layer/{}", spec.ref_key));
    let fields = [
        ("code", "Code", 0, "text"),
        ("ward", "Ward", 1, "text"),
        ("metric_val", "Metric Value", 2, "integer"),
        ("active", "Active", 3, "boolean"),
    ];
    let schema_rev = schema_revision(spec.family);
    let content_rev = sha256_hex(&format!(
        "content:{seed}:{}:{}:{}:{}:v1",
        spec.ref_key, spec.crs, spec.family, spec.count
    ));
    let manifest_digest = sha256_hex(&format!("manifest:{seed}:{}:{}", spec.ref_key, spec.count));
    let now = utc_now_iso();
    let ready = spec.validation_state == "ready";
    let extent_state = if ready && spec.extent.is_some() {
        "available"
    } else if ready && spec.count == 0 {
        "empty"
    } else {
        "unavailable"
    };
    let reason = spec
        .validation_reason
        .as_ref()
        .map_or("NULL".to_owned(), |value| {
            format!("{}::jsonb", lit(&compact(value)))
        });
    let extent = spec.extent.as_ref().map_or("NULL".to_owned(), |value| {
        format!("{}::jsonb", lit(&compact(value)))
    });

    exec(
        conn,
        &format!(
            "INSERT INTO spatial.data_sources (id, organization_id, project_id, name, kind, \
             reference_key, fixture_version, manifest_digest, source_asset_id, lifecycle, \
             validation_state, validation_reason, source_crs, stored_crs, schema_state, \
             geometry_family, dimensions, feature_count_state, feature_count, extent_state, \
             extent, catalog_revision, content_revision, schema_revision, created_at, updated_at) \
             VALUES ({}, {}, {}, {}, {}, {}, 'bench-064-v1', {}, NULL, 'active', {}, {reason}, \
             {crs}, {crs}, 'known', {}, 'XY', 'known', {}, {}, {extent}, 1, {}, {}, {}, {})",
            lit(&source_id),
            lit(org),
            lit(proj),
            lit(&spec.name),
            lit(spec.kind),
            lit(&spec.ref_key),
            lit(&manifest_digest),
            lit(spec.validation_state),
            lit(spec.family),
            spec.count,
            lit(extent_state),
            lit(&content_rev),
            lit(&schema_rev),
            lit(&now),
            lit(&now),
            crs = spec.crs,
        ),
    )
    .await?;
    for (field_id, name, ordinal, kind) in fields {
        exec(
            conn,
            &format!(
                "INSERT INTO spatial.source_fields (organization_id, project_id, source_id, \
                 field_id, name, ordinal, type, nullable, schema_revision) \
                 VALUES ({}, {}, {}, {}, {}, {ordinal}, {}, false, {})",
                lit(org),
                lit(proj),
                lit(&source_id),
                lit(field_id),
                lit(name),
                lit(kind),
                lit(&schema_rev),
            ),
        )
        .await?;
    }
    exec(
        conn,
        &format!(
            "INSERT INTO spatial.layers (id, organization_id, project_id, source_id, name, \
             lifecycle, layer_revision, created_at, updated_at) \
             VALUES ({}, {}, {}, {}, {}, 'active', 1, {}, {})",
            lit(&layer_id),
            lit(org),
            lit(proj),
            lit(&source_id),
            lit(&spec.name),
            lit(&now),
            lit(&now),
        ),
    )
    .await?;
    let inserted = copy_features(
        conn,
        [org, proj, &source_id],
        &content_rev,
        &schema_rev,
        rows,
    )
    .await?;
    if inserted != spec.count {
        return Err(format!(
            "Expected {} features, inserted {inserted}",
            spec.count
        ));
    }
    Ok(J::obj(vec![
        ("ref_key", J::s(&spec.ref_key)),
        ("name", J::s(&spec.name)),
        ("source_id", J::s(&source_id)),
        ("layer_id", J::s(&layer_id)),
        ("crs", J::i(spec.crs)),
        ("geometry_family", J::s(spec.family)),
        ("feature_count", J::i(spec.count as i64)),
        ("validation_state", J::s(spec.validation_state)),
        ("content_revision", J::s(&content_rev)),
        ("schema_revision", J::s(&schema_rev)),
        ("extent", spec.extent.unwrap_or(J::Null)),
    ]))
}

async fn connect(url: &str) -> Result<PgConnection, String> {
    PgConnection::connect(url).await.map_err(sql_err)
}

fn spec(
    ref_key: &str,
    name: &str,
    kind: &'static str,
    crs: i64,
    family: &'static str,
    count: usize,
    extent: Option<J>,
) -> LayerSpec {
    LayerSpec {
        ref_key: ref_key.to_owned(),
        name: name.to_owned(),
        kind,
        crs,
        family,
        count,
        extent,
        validation_state: "ready",
        validation_reason: None,
    }
}

async fn seed_benchmark_database(
    admin_db_url: &str,
    seed: i64,
    scales: &[String],
    edit_count: usize,
    csrf_secret: &str,
) -> Result<J, String> {
    assert_safe_bench_db(admin_db_url, 54330)?;
    let started = Instant::now();
    let (org_a, org_b) = (det_uuid(seed, "org/alpha"), det_uuid(seed, "org/beta"));
    let (user_a, user_b) = (
        det_uuid(seed, "user/alpha-owner"),
        det_uuid(seed, "user/beta-owner"),
    );
    let (link_a, link_b) = (
        det_uuid(seed, "link/alpha-owner"),
        det_uuid(seed, "link/beta-owner"),
    );
    let (sess_a, sess_b) = (
        det_uuid(seed, "session/alpha-owner"),
        det_uuid(seed, "session/beta-owner"),
    );
    let (ws_a, ws_b) = (
        det_uuid(seed, "workspace/alpha"),
        det_uuid(seed, "workspace/beta"),
    );
    let (proj_a, proj_b) = (
        det_uuid(seed, "project/alpha"),
        det_uuid(seed, "project/beta"),
    );

    let (tok_a, hash_a, csrf_a) = make_session_and_csrf(&sess_a, csrf_secret)?;
    let (tok_b, hash_b, csrf_b) = make_session_and_csrf(&sess_b, csrf_secret)?;
    let now = utc_now_iso();
    let expires = (Utc::now() + TimeDelta::hours(8)).to_rfc3339_opts(SecondsFormat::Micros, false);

    let mut layers: Vec<(String, J)> = Vec::new();
    let mut conn = connect(admin_db_url).await?;
    exec(&mut conn, "BEGIN").await?;

    for (uid, lid, sid, shash, name, email) in [
        (
            &user_a,
            &link_a,
            &sess_a,
            &hash_a,
            "Bench Owner Alpha",
            "bench-alpha@example.test",
        ),
        (
            &user_b,
            &link_b,
            &sess_b,
            &hash_b,
            "Bench Owner Beta",
            "bench-beta@example.test",
        ),
    ] {
        exec(
            &mut conn,
            &format!(
                "INSERT INTO identity.users (id, display_name, email_snapshot, status, created_at, updated_at) \
                 VALUES ({}, {}, {}, 'active', {}, {})",
                lit(uid), lit(name), lit(email), lit(&now), lit(&now)
            ),
        )
        .await?;
        exec(
            &mut conn,
            &format!(
                "INSERT INTO identity.identity_links (id, user_id, issuer, subject, email_snapshot, \
                 email_verified, display_name_snapshot, created_at) \
                 VALUES ({}, {}, 'https://bench-issuer.example', {}, {}, true, {}, {})",
                lit(lid), lit(uid), lit(&format!("sub-{uid}")), lit(email), lit(name), lit(&now)
            ),
        )
        .await?;
        exec(
            &mut conn,
            &format!(
                "INSERT INTO identity.web_sessions (id, user_id, identity_link_id, secret_hash, issued_at, expires_at) \
                 VALUES ({}, {}, {}, '\\x{}', {}, {})",
                lit(sid), lit(uid), lit(lid), hex_of(shash), lit(&now), lit(&expires)
            ),
        )
        .await?;
    }

    for (oid, uid, oname, oslug, wid, pid, pname, pslug) in [
        (
            &org_a,
            &user_a,
            "Bench Org Alpha",
            format!("bench-alpha-{seed}"),
            &ws_a,
            &proj_a,
            "Bench Project Alpha",
            format!("proj-alpha-{seed}"),
        ),
        (
            &org_b,
            &user_b,
            "Bench Org Beta",
            format!("bench-beta-{seed}"),
            &ws_b,
            &proj_b,
            "Bench Project Beta",
            format!("proj-beta-{seed}"),
        ),
    ] {
        exec(
            &mut conn,
            &format!(
                "INSERT INTO org.organizations (id, name, slug, status, created_by_actor_type, \
                 created_by_actor_id, created_at, updated_at) \
                 VALUES ({}, {}, {}, 'active', 'human', {}, {}, {})",
                lit(oid),
                lit(oname),
                lit(&oslug),
                lit(uid),
                lit(&now),
                lit(&now)
            ),
        )
        .await?;
        exec(
            &mut conn,
            &format!(
                "INSERT INTO org.organization_memberships (id, organization_id, user_id, role, status, \
                 created_at, activated_at) VALUES ({}, {}, {}, 'owner', 'active', {}, {})",
                lit(&det_uuid(seed, &format!("member/{oid}/{uid}"))),
                lit(oid), lit(uid), lit(&now), lit(&now)
            ),
        )
        .await?;
        exec(
            &mut conn,
            &format!(
                "INSERT INTO workspace.workspaces (id, organization_id, name, slug, status, \
                 created_by_actor_type, created_by_actor_id, created_at, updated_at) \
                 VALUES ({}, {}, {}, {}, 'active', 'human', {}, {}, {})",
                lit(wid),
                lit(oid),
                lit(&format!("{oname} Workspace")),
                lit(&format!("ws-{oslug}")),
                lit(uid),
                lit(&now),
                lit(&now)
            ),
        )
        .await?;
        exec(
            &mut conn,
            &format!(
                "INSERT INTO workspace.projects (id, organization_id, workspace_id, name, slug, status, \
                 created_by_actor_type, created_by_actor_id, created_at, updated_at) \
                 VALUES ({}, {}, {}, {}, {}, 'active', 'human', {}, {}, {})",
                lit(pid), lit(oid), lit(wid), lit(pname), lit(&pslug), lit(uid), lit(&now), lit(&now)
            ),
        )
        .await?;
    }

    exec(
        &mut conn,
        &format!(
            "UPDATE platform.installation_state \
             SET initialized_at = COALESCE(initialized_at, {n}), \
                 initial_organization_id = COALESCE(initial_organization_id, {o}), \
                 initialized_by_user_id = COALESCE(initialized_by_user_id, {u}), \
                 updated_at = {n} \
             WHERE singleton_key = 'installation'",
            n = lit(&now),
            o = lit(&org_a),
            u = lit(&user_a),
        ),
    )
    .await?;

    for tier in scales {
        let count = scale_count(tier).ok_or_else(|| format!("unknown scale {tier}"))?;
        let layer = if tier == "1k" {
            seed_layer(
                &mut conn,
                seed,
                &org_a,
                &proj_a,
                spec(
                    &format!("bench_4326_{tier}"),
                    &format!("Bench EPSG:4326 Polygon {tier}"),
                    "derived_processing",
                    4326,
                    "Polygon",
                    count,
                    Some(extent_json(105.65, 20.85, 106.06, 21.16, 4326)),
                ),
                gen_4326_polygons(seed, count),
            )
            .await?
        } else {
            seed_layer(
                &mut conn,
                seed,
                &org_a,
                &proj_a,
                spec(
                    &format!("bench_4326_{tier}"),
                    &format!("Bench EPSG:4326 Point {tier}"),
                    "derived_processing",
                    4326,
                    "Point",
                    count,
                    Some(extent_json(105.0, 10.5, 107.0, 21.5, 4326)),
                ),
                gen_4326_points(seed, count as i64, count, format!("p{tier}")),
            )
            .await?
        };
        layers.push((format!("epsg4326_{tier}"), layer));
    }

    // VN-2000 TM-3 107-45 extent: the approved Quang Ninh domain, transformed by PostGIS.
    let bounds = (&mut conn)
        .fetch_all(
            "SELECT ST_X(p), ST_Y(p) FROM (\
             SELECT ST_Transform(ST_SetSRID(ST_MakePoint(107.25, 20.85), 4326), 5899) AS p \
             UNION ALL \
             SELECT ST_Transform(ST_SetSRID(ST_MakePoint(107.85, 21.25), 4326), 5899) AS p) t",
        )
        .await
        .map_err(sql_err)?;
    if bounds.len() != 2 {
        return Err("expected two VN-2000 bound rows".to_owned());
    }
    let cell = |row: usize, column: usize| bounds[row].try_get::<f64, _>(column).map_err(sql_err);
    let (x0, y0, x1, y1) = (cell(0, 0)?, cell(0, 1)?, cell(1, 0)?, cell(1, 1)?);
    let (min_x, max_x, min_y, max_y) = (x0.min(x1), x0.max(x1), y0.min(y1), y0.max(y1));
    layers.push((
        "vn2000_5899_1k".to_owned(),
        seed_layer(
            &mut conn,
            seed,
            &org_a,
            &proj_a,
            spec(
                "reference_points_5899",
                "Bench VN-2000 EPSG:5899 1k",
                "reference_fixture",
                5899,
                "Point",
                1_000,
                Some(extent_json(
                    round_to(min_x, 3),
                    round_to(min_y, 3),
                    round_to(max_x, 3),
                    round_to(max_y, 3),
                    5899,
                )),
            ),
            gen_vn5899_points(seed, 1_000, (min_x, min_y, max_x, max_y)),
        )
        .await?,
    ));
    let mut not_ready = spec(
        "bench_vn2000_3405_1k",
        "Bench VN-2000 EPSG:3405 1k",
        "manual",
        3405,
        "Point",
        1_000,
        None,
    );
    not_ready.validation_state = "not_ready";
    not_ready.validation_reason = Some(J::obj(vec![
        ("code", J::s("UNSUPPORTED_CRS")),
        (
            "message",
            J::s("EPSG:3405 fixture stored for T010 CRS activation"),
        ),
    ]));
    layers.push((
        "vn2000_3405_1k".to_owned(),
        seed_layer(
            &mut conn,
            seed,
            &org_a,
            &proj_a,
            not_ready,
            gen_vn3405_points(seed, 1_000),
        )
        .await?,
    ));
    let national = || Some(extent_json(105.0, 10.5, 107.0, 21.5, 4326));
    layers.push((
        "edit_4326".to_owned(),
        seed_layer(
            &mut conn,
            seed,
            &org_a,
            &proj_a,
            spec(
                "bench_edit_4326",
                "Bench Mutable Edit Layer",
                "manual",
                4326,
                "Point",
                edit_count,
                national(),
            ),
            gen_4326_points(seed, 777, edit_count, "ed".to_owned()),
        )
        .await?,
    ));
    layers.push((
        "tenant_b_1k".to_owned(),
        seed_layer(
            &mut conn,
            seed,
            &org_b,
            &proj_b,
            spec(
                "bench_tenant_b_1k",
                "Bench Tenant B Layer",
                "manual",
                4326,
                "Point",
                100,
                national(),
            ),
            gen_4326_points(seed, 999, 100, "tb".to_owned()),
        )
        .await?,
    ));

    exec(&mut conn, "COMMIT").await?;
    exec(
        &mut conn,
        "ANALYZE spatial.data_sources, spatial.layers, spatial.reference_features",
    )
    .await?;
    let _ = conn.close().await;

    Ok(J::obj(vec![
        ("seed", J::i(seed)),
        ("scales", J::Arr(scales.iter().map(|s| J::s(s)).collect())),
        (
            "seed_duration_s",
            jround(started.elapsed().as_secs_f64(), 3),
        ),
        ("org_a_id", J::s(&org_a)),
        ("org_b_id", J::s(&org_b)),
        ("user_a_id", J::s(&user_a)),
        ("user_b_id", J::s(&user_b)),
        ("project_a_id", J::s(&proj_a)),
        ("project_b_id", J::s(&proj_b)),
        ("session_a_token", J::s(&tok_a)),
        ("csrf_a_token", J::s(&csrf_a)),
        ("session_b_token", J::s(&tok_b)),
        ("csrf_b_token", J::s(&csrf_b)),
        ("layers", J::Obj(layers)),
    ]))
}

// ----------------------------------------------------------------- metadata

fn command_output(program: &str, arguments: &[&str], cwd: &Path) -> Option<String> {
    let output = Command::new(program)
        .args(arguments)
        .current_dir(cwd)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn proc_value(path: &str, key: &str) -> Option<String> {
    fs::read_to_string(path)
        .ok()?
        .lines()
        .find(|line| line.starts_with(key))
        .map(str::to_owned)
}

async fn collect_environment_metadata(
    root: &Path,
    db_url: &str,
    target_url: &str,
    label: &str,
) -> J {
    let git_sha =
        command_output("git", &["rev-parse", "HEAD"], root).unwrap_or_else(|| "unknown".into());
    let git_branch = command_output("git", &["rev-parse", "--abbrev-ref", "HEAD"], root)
        .unwrap_or_else(|| "unknown".into());
    let cpu_model = proc_value("/proc/cpuinfo", "model name")
        .and_then(|line| line.split_once(':').map(|(_, v)| v.trim().to_owned()))
        .unwrap_or_else(|| "unknown".into());
    let mem_total_mib = proc_value("/proc/meminfo", "MemTotal:")
        .and_then(|line| {
            line.split_whitespace()
                .nth(1)
                .and_then(|v| v.parse::<f64>().ok())
        })
        .map(|kib| kib / 1024.0);
    let (mut pg_version, mut postgis_version) = ("unknown".to_owned(), "unknown".to_owned());
    let probe = async {
        let mut conn = connect(db_url).await?;
        let version = (&mut conn)
            .fetch_one("SELECT version()")
            .await
            .map_err(sql_err)?;
        let first: String = version.try_get(0).map_err(sql_err)?;
        let postgis = (&mut conn)
            .fetch_one("SELECT postgis_full_version()")
            .await
            .map_err(sql_err)?;
        let second: String = postgis.try_get(0).map_err(sql_err)?;
        Ok::<(String, String), String>((first, second))
    };
    match probe.await {
        Ok((first, second)) => {
            pg_version = first;
            postgis_version = second;
        }
        Err(error) => pg_version = format!("error: {error}"),
    }
    let hostname = fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|text| text.trim().to_owned())
        .or_else(|_| std::env::var("HOSTNAME"))
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .unwrap_or_else(|_| "unknown".into());
    let kernel = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    let os = format!("{}-{}", capitalize(std::env::consts::OS), kernel.trim());
    J::obj(vec![
        ("timestamp_utc", J::s(&utc_now_iso())),
        ("target_label", J::s(label)),
        ("target_url", J::s(target_url)),
        ("git_sha", J::s(&git_sha)),
        ("git_branch", J::s(&git_branch)),
        ("hostname", J::s(&hostname)),
        ("os", J::s(os.trim_end_matches('-'))),
        ("arch", J::s(std::env::consts::ARCH)),
        (
            "cpu_count",
            J::i(std::thread::available_parallelism().map_or(1, |n| n.get()) as i64),
        ),
        ("cpu_model", J::s(&cpu_model)),
        ("mem_total_mib", measurement(mem_total_mib, 1)),
        ("python_version", J::s("none (native ovg-ops runner)")),
        ("postgres_version", J::s(&pg_version)),
        ("postgis_version", J::s(&postgis_version)),
    ])
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or(String::new(), |c| {
        c.to_uppercase().collect::<String>() + chars.as_str()
    })
}

// ------------------------------------------------------------ benchmarks

fn rev_of(resp: &Resp) -> Result<String, String> {
    resp.json()?
        .get("resulting_content_revision")
        .and_then(J::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "KeyError: resulting_content_revision".to_owned())
}

#[allow(clippy::too_many_arguments)]
fn changeset_body(
    operation_id: &str,
    base_rev: &str,
    summary: &str,
    op_type: &str,
    feature_id: &str,
    coordinates: (f64, f64),
    properties: (&str, &str, i64),
) -> String {
    compact(&J::obj(vec![
        ("operation_id", J::s(operation_id)),
        ("base_content_revision", J::s(base_rev)),
        ("summary", J::s(summary)),
        (
            "operations",
            J::Arr(vec![J::obj(vec![
                ("op_type", J::s(op_type)),
                ("feature_id", J::s(feature_id)),
                (
                    "geometry",
                    J::obj(vec![
                        ("type", J::s("Point")),
                        (
                            "coordinates",
                            J::Arr(vec![jfloat(coordinates.0), jfloat(coordinates.1)]),
                        ),
                    ]),
                ),
                (
                    "properties",
                    J::obj(vec![
                        ("code", J::s(properties.0)),
                        ("ward", J::s(properties.1)),
                        ("metric_val", J::i(properties.2)),
                        ("active", J::Bool(true)),
                    ]),
                ),
            ])]),
        ),
    ]))
}

fn run_edit_and_conflict_benchmark(
    base: &Client,
    manifest: &J,
    concurrencies: &[usize],
    requests_per_level: usize,
) -> Result<J, String> {
    let org_id = jstr(manifest, &["org_a_id"])?;
    let proj_id = jstr(manifest, &["project_a_id"])?;
    let source_id = jstr(manifest, &["layers", "edit_4326", "source_id"])?;
    let layer_id = jstr(manifest, &["layers", "edit_4326", "layer_id"])?;
    let project = format!("/api/v1/organizations/{org_id}/projects/{proj_id}");
    let cs_url = format!("{project}/sources/{source_id}/changesets");
    let layer_url = format!("{project}/layers/{layer_id}");
    let mut client = base.fork();

    let initial = client.get(&layer_url)?;
    if !(200..300).contains(&initial.status) {
        return Err(format!(
            "HTTPStatusError: {} for {layer_url}",
            initial.status
        ));
    }
    let mut current_rev = initial
        .json()?
        .get("source")
        .and_then(|source| source.get("content_revision"))
        .and_then(J::as_str)
        .map(str::to_owned)
        .ok_or("KeyError: source.content_revision")?;
    let stale_rev = current_rev.clone();

    let mut cold_latencies = Vec::new();
    let mut cold_statuses: StatusCounts = Vec::new();
    let mut cold_errors = 0usize;
    let cold_started = Instant::now();
    for (tag, summary, op_type, coords, props, use_rev, expect) in [
        (
            "bench-cold-create-",
            "Cold benchmark create",
            "create",
            (105.84, 21.02),
            ("COLD-1", "HN-01", 100),
            0,
            201u16,
        ),
        (
            "bench-cold-update-",
            "Cold benchmark update",
            "update",
            (105.845, 21.025),
            ("COLD-1-UPD", "HN-01", 101),
            0,
            201,
        ),
        (
            "bench-cold-conflict-",
            "Expected stale revision conflict",
            "update",
            (105.85, 21.03),
            ("CONFLICT", "HN-01", 102),
            1,
            409,
        ),
    ] {
        let rev = if use_rev == 1 {
            stale_rev.clone()
        } else {
            current_rev.clone()
        };
        let body = changeset_body(
            &format!("{tag}{}", uuid4_hex_prefix(12)?),
            &rev,
            summary,
            op_type,
            "bench-cold-f1",
            coords,
            props,
        );
        let started = Instant::now();
        let resp = client.post(&cs_url, body)?;
        cold_latencies.push(started.elapsed().as_secs_f64() * 1000.0);
        bump(&mut cold_statuses, resp.status.to_string());
        if expect == 201 {
            if resp.status == 201 {
                current_rev = rev_of(&resp)?;
            } else {
                cold_errors += 1;
            }
        } else if resp.status != 409 {
            cold_errors += 1;
        }
    }
    let cold = summarize_latencies(
        &cold_latencies,
        cold_started.elapsed().as_secs_f64(),
        3,
        cold_errors,
        &cold_statuses,
        vec![],
    );

    let mut warm: Vec<(String, J)> = Vec::new();
    let mut seq_counter = 0usize;
    let mut pool: Vec<Client> = Vec::new();
    for &c in concurrencies {
        let mut total = c.max(requests_per_level.min(if c == 1 { 40 } else { requests_per_level }));
        let mut latencies = Vec::new();
        let mut status_counts: StatusCounts = Vec::new();
        let mut errors = 0usize;
        let wall = Instant::now();
        if c == 1 {
            for i in 0..total {
                seq_counter += 1;
                let probe = i % 5 == 4;
                let use_rev = if probe { &stale_rev } else { &current_rev };
                let fid = if probe {
                    "bench-cold-f1".to_owned()
                } else {
                    format!("bench-c1-{seq_counter:05}")
                };
                let op_type = if probe { "update" } else { "create" };
                let body = changeset_body(
                    &format!("bench-c1-op-{seq_counter:05}-{}", uuid4_hex_prefix(6)?),
                    use_rev,
                    &format!("Bench c1 {op_type}"),
                    op_type,
                    &fid,
                    (
                        105.80 + (seq_counter % 100) as f64 * 0.001,
                        21.00 + (seq_counter % 100) as f64 * 0.001,
                    ),
                    (&format!("ED-{seq_counter}"), "HN-02", seq_counter as i64),
                );
                let started = Instant::now();
                let resp = client.post(&cs_url, body)?;
                latencies.push(started.elapsed().as_secs_f64() * 1000.0);
                bump(&mut status_counts, resp.status.to_string());
                if probe {
                    if resp.status != 409 {
                        errors += 1;
                    }
                } else if resp.status == 201 {
                    current_rev = rev_of(&resp)?;
                } else {
                    errors += 1;
                }
            }
        } else {
            while pool.len() < c {
                pool.push(base.fork());
            }
            let waves = (total / c).max(1);
            total = waves * c;
            for wave in 0..waves {
                let wave_rev = current_rev.clone();
                let seqs: Vec<usize> = (0..c)
                    .map(|_| {
                        seq_counter += 1;
                        seq_counter
                    })
                    .collect();
                let mut suffixes = Vec::new();
                for _ in 0..c {
                    suffixes.push(uuid4_hex_prefix(8)?);
                }
                let results: Vec<Result<(u16, f64, Option<String>), String>> =
                    std::thread::scope(|scope| {
                        let handles: Vec<_> = pool
                            .iter_mut()
                            .take(c)
                            .enumerate()
                            .map(|(slot, worker)| {
                                let (url, rev, seq, suffix) =
                                    (&cs_url, &wave_rev, seqs[slot], &suffixes[slot]);
                                scope.spawn(
                                    move || -> Result<(u16, f64, Option<String>), String> {
                                        let body = changeset_body(
                                            &format!("bench-c{c}-{wave}-{slot}-{suffix}"),
                                            rev,
                                            &format!("Contended wave {wave} slot {slot}"),
                                            "create",
                                            &format!("bench-c{c}-w{wave}-s{slot}-{seq}"),
                                            (
                                                105.81 + slot as f64 * 0.0002,
                                                21.01 + wave as f64 * 0.0002,
                                            ),
                                            (&format!("C{c}-{wave}-{slot}"), "HN-03", slot as i64),
                                        );
                                        let started = Instant::now();
                                        let resp = worker.post(url, body)?;
                                        let dt = started.elapsed().as_secs_f64() * 1000.0;
                                        let new_rev = if resp.status == 201 {
                                            Some(rev_of(&resp)?)
                                        } else {
                                            None
                                        };
                                        Ok((resp.status, dt, new_rev))
                                    },
                                )
                            })
                            .collect();
                        handles
                            .into_iter()
                            .map(|h| {
                                h.join()
                                    .unwrap_or_else(|_| Err("thread panicked".to_owned()))
                            })
                            .collect()
                    });
                let mut winners = 0;
                for result in results {
                    let (code, dt, new_rev) = result?;
                    latencies.push(dt);
                    bump(&mut status_counts, code.to_string());
                    if code == 201 && new_rev.is_some() {
                        winners += 1;
                        current_rev = new_rev.unwrap_or_default();
                    } else if code != 409 {
                        errors += 1;
                    }
                }
                if winners != 1 {
                    errors += 1;
                }
            }
        }
        warm.push((
            c.to_string(),
            summarize_latencies(
                &latencies, wall.elapsed().as_secs_f64(), total, errors, &status_counts,
                vec![(
                    "note",
                    J::s("201=committed, 409=expected optimistic-lock conflict (not counted as error)"),
                )],
            ),
        ));
    }
    Ok(J::obj(vec![("cold", cold), ("warm", J::Obj(warm))]))
}

fn run_geojson_export_benchmark(
    base: &Client,
    manifest: &J,
    concurrencies: &[usize],
    requests_per_level: usize,
) -> Result<J, String> {
    let org_id = jstr(manifest, &["org_a_id"])?;
    let proj_id = jstr(manifest, &["project_a_id"])?;
    let layer_id = jstr(manifest, &["layers", "epsg4326_1k", "layer_id"])?;
    let content = jstr(manifest, &["layers", "epsg4326_1k", "content_revision"])?;
    let schema = jstr(manifest, &["layers", "epsg4326_1k", "schema_revision"])?;
    let root = format!("/api/v1/organizations/{org_id}/projects/{proj_id}");
    let cycle = |client: &mut Client, _index: usize| -> Result<Resp, String> {
        let preview_body = compact(&J::obj(vec![
            ("layer_id", J::s(&layer_id)),
            ("content_revision", J::s(&content)),
            ("schema_revision", J::s(&schema)),
            ("output_format", J::s("geojson")),
            ("output_crs", J::i(4326)),
        ]));
        let preview = client.post(&format!("{root}/exports/preview"), preview_body)?;
        if preview.status != 200 {
            return Ok(preview);
        }
        let parsed = preview.json().map_err(|_| "JSONDecodeError".to_owned())?;
        let approved: Vec<J> = parsed
            .get("disclosures")
            .and_then(J::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter(|d| d.get("requires_approval").is_some_and(J::truthy))
                    .filter_map(|d| d.get("code").cloned())
                    .collect()
            })
            .unwrap_or_default();
        let fingerprint = parsed
            .get("preview_fingerprint")
            .cloned()
            .ok_or_else(|| "KeyError".to_owned())?;
        let confirm_body = compact(&J::obj(vec![
            ("operation_id", J::s(&uuid4()?)),
            ("layer_id", J::s(&layer_id)),
            ("content_revision", J::s(&content)),
            ("schema_revision", J::s(&schema)),
            ("output_format", J::s("geojson")),
            ("output_crs", J::i(4326)),
            ("approved_disclosures", J::Arr(approved)),
            ("preview_fingerprint", fingerprint),
        ]));
        let confirmed = client.post(&format!("{root}/exports/confirm"), confirm_body)?;
        if confirmed.status != 200 {
            return Ok(confirmed);
        }
        let artifact_id = confirmed
            .json()
            .map_err(|_| "JSONDecodeError".to_owned())?
            .get("artifact")
            .and_then(|artifact| artifact.get("id"))
            .and_then(J::as_str)
            .map(str::to_owned);
        match artifact_id {
            Some(id) => client.get(&format!("{root}/artifacts/{id}/download")),
            None => Ok(confirmed),
        }
    };
    let cold = run_load_step(base, 1, 2, &cycle, &[200]);
    let mut warm: Vec<(String, J)> = Vec::new();
    for &c in concurrencies {
        let count = c.max(requests_per_level.min(if c == 1 { 10 } else { 20 }));
        warm.push((c.to_string(), run_load_step(base, c, count, &cycle, &[200])));
    }
    Ok(J::obj(vec![("cold", cold), ("warm", J::Obj(warm))]))
}

struct Scenario<'a> {
    name: &'static str,
    description: &'static str,
    client: &'a Client,
    method_post: bool,
    path: String,
    body: Option<String>,
}

fn expect_fixture_json(response: Resp, expected: u16, operation: &str) -> Result<J, String> {
    if response.status != expected {
        return Err(format!(
            "{operation}: expected HTTP {expected}, got {}",
            response.status
        ));
    }
    response.json()
}

fn hvs_reprojection_scenario<'a>(
    client: &'a Client,
    project: &str,
) -> Result<(Scenario<'a>, J), String> {
    const KEY: &str = "reference_points_5899";
    let mut probe = client.fork();
    let registered = expect_fixture_json(
        probe.post(
            &format!("{project}/spatial/sources"),
            compact(&J::obj(vec![
                ("reference_key", J::s(KEY)),
                ("name", J::s("Benchmark canonical HVS 5899 controls")),
            ])),
        )?,
        201,
        "register canonical HVS source",
    )?;
    let layer = expect_fixture_json(
        probe.post(
            &format!("{project}/layers"),
            compact(&J::obj(vec![
                ("source_id", J::s(&jstr(&registered, &["resource_id"])?)),
                ("name", J::s("Benchmark canonical HVS controls")),
            ])),
        )?,
        201,
        "create canonical HVS layer",
    )?;
    let layer_url = format!("{project}/layers/{}", jstr(&layer, &["resource_id"])?);
    let metadata = expect_fixture_json(probe.get(&layer_url)?, 200, "read canonical HVS pins")?;
    let path = format!(
        "{layer_url}/features?content_revision={}&schema_revision={}&response_crs=4326&limit=100",
        jstr(&metadata, &["source", "content_revision"])?,
        jstr(&metadata, &["source", "schema_revision"])?
    );
    let response = expect_fixture_json(probe.get(&path)?, 200, "reproject canonical HVS controls")?;
    let items = jget(&response, &["items"])
        .as_array()
        .ok_or("HVS feature page has no items")?;
    let transformation = jget(&response, &["context", "transformation"]);
    if items.len() != 4
        || jnum(jget(transformation, &["source_code"])) != 5899.0
        || jnum(jget(transformation, &["target_code"])) != 4326.0
        || items
            .iter()
            .any(|item| jnum(jget(item, &["geometry", "coordinate_reference", "code"])) != 4326.0)
    {
        return Err(
            "canonical HVS read must return four transformed EPSG:4326 control points".to_owned(),
        );
    }
    let evidence = J::obj(vec![
        ("reference_key", J::s(KEY)),
        ("status_code", J::i(200)),
        ("feature_count", J::i(items.len() as i64)),
    ]);
    Ok((
        Scenario {
            name: "features_vn2000_hvs_5899_to_4326",
            description: "Pinned feature page reprojects four canonical HVS 5899 controls to WGS84",
            client,
            method_post: false,
            path,
            body: None,
        },
        evidence,
    ))
}

fn viewport_query(
    content: &str,
    schema: &str,
    bbox: (&str, &str, &str, &str),
    limit: usize,
) -> String {
    format!(
        "content_revision={content}&schema_revision={schema}&west={}&south={}&east={}&north={}&limit={limit}",
        bbox.0, bbox.1, bbox.2, bbox.3
    )
}

fn run_all_benchmarks(
    base_url: &str,
    manifest: &J,
    concurrencies: &[usize],
    requests_per_level: usize,
    cold_requests: usize,
    monitor: &Monitor,
) -> Result<J, String> {
    let org_a = jstr(manifest, &["org_a_id"])?;
    let proj_a = jstr(manifest, &["project_a_id"])?;
    let layers = jget(manifest, &["layers"]);
    let has = |key: &str| layers.get(key).is_some();
    let layer_field = |key: &str, field: &str| jstr(layers, &[key, field]);
    let client_a = Client::new(
        base_url,
        &jstr(manifest, &["session_a_token"])?,
        &jstr(manifest, &["csrf_a_token"])?,
    )?;
    let client_b = Client::new(
        base_url,
        &jstr(manifest, &["session_b_token"])?,
        &jstr(manifest, &["csrf_b_token"])?,
    )?;
    let project = format!("/api/v1/organizations/{org_a}/projects/{proj_a}");

    let mut probe = client_a.fork();
    let mut preflight: Vec<(String, J)> = Vec::new();
    let health = |path: &str, probe: &mut Client| -> Result<J, String> {
        Ok(J::i(probe.get(path)?.status as i64))
    };
    preflight.push((
        "health_routes".to_owned(),
        J::obj(vec![
            ("/api/v1/health", health("/api/v1/health", &mut probe)?),
            (
                "/api/v1/health/live",
                health("/api/v1/health/live", &mut probe)?,
            ),
            (
                "/api/v1/health/ready",
                health("/api/v1/health/ready", &mut probe)?,
            ),
        ]),
    ));
    let mut probe_b = client_b.fork();
    let cross = probe_b.get(&format!(
        "{project}/layers/{}",
        layer_field("epsg4326_1k", "layer_id")?
    ))?;
    preflight.push((
        "cross_tenant_isolation".to_owned(),
        J::obj(vec![
            ("status_code", J::i(cross.status as i64)),
            (
                "passed_fail_closed",
                J::Bool(matches!(cross.status, 403 | 404)),
            ),
        ]),
    ));
    if !matches!(cross.status, 403 | 404) {
        return Err(format!(
            "CRITICAL: Cross-tenant read returned {} instead of 403/404!",
            cross.status
        ));
    }
    if has("epsg4326_30k") {
        let query = viewport_query(
            &layer_field("epsg4326_30k", "content_revision")?,
            &layer_field("epsg4326_30k", "schema_revision")?,
            ("105.75", "20.9", "105.95", "21.1"),
            500,
        );
        let response = probe.get(&format!(
            "{project}/layers/{}/viewport?{query}",
            layer_field("epsg4326_30k", "layer_id")?
        ))?;
        let excerpt: String = response.text().chars().take(300).collect();
        preflight.push((
            "viewport_30k_probe".to_owned(),
            J::obj(vec![
                ("status_code", J::i(response.status as i64)),
                ("body_excerpt", J::s(&excerpt)),
            ]),
        ));
    }

    let get = |name, description, path: String| Scenario {
        name,
        description,
        client: &client_a,
        method_post: false,
        path,
        body: None,
    };
    let mut scenarios = vec![
        get(
            "health_live",
            "GET /api/v1/health/live (process liveness, no DB)",
            "/api/v1/health/live".into(),
        ),
        get(
            "health_ready",
            "GET /api/v1/health/ready (DB SELECT 1 readiness)",
            "/api/v1/health/ready".into(),
        ),
        get(
            "bootstrap_status",
            "GET /api/v1/bootstrap/status",
            "/api/v1/bootstrap/status".into(),
        ),
        get(
            "auth_me",
            "GET /api/v1/me (session verification + RLS actor bind)",
            "/api/v1/me".into(),
        ),
        get(
            "list_organizations",
            "GET /api/v1/me/organizations",
            "/api/v1/me/organizations".into(),
        ),
        get(
            "list_projects",
            "GET /api/v1/organizations/{org}/projects",
            format!("/api/v1/organizations/{org_a}/projects"),
        ),
        get(
            "list_layers",
            "GET .../projects/{proj}/layers (spatial catalog + capabilities)",
            format!("{project}/layers"),
        ),
        get(
            "get_layer_metadata",
            "GET .../layers/{layer_10k} (single layer detail + pins)",
            format!(
                "{project}/layers/{}",
                layer_field("epsg4326_10k", "layer_id")?
            ),
        ),
    ];
    if has("epsg4326_1k") {
        let query = viewport_query(
            &layer_field("epsg4326_1k", "content_revision")?,
            &layer_field("epsg4326_1k", "schema_revision")?,
            ("105.75", "20.92", "105.95", "21.08"),
            500,
        );
        scenarios.push(get(
            "viewport_bbox_1k_polygon",
            "GET .../layers/{1k_poly}/viewport (EPSG:4326 bounded bbox)",
            format!(
                "{project}/layers/{}/viewport?{query}",
                layer_field("epsg4326_1k", "layer_id")?
            ),
        ));
    }
    if has("epsg4326_10k") {
        let query = viewport_query(
            &layer_field("epsg4326_10k", "content_revision")?,
            &layer_field("epsg4326_10k", "schema_revision")?,
            ("105.75", "20.9", "105.95", "21.1"),
            500,
        );
        scenarios.push(get(
            "viewport_bbox_10k_point",
            "GET .../layers/{10k_pt}/viewport (EPSG:4326 bounded bbox)",
            format!(
                "{project}/layers/{}/viewport?{query}",
                layer_field("epsg4326_10k", "layer_id")?
            ),
        ));
    }
    if has("epsg4326_30k") {
        let layer = layer_field("epsg4326_30k", "layer_id")?;
        let polygon = J::obj(vec![
            ("type", J::s("Polygon")),
            (
                "coordinates",
                J::Arr(vec![J::Arr(
                    [
                        (105.75, 20.90),
                        (105.95, 20.90),
                        (105.95, 21.10),
                        (105.75, 21.10),
                        (105.75, 20.90),
                    ]
                    .iter()
                    .map(|(x, y)| J::Arr(vec![jfloat(*x), jfloat(*y)]))
                    .collect(),
                )]),
            ),
        ]);
        let body = compact(&J::obj(vec![
            (
                "spatial_filter",
                J::obj(vec![
                    ("predicate", J::s("intersects")),
                    ("geometry", polygon),
                    ("crs_code", J::i(4326)),
                ]),
            ),
            (
                "expected_content_revision",
                J::s(&layer_field("epsg4326_30k", "content_revision")?),
            ),
            (
                "expected_schema_revision",
                J::s(&layer_field("epsg4326_30k", "schema_revision")?),
            ),
            ("limit", J::i(200)),
            ("offset", J::i(0)),
        ]));
        scenarios.push(Scenario {
            name: "spatial_bbox_query_30k",
            description: "POST .../layers/{30k_pt}/query (ST_Intersects bbox over 30k points)",
            client: &client_a,
            method_post: true,
            path: format!("{project}/layers/{layer}/query"),
            body: Some(body),
        });
        scenarios.push(get(
            "features_page_30k",
            "GET .../layers/{30k_pt}/features?limit=100 (keyset page)",
            format!(
                "{project}/layers/{layer}/features?content_revision={}&schema_revision={}&limit=100",
                layer_field("epsg4326_30k", "content_revision")?,
                layer_field("epsg4326_30k", "schema_revision")?
            ),
        ));
    }
    if has("vn2000_5899_1k") {
        let synthetic = probe.get(&format!(
                "{project}/layers/{}/features?content_revision={}&schema_revision={}&response_crs=4326&limit=100",
                layer_field("vn2000_5899_1k", "layer_id")?,
                layer_field("vn2000_5899_1k", "content_revision")?,
                layer_field("vn2000_5899_1k", "schema_revision")?
        ))?;
        let code = jstr(&synthetic.json()?, &["code"])?;
        if synthetic.status != 422 || code != "TRANSFORMATION_OUT_OF_AREA" {
            return Err(format!(
                "synthetic VN-2000 reprojection expected 422 TRANSFORMATION_OUT_OF_AREA, got {} {code}",
                synthetic.status
            ));
        }
        preflight.push((
            "synthetic_vn2000_transform_probe".to_owned(),
            J::obj(vec![
                ("status_code", J::i(i64::from(synthetic.status))),
                ("code", J::s(&code)),
                (
                    "feature_count",
                    jget(layers, &["vn2000_5899_1k", "feature_count"]).clone(),
                ),
            ]),
        ));
        // The synthetic Alpha fixture already uses this reference key. Keep
        // it intact and materialize the canonical controls under Beta's own session.
        let controls_project = format!(
            "/api/v1/organizations/{}/projects/{}",
            jstr(manifest, &["org_b_id"])?,
            jstr(manifest, &["project_b_id"])?
        );
        let (scenario, evidence) = hvs_reprojection_scenario(&client_b, &controls_project)?;
        preflight.push(("hvs_vn2000_transform_probe".to_owned(), evidence));
        scenarios.push(scenario);
    }

    let mut results: Vec<(String, J)> = Vec::new();
    for scenario in &scenarios {
        println!("[bench] running scenario: {} ...", scenario.name);
        let call = |client: &mut Client, _index: usize| -> Result<Resp, String> {
            if scenario.method_post {
                client.post(&scenario.path, scenario.body.clone().unwrap_or_default())
            } else {
                client.get(&scenario.path)
            }
        };
        let cold = run_load_step(scenario.client, 1, cold_requests, &call, &[200]);
        let mut warm: Vec<(String, J)> = Vec::new();
        for &c in concurrencies {
            let requests = match scenario.name {
                "spatial_bbox_query_30k" => c.max(if c == 1 { 5 } else { c }),
                "viewport_bbox_10k_point" => c.max(if c == 1 { 10 } else { c }),
                _ => c.max(requests_per_level),
            };
            warm.push((
                c.to_string(),
                run_load_step(scenario.client, c, requests, &call, &[200]),
            ));
        }
        results.push((
            scenario.name.to_owned(),
            J::obj(vec![
                ("description", J::s(scenario.description)),
                ("cold", cold),
                ("warm", J::Obj(warm)),
                ("rss_after", monitor.snapshot()),
            ]),
        ));
    }

    println!("[bench] running scenario: feature_edit_and_conflict ...");
    let mut edit =
        run_edit_and_conflict_benchmark(&client_a, manifest, concurrencies, requests_per_level)?;
    if let J::Obj(entries) = &mut edit {
        entries.push((
            "description".to_owned(),
            J::s("POST .../sources/{src}/changesets (create/update + stale 409 conflict)"),
        ));
        entries.push(("rss_after".to_owned(), monitor.snapshot()));
    }
    results.push(("feature_edit_and_conflict".to_owned(), edit));

    println!("[bench] running scenario: geojson_export_1k ...");
    let mut export =
        run_geojson_export_benchmark(&client_a, manifest, concurrencies, requests_per_level)?;
    if let J::Obj(entries) = &mut export {
        entries.push((
            "description".to_owned(),
            J::s("POST /exports/preview + /exports/confirm (GeoJSON 4326) + /download on 1k polygons"),
        ));
        entries.push(("rss_after".to_owned(), monitor.snapshot()));
    }
    results.push(("geojson_export_1k".to_owned(), export));

    Ok(J::obj(vec![
        ("preflight", J::Obj(preflight)),
        ("scenarios", J::Obj(results)),
    ]))
}

// ------------------------------------------------------------------- report

fn render_markdown_report(report: &J) -> String {
    let env = jget(report, &["environment"]);
    let res = jget(report, &["process_resources"]);
    let pf = jget(report, &["benchmark", "preflight"]);
    let ds = jget(report, &["dataset"]);
    let scenarios = jget(report, &["benchmark", "scenarios"]);
    let e = |key: &str| jrepr(jget(env, &[key]));
    let r = |key: &str, unit| measurement_text(jget(res, &[key]), unit);
    let status = |key: &str| jrepr(jget(pf, &["health_routes", key]));
    let scales: Vec<String> = jget(ds, &["scales"])
        .as_array()
        .map(|items| items.iter().map(jrepr).collect())
        .unwrap_or_default();

    let mut lines: Vec<String> = vec![
        "# Spec 064 HTTP Benchmark Report".into(),
        String::new(),
        format!("- **Generated (UTC)**: `{}`", e("timestamp_utc")),
        format!("- **Target**: `{}` (`{}`)", e("target_label"), e("target_url")),
        format!("- **Benchmark Checkout**: `{}` (branch `{}`)", e("git_sha"), e("git_branch")),
        format!(
            "- **Host**: `{}` \u{2014} `{} vCPU` (`{}`), RAM `{}`, `{}`",
            e("hostname"), e("cpu_count"), e("cpu_model"),
            measurement_text(jget(env, &["mem_total_mib"]), " MiB"), e("os")
        ),
        format!("- **Python**: `{}`", e("python_version")),
        format!("- **PostgreSQL**: `{}`", e("postgres_version")),
        format!("- **PostGIS**: `{}`", e("postgis_version")),
        format!(
            "- **Dataset Seed**: `{}` | Scales: `{}` | Seed Time: `{} s`",
            jrepr(jget(ds, &["seed"])), scales.join(", "), jrepr(jget(ds, &["seed_duration_s"]))
        ),
        String::new(),
        "## Process Resource Footprint (Sampled Server Process)".into(),
        String::new(),
        "| Metric | Measured Value | Spec 064 Target (`SC-005`) |".into(),
        "|---|---:|---|".into(),
        format!("| Idle RSS (`VmRSS`) | `{}` | \u{2014} |", r("idle_rss_mib", " MiB")),
        format!("| End-of-Run RSS (`VmRSS`) | `{}` | \u{2014} |", r("end_rss_mib", " MiB")),
        format!(
            "| **Peak RSS (`VmHWM`)** | **`{}`** | `<= 1024 MiB` aggregate app RSS on 4 GiB host |",
            r("peak_rss_mib", " MiB")
        ),
        format!("| Server CPU Time (user+sys) | `{}` | \u{2014} |", r("cpu_seconds", " s")),
        String::new(),
        "## Pre-Flight & Contract Findings".into(),
        String::new(),
        format!(
            "- **Health Endpoints**: `/api/v1/health` -> `{}`, `/api/v1/health/live` -> `{}`, `/api/v1/health/ready` -> `{}`.",
            status("/api/v1/health"), status("/api/v1/health/live"), status("/api/v1/health/ready")
        ),
        format!(
            "- **Multi-Tenant RLS Negative Check**: Org Beta requesting Org Alpha layer -> HTTP `{}` (`passed_fail_closed={}`).",
            jrepr(jget(pf, &["cross_tenant_isolation", "status_code"])),
            jrepr(jget(pf, &["cross_tenant_isolation", "passed_fail_closed"]))
        ),
    ];
    if let Some(vp30) = pf.get("viewport_30k_probe") {
        lines.push(format!(
            "- **30k Viewport Probe (`GET .../layers/{{30k}}/viewport`)**: HTTP `{}` \u{2014} `{}`.",
            jrepr(jget(vp30, &["status_code"])), jrepr(jget(vp30, &["body_excerpt"]))
        ));
    }
    if let Some(probe) = pf.get("synthetic_vn2000_transform_probe") {
        lines.push(format!(
            "- **Synthetic VN-2000 policy check**: {} seeded rows, HTTP `{}`, error `{}`.",
            jrepr(jget(probe, &["feature_count"])),
            jrepr(jget(probe, &["status_code"])),
            jrepr(jget(probe, &["code"]))
        ));
    }
    if let Some(probe) = pf.get("hvs_vn2000_transform_probe") {
        lines.push(format!(
            "- **Canonical HVS reprojection**: {} control points from `{}`, HTTP `{}`.",
            jrepr(jget(probe, &["feature_count"])),
            jrepr(jget(probe, &["reference_key"])),
            jrepr(jget(probe, &["status_code"]))
        ));
    }
    lines.extend([
        "- **VN-2000 EPSG:3405 Fixture Note**: `1,000` synthetic `SRID=3405` points seeded in PostGIS `spatial.reference_features`; current DB `spatial.valid_extent()` constrains `validation_state='ready'` to `(4326, 3857, 4756, 5899)`, so live VN-2000 transform benchmarks exercise `EPSG:5899 -> 4326` while `EPSG:3405` awaits `T010` control-point activation.".to_owned(),
        String::new(),
        "## Seeded Synthetic GIS Dataset Inventory".into(),
        String::new(),
        "| Layer Key | CRS | Geometry | Feature Count | Validation State |".into(),
        "|---|---|---|---:|---|".into(),
    ]);
    for (key, info) in jget(ds, &["layers"])
        .as_object()
        .map(Vec::as_slice)
        .unwrap_or_default()
    {
        lines.push(format!(
            "| `{key}` | `EPSG:{}` | `{}` | `{}` | `{}` |",
            jrepr(jget(info, &["crs"])),
            jrepr(jget(info, &["geometry_family"])),
            commas(jnum(jget(info, &["feature_count"])) as i64),
            jrepr(jget(info, &["validation_state"])),
        ));
    }
    let scenario_list = scenarios.as_object().map(Vec::as_slice).unwrap_or_default();
    lines.extend([
        String::new(),
        "## Initial Sample Latency by Scenario".into(),
        "Database and OS caches are left in place.".into(),
        String::new(),
        "| Scenario | Reqs | p50 (ms) | p95 (ms) | p99 (ms) | Max (ms) | Error % |".into(),
        "|---|---:|---:|---:|---:|---:|---:|".into(),
    ]);
    for (name, data) in scenario_list {
        let c = jget(data, &["cold"]);
        let f = |key: &str| jnum(jget(c, &[key]));
        lines.push(format!(
            "| `{name}` | {} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2}% |",
            jrepr(jget(c, &["requests"])),
            f("p50_ms"),
            f("p95_ms"),
            f("p99_ms"),
            f("max_ms"),
            f("error_rate_pct")
        ));
    }
    lines.extend([
        String::new(),
        "## Warm Performance by Configured Concurrency".into(),
        String::new(),
        "| Scenario | Concurrency | Reqs | p50 (ms) | p95 (ms) | p99 (ms) | Throughput (req/s) | Error % | Peak RSS After (MiB) |".into(),
        "|---|---:|---:|---:|---:|---:|---:|---:|---:|".into(),
    ]);
    for (name, data) in scenario_list {
        let rss_peak = measurement_text(jget(data, &["rss_after", "peak_hwm_mib"]), "");
        for (conc, m) in jget(data, &["warm"])
            .as_object()
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            let f = |key: &str| jnum(jget(m, &[key]));
            lines.push(format!(
                "| `{name}` | {conc} | {} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2}% | {rss_peak} |",
                jrepr(jget(m, &["requests"])),
                f("p50_ms"),
                f("p95_ms"),
                f("p99_ms"),
                f("throughput_rps"),
                f("error_rate_pct")
            ));
        }
    }
    lines.extend([
        String::new(),
        "## Comparative Acceptance Targets for Rust Candidate (`T020` / `SC-003`)".into(),
        String::new(),
        "When running this exact harness with `--target-url <rust_api>` on the same host and database:".into(),
        "- **Viewport p95 at 20 concurrent clients**: Rust MUST achieve `<= 70%` of Python baseline (`viewport_bbox_1k_polygon`, `viewport_bbox_10k_point`, `spatial_bbox_query_30k`).".into(),
        "- **Feature API p95 at 20 concurrent clients**: Rust MUST achieve `<= 100%` of Python baseline on the same workloads, including `features_page_30k` and `feature_edit_and_conflict`. A comparison for `features_vn2000_hvs_5899_to_4326` requires a baseline using the same four controls.".into(),
        "- **Error Rate**: Rust MUST have `<=` Python baseline error rate (`0.00%`).".into(),
        "- **Memory**: Aggregate Rust app RSS `<= 1024 MiB` on isolated 4 GiB profile with zero swap growth.".into(),
        String::new(),
    ]);
    lines.join("\n")
}

// ------------------------------------------------------- isolated environment

async fn create_temp_bench_db(admin_pg_url: &str, db_name: &str) -> Result<String, String> {
    assert_safe_admin_url(admin_pg_url)?;
    assert_safe_bench_db(&format!("postgresql://127.0.0.1:54330/{db_name}"), 54330)?;
    let mut conn = connect(admin_pg_url).await?;
    // CREATE fails on collision; never drop a pre-existing database.
    exec(
        &mut conn,
        &format!("CREATE DATABASE \"{db_name}\" TEMPLATE template_postgis OWNER openvietgis"),
    )
    .await?;
    let _ = conn.close().await;
    Ok(with_path(admin_pg_url, db_name))
}

async fn drop_temp_bench_db(admin_pg_url: &str, db_name: &str) -> Result<(), String> {
    assert_safe_admin_url(admin_pg_url)?;
    assert_safe_bench_db(&format!("postgresql://127.0.0.1:54330/{db_name}"), 54330)?;
    let mut conn = connect(admin_pg_url).await?;
    exec(
        &mut conn,
        &format!("DROP DATABASE IF EXISTS \"{db_name}\" WITH (FORCE)"),
    )
    .await?;
    let _ = conn.close().await;
    Ok(())
}

/// `urlparse(url)._replace(path=...)` for a URL without query or fragment.
fn with_path(url: &str, db_name: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("postgresql", url));
    let authority = rest.split('/').next().unwrap_or(rest);
    format!("{scheme}://{authority}/{db_name}")
}

fn runtime_url_for(owner_url: &str) -> String {
    let (scheme, rest) = owner_url
        .split_once("://")
        .unwrap_or(("postgresql", owner_url));
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = authority.rsplit('@').next().unwrap_or(authority);
    format!("{scheme}://{DEFAULT_RUNTIME_USER}:{DEFAULT_RUNTIME_PASS}@{host}/{path}")
}

/// Native migration runner invocation; the single place that knows its argument shape.
/// Assumption: `ovg-migrate upgrade --target head --engine native --apply` reading the owner
/// URL from `OPENVIETGIS_MIGRATION_DATABASE_URL` (crates/ovg-storage/src/bin/ovg-migrate.rs).
fn run_migrations(root: &Path, owner_url: &str, runtime_url: &str) -> Result<(), String> {
    // Same rule as testdb::env_executable: an executable named by the environment must be
    // an absolute path (a relative one could point into untrusted PR content).
    let binary = match std::env::var("OVG_MIGRATE_BIN") {
        Ok(value) if !value.is_empty() => {
            if !Path::new(&value).is_absolute() {
                return Err("Refusing relative executable path in OVG_MIGRATE_BIN".to_owned());
            }
            PathBuf::from(value)
        }
        _ => root.join("target/debug/ovg-migrate"),
    };
    let status = Command::new(&binary)
        .args([
            "upgrade", "--target", "head", "--engine", "native", "--apply",
        ])
        .current_dir(root)
        .env("OPENVIETGIS_ENVIRONMENT", "test")
        .env("OPENVIETGIS_DATABASE_URL", owner_url)
        .env("OPENVIETGIS_MIGRATION_DATABASE_URL", owner_url)
        .env("OPENVIETGIS_RUNTIME_DATABASE_URL", runtime_url)
        .env(
            "OPENVIETGIS_APPLICATION_SESSION_SECRET",
            DEFAULT_SESSION_SECRET,
        )
        .env("OPENVIETGIS_CSRF_SECRET", DEFAULT_CSRF_SECRET)
        .env("OPENVIETGIS_BOOTSTRAP_SECRET", DEFAULT_BOOTSTRAP_SECRET)
        .status()
        .map_err(|error| format!("{}: {error}", binary.display()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "Command '{} upgrade' returned non-zero exit status {status}",
            binary.display()
        ))
    }
}

fn wait_for_ready(base_url: &str, timeout_s: f64) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs_f64(timeout_s);
    let mut last_err = String::new();
    while Instant::now() < deadline {
        let mut client = Client::new(base_url, "", "")?;
        client.timeout_s = 2;
        match client.get("/api/v1/health/ready") {
            Ok(resp) if resp.status == 200 => return Ok(()),
            Ok(resp) => {
                let excerpt: String = resp.text().chars().take(120).collect();
                last_err = format!("status={} body={excerpt}", resp.status);
            }
            Err(class) => last_err = class,
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Err(format!(
        "Server at {base_url} did not become ready within {timeout_s}s: {last_err}"
    ))
}

fn stop_server(child: &mut Child) {
    let pid_text = child.id().to_string();
    let _ = Command::new("kill")
        .args(["-TERM", pid_text.as_str()])
        .status();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
}

// -------------------------------------------------------------------- driver

struct Config {
    target_url: Option<String>,
    target_label: Option<String>,
    spawn: bool,
    port: u16,
    admin_pg_url: String,
    db_name: String,
    db_url: Option<String>,
    server_pid: Option<u32>,
    seed: i64,
    scales: Vec<String>,
    concurrencies: Vec<usize>,
    requests_per_level: usize,
    cold_requests: usize,
    skip_seed: bool,
    manifest_in: Option<String>,
    manifest_out: Option<String>,
    output_json: String,
    output_md: String,
}

#[derive(Default)]
struct Cleanup {
    server: Option<Child>,
    temp_dir: Option<PathBuf>,
    created_db: bool,
}

const USAGE: &str = "usage: ovg-ops bench-runner [--target-url URL] [--target-label LABEL] \
[--spawn-python-isolated] [--port PORT] [--admin-pg-url URL] [--db-name NAME] [--db-url URL] \
[--server-pid PID] [--seed SEED] [--scale TIERS] [--concurrencies LIST] [--requests-per-level N] \
[--cold-requests N] [--skip-seed] [--manifest-in FILE] [--manifest-out FILE] \
--output-json FILE --output-md FILE";

fn parse_config(rest: &[String]) -> Result<Config, String> {
    // `args::Args` exposes no flag lookup outside tests, so the boolean flags are peeled off here.
    let is_flag = |item: &String| {
        matches!(
            item.as_str(),
            "--spawn-python-isolated" | "--spawn-isolated" | "--skip-seed"
        )
    };
    let spawn = rest
        .iter()
        .any(|item| item == "--spawn-python-isolated" || item == "--spawn-isolated");
    let skip_seed = rest.iter().any(|item| item == "--skip-seed");
    let remaining: Vec<String> = rest.iter().filter(|item| !is_flag(item)).cloned().collect();
    let parsed = args::parse(
        &remaining,
        &[
            "target-url",
            "target-label",
            "port",
            "admin-pg-url",
            "db-name",
            "db-url",
            "server-pid",
            "seed",
            "scale",
            "concurrencies",
            "requests-per-level",
            "cold-requests",
            "manifest-in",
            "manifest-out",
            "output-json",
            "output-md",
        ],
        &[],
    )?;
    if let Some(extra) = parsed.positional.first() {
        return Err(format!("unrecognized arguments: {extra}"));
    }
    fn number<T: std::str::FromStr>(
        parsed: &args::Args,
        name: &str,
        default: T,
    ) -> Result<T, String> {
        match parsed.opt(name) {
            Some(text) => text
                .trim()
                .parse()
                .map_err(|_| format!("argument --{name}: invalid int value: '{text}'")),
            None => Ok(default),
        }
    }
    let output_json = parsed.req("output-json")?.to_owned();
    let output_md = parsed.req("output-md")?.to_owned();
    let list = |text: &str| -> Vec<String> {
        text.split(',')
            .map(|part| part.trim().to_owned())
            .filter(|part| !part.is_empty())
            .collect()
    };
    let concurrencies = list(parsed.opt("concurrencies").unwrap_or("1,10,20"))
        .iter()
        .map(|text| {
            text.parse::<usize>()
                .map_err(|_| format!("invalid literal for int(): '{text}'"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Config {
        target_url: parsed.opt("target-url").map(str::to_owned),
        target_label: parsed.opt("target-label").map(str::to_owned),
        spawn,
        port: number(&parsed, "port", 18899u16)?,
        admin_pg_url: parsed
            .opt("admin-pg-url")
            .unwrap_or(DEFAULT_ADMIN_PG_URL)
            .to_owned(),
        db_name: match parsed.opt("db-name") {
            Some(name) => name.to_owned(),
            None => format!("{DEFAULT_BENCH_DB_NAME}_{}", uuid4_hex_prefix(12)?),
        },
        db_url: parsed.opt("db-url").map(str::to_owned),
        server_pid: parsed
            .opt("server-pid")
            .map(|_| number(&parsed, "server-pid", 0u32))
            .transpose()?,
        seed: number(&parsed, "seed", 20_261_125i64)?,
        scales: list(parsed.opt("scale").unwrap_or("1k,10k,30k"))
            .iter()
            .map(|tier| tier.to_lowercase())
            .collect(),
        concurrencies,
        requests_per_level: number(&parsed, "requests-per-level", 60usize)?,
        cold_requests: number(&parsed, "cold-requests", 3usize)?,
        skip_seed,
        manifest_in: parsed.opt("manifest-in").map(str::to_owned),
        manifest_out: parsed.opt("manifest-out").map(str::to_owned),
        output_json,
        output_md,
    })
}

fn write_text(path: &str, text: &str) -> Result<(), String> {
    let path = Path::new(path);
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
    }
    fs::write(path, text).map_err(|error| format!("{}: {error}", path.display()))
}

fn spawn_native_server(
    root: &Path,
    port: u16,
    runtime_url: &str,
    owner_url: &str,
    artifacts: &Path,
    cleanup: &mut Cleanup,
) -> Result<u32, String> {
    let binary =
        std::env::var("OVG_API_BIN").unwrap_or_else(|_| "target/debug/openvietgis-api-rust".into());
    let binary = if Path::new(&binary).is_absolute() {
        PathBuf::from(binary)
    } else {
        root.join(binary)
    };
    let log = fs::File::create(artifacts.join("server.log")).map_err(|error| error.to_string())?;
    let log_err = log.try_clone().map_err(|error| error.to_string())?;
    let mut command = Command::new(&binary);
    command
        .current_dir(root)
        .env_clear()
        .envs(
            std::env::vars()
                .filter(|(key, _)| !key.starts_with("OVG_") && !key.starts_with("OPENVIETGIS_")),
        )
        .env("OPENVIETGIS_ENVIRONMENT", "test")
        .env("OPENVIETGIS_BIND_ADDR", format!("127.0.0.1:{port}"))
        .env("OPENVIETGIS_DATABASE_URL", runtime_url)
        .env("OPENVIETGIS_RUNTIME_DATABASE_URL", runtime_url)
        .env("OPENVIETGIS_MIGRATION_DATABASE_URL", owner_url)
        .env(
            "OPENVIETGIS_APPLICATION_SESSION_SECRET",
            DEFAULT_SESSION_SECRET,
        )
        .env("OPENVIETGIS_CSRF_SECRET", DEFAULT_CSRF_SECRET)
        .env("OPENVIETGIS_BOOTSTRAP_SECRET", DEFAULT_BOOTSTRAP_SECRET)
        .env("OPENVIETGIS_ARTIFACT_STORE_DIR", artifacts)
        .env("RUST_LOG", "warn")
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err));
    let child = command
        .spawn()
        .map_err(|error| format!("{}: {error}", binary.display()))?;
    let pid = child.id();
    cleanup.server = Some(child);
    Ok(pid)
}

fn execute(
    runtime: &tokio::runtime::Runtime,
    root: &Path,
    config: &Config,
    cleanup: &mut Cleanup,
) -> Result<(), String> {
    for tier in &config.scales {
        if scale_count(tier).is_none() {
            let mut allowed: Vec<&str> = SCALE_MAP.iter().map(|(name, _)| *name).collect();
            allowed.sort_unstable();
            return Err(format!(
                "Unsupported scale tier '{tier}'; allowed: {allowed:?}"
            ));
        }
    }
    if !config.spawn && config.target_url.is_none() {
        return Err("Provide either --spawn-python-isolated or --target-url".to_owned());
    }
    if config.spawn {
        assert_safe_admin_url(&config.admin_pg_url)?;
        assert_safe_http_target(&format!("http://127.0.0.1:{}", config.port))?;
    } else {
        assert_safe_http_target(config.target_url.as_deref().unwrap_or_default())?;
        let db_url = config
            .db_url
            .as_deref()
            .ok_or("--db-url is required to verify isolated benchmark database")?;
        assert_safe_bench_db(db_url, 54330)?;
    }
    if config.concurrencies.is_empty()
        || config.concurrencies.iter().any(|c| *c < 1)
        || config.concurrencies.iter().any(|c| *c > 64)
    {
        return Err("Concurrency must be between 1 and 64".to_owned());
    }
    if config.requests_per_level < 1 || config.cold_requests < 1 {
        return Err("Request counts must be positive".to_owned());
    }

    let mut owner_db_url = config.db_url.clone();
    let target_url;
    let server_pid;
    let manifest;
    if config.spawn {
        println!(
            "[setup] creating isolated temp database {} ...",
            config.db_name
        );
        let owner =
            runtime.block_on(create_temp_bench_db(&config.admin_pg_url, &config.db_name))?;
        cleanup.created_db = true;
        let runtime_url = runtime_url_for(&owner);
        println!("[setup] running native migrations (upgrade head) ...");
        run_migrations(root, &owner, &runtime_url)?;
        println!(
            "[setup] seeding deterministic GIS fixtures (scales={:?}, seed={}) ...",
            config.scales, config.seed
        );
        manifest = runtime.block_on(seed_benchmark_database(
            &owner,
            config.seed,
            &config.scales,
            DEFAULT_EDIT_FEATURES,
            DEFAULT_CSRF_SECRET,
        ))?;
        println!(
            "[setup] seeded in {}s",
            jrepr(jget(&manifest, &["seed_duration_s"]))
        );
        let artifacts =
            std::env::temp_dir().join(format!("ovg-bench-064-artifacts-{}", uuid4_hex_prefix(12)?));
        fs::create_dir_all(&artifacts).map_err(|error| error.to_string())?;
        cleanup.temp_dir = Some(artifacts.clone());
        target_url = format!("http://127.0.0.1:{}", config.port);
        println!("[setup] starting isolated native API on {target_url} ...");
        let pid =
            spawn_native_server(root, config.port, &runtime_url, &owner, &artifacts, cleanup)?;
        wait_for_ready(&target_url, 30.0)?;
        println!("[setup] isolated native API ready (pid={pid})");
        server_pid = Some(pid);
        owner_db_url = Some(owner);
    } else {
        target_url = config
            .target_url
            .clone()
            .unwrap_or_default()
            .trim_end_matches('/')
            .to_owned();
        server_pid = config.server_pid;
        if config.skip_seed {
            let path = config
                .manifest_in
                .as_deref()
                .ok_or("--manifest-in is required with --skip-seed")?;
            let text = fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))?;
            manifest = pyjson::parse(&text)?;
        } else {
            let owner = owner_db_url
                .as_deref()
                .ok_or("--db-url is required unless --skip-seed is set")?;
            let secret = std::env::var("OPENVIETGIS_CSRF_SECRET")
                .unwrap_or_else(|_| DEFAULT_CSRF_SECRET.to_owned());
            manifest = runtime.block_on(seed_benchmark_database(
                owner,
                config.seed,
                &config.scales,
                DEFAULT_EDIT_FEATURES,
                &secret,
            ))?;
        }
    }

    if let Some(path) = &config.manifest_out {
        write_text(path, &format!("{}\n", pyjson::dumps(&manifest)))?;
    }

    let monitor = Monitor::start(server_pid);
    let bench = run_all_benchmarks(
        &target_url,
        &manifest,
        &config.concurrencies,
        config.requests_per_level,
        config.cold_requests,
        &monitor,
    );
    let process_resources = monitor.stop();
    let bench = bench?;

    let metadata_db = owner_db_url.as_deref().unwrap_or(&config.admin_pg_url);
    let label = config.target_label.as_deref().unwrap_or(if config.spawn {
        "rust-native-isolated"
    } else {
        "external-candidate"
    });
    let environment = runtime.block_on(collect_environment_metadata(
        root,
        metadata_db,
        &target_url,
        label,
    ));
    let dataset = match &manifest {
        J::Obj(entries) => J::Obj(
            entries
                .iter()
                .filter(|(k, _)| !k.ends_with("_token"))
                .cloned()
                .collect(),
        ),
        other => other.clone(),
    };
    let report = J::obj(vec![
        ("schema_version", J::s("spec064-benchmark-v1")),
        ("environment", environment),
        (
            "parameters",
            J::obj(vec![
                ("seed", J::i(config.seed)),
                (
                    "scales",
                    J::Arr(config.scales.iter().map(|s| J::s(s)).collect()),
                ),
                (
                    "concurrencies",
                    J::Arr(
                        config
                            .concurrencies
                            .iter()
                            .map(|c| J::i(*c as i64))
                            .collect(),
                    ),
                ),
                ("requests_per_level", J::i(config.requests_per_level as i64)),
                ("cold_requests", J::i(config.cold_requests as i64)),
            ]),
        ),
        ("dataset", dataset),
        ("process_resources", process_resources.clone()),
        ("benchmark", bench),
    ]);
    write_text(
        &config.output_json,
        &format!("{}\n", pyjson::dumps(&report)),
    )?;
    write_text(
        &config.output_md,
        &format!("{}\n", render_markdown_report(&report)),
    )?;
    println!(
        "[done] wrote {} and {}",
        config.output_json, config.output_md
    );
    println!(
        "[summary] peak_rss={} cpu={}",
        measurement_text(jget(&process_resources, &["peak_rss_mib"]), " MiB"),
        measurement_text(jget(&process_resources, &["cpu_seconds"]), " s")
    );
    Ok(())
}

pub fn run(rest: &[String]) -> i32 {
    let config = match parse_config(rest) {
        Ok(config) => config,
        Err(message) => {
            eprintln!("{USAGE}\novg-ops bench-runner: error: {message}");
            return 2;
        }
    };
    let root = match repo_root(None) {
        Ok(root) => root,
        Err(message) => {
            eprintln!("{message}");
            return 1;
        }
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("tokio runtime: {error}");
            return 1;
        }
    };
    let mut cleanup = Cleanup::default();
    let result = execute(&runtime, &root, &config, &mut cleanup);
    if let Some(mut child) = cleanup.server.take() {
        println!("[cleanup] stopping isolated native API ...");
        stop_server(&mut child);
    }
    if let Some(dir) = cleanup.temp_dir.take().filter(|dir| dir.is_dir()) {
        let _ = fs::remove_dir_all(dir);
    }
    if cleanup.created_db {
        println!("[cleanup] dropping temp database {} ...", config.db_name);
        match runtime.block_on(drop_temp_bench_db(&config.admin_pg_url, &config.db_name)) {
            Ok(()) => println!("[cleanup] temp database dropped cleanly."),
            Err(error) => eprintln!("[cleanup] WARNING: failed to drop temp DB: {error}"),
        }
    }
    match result {
        Ok(()) => 0,
        Err(message) => {
            eprintln!("{message}");
            1
        }
    }
}

#[cfg(test)]
mod native_fixture;

#[cfg(test)]
mod spec064_collaboration;

#[cfg(test)]
mod spec070_navigation;

#[cfg(test)]
mod tilesets_http;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_process_observations_are_not_zero_measurements() {
        let monitor = Monitor::start(None);
        let snapshot = monitor.snapshot();
        for key in ["current_rss_mib", "peak_hwm_mib"] {
            assert!(matches!(snapshot.get(key), Some(J::Null)), "{key}");
        }
        let result = monitor.stop();
        for key in ["idle_rss_mib", "end_rss_mib", "peak_rss_mib", "cpu_seconds"] {
            assert!(matches!(result.get(key), Some(J::Null)), "{key}");
        }
    }

    #[test]
    fn report_uses_observed_target_and_configured_profiles() {
        let report = J::obj(vec![
            (
                "environment",
                J::obj(vec![("target_label", J::s("rust-debug"))]),
            ),
            ("process_resources", Monitor::start(None).stop()),
            (
                "benchmark",
                J::obj(vec![(
                    "scenarios",
                    J::obj(vec![(
                        "sample",
                        J::obj(vec![("warm", J::obj(vec![("20", J::Null)]))]),
                    )]),
                )]),
            ),
        ]);
        let markdown = render_markdown_report(&report);
        assert!(markdown.starts_with("# Spec 064 HTTP Benchmark Report"));
        assert!(markdown.contains("`rust-debug`"));
        assert!(!markdown.contains("Uvicorn"));
        assert!(!markdown.contains("not mounted"));
        assert!(!markdown.contains("Across Concurrency 1, 10, and 20"));
        assert!(markdown.contains("| `sample` | 20 |"));
        assert!(markdown
            .lines()
            .any(|line| { line.contains("| `sample` | 20 |") && line.ends_with("Unavailable |") }));
    }

    #[test]
    fn benchmark_guards_match_the_python_safety_test() {
        assert!(assert_safe_admin_url("postgresql://localhost:54330/postgres").is_ok());
        assert!(
            assert_safe_bench_db("postgresql://localhost:54330/openvietgis_bench_064", 54330)
                .is_ok()
        );
        assert!(assert_safe_http_target("http://127.0.0.1:18900").is_ok());
        assert!(assert_safe_admin_url("postgresql://localhost:54340/postgres").is_err());
        assert!(assert_safe_admin_url("postgresql://localhost:54330/postgres?host=evil").is_err());
        assert!(
            assert_safe_bench_db("postgresql://localhost:54330/openvietgis_test", 54330).is_err()
        );
        assert!(
            assert_safe_bench_db("postgresql://localhost:54330/openvietgis_bench_x%22", 54330)
                .is_err()
        );
        assert!(assert_safe_http_target("https://openvietgis.cloud").is_err());
        assert!(assert_safe_http_target("http://127.0.0.1:8019").is_err());
        assert!(assert_safe_http_target("http://user@127.0.0.1:18900").is_err());
        assert!(assert_safe_http_target("http://[::1]:18900/").is_ok());
    }

    #[test]
    fn mersenne_twister_matches_cpython_random() {
        assert_eq!(Mt::new(0).random(), 0.8444218515250481);
        assert_eq!(Mt::new(42).random(), 0.6394267984578837);
    }

    #[test]
    fn uuid5_matches_cpython() {
        let dns = [
            0x6b, 0xa7, 0xb8, 0x10, 0x9d, 0xad, 0x11, 0xd1, 0x80, 0xb4, 0x00, 0xc0, 0x4f, 0xd4,
            0x30, 0xc8,
        ];
        assert_eq!(
            uuid5(&dns, "python.org"),
            "886313e1-3b8a-5372-9b90-0c9aee199e5d"
        );
    }

    #[test]
    fn rounding_and_float_text_follow_python() {
        assert_eq!(round_to(105.6501234567, 6), 105.650123);
        assert_eq!(pyf(105.0), "105.0");
        assert_eq!(pyf(20.85), "20.85");
        assert_eq!(commas(1_000_000), "1,000,000");
        assert_eq!(commas(100), "100");
    }

    #[test]
    fn csrf_token_is_urlsafe_hmac_without_padding() {
        let (token, digest, csrf) =
            make_session_and_csrf("00000000-0000-0000-0000-000000000001", "k").unwrap();
        assert!(token.starts_with("ovgs_00000000000000000000000000000001.s_"));
        assert_eq!(digest.len(), 32);
        assert_eq!(csrf.len(), 43);
        assert!(!csrf.contains('=') && !csrf.contains('+') && !csrf.contains('/'));
    }

    #[test]
    fn schema_digest_is_stable_and_family_sensitive() {
        assert_eq!(schema_revision("Point").len(), 64);
        assert_ne!(schema_revision("Point"), schema_revision("Polygon"));
    }

    #[test]
    fn deterministic_rows_repeat_for_a_seed() {
        let first: Vec<FeatureRow> = gen_4326_points(20261125, 50, 50, "ed".into())
            .take(3)
            .collect();
        let second: Vec<FeatureRow> = gen_4326_points(20261125, 50, 50, "ed".into())
            .take(3)
            .collect();
        assert_eq!(first, second);
        assert_eq!(first[0].0, "ed-0000001");
        assert!(first[0].2.starts_with("SRID=4326;POINT("));
    }

    #[test]
    fn config_requires_outputs_and_a_target() {
        let argv = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(parse_config(&argv(&[])).is_err());
        let config = parse_config(&argv(&[
            "--output-json",
            "a",
            "--output-md",
            "b",
            "--scale",
            "1K, 10k",
        ]))
        .unwrap();
        assert_eq!(config.scales, vec!["1k", "10k"]);
        assert_eq!(config.concurrencies, vec![1, 10, 20]);
    }
}
