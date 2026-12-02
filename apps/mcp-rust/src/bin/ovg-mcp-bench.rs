//! Native measuring worker, replacement for `tools/benchmark/rust-platform/e16_mcp.py`
//! (archived ref backup/085-before-python-retirement-20261202). Same command line, scenario names,
//! concurrency levels, percentile math and JSON schema as the Python script:
//!   ovg-mcp-bench --worker SOURCE --count N      one worker run, prints one JSON line
//!   ovg-mcp-bench --baseline B --candidate C [--count N]
//!                                                 3 worker runs per label, prints
//!                                                 {"baseline":[..3],"candidate":[..3]} (pretty JSON)
//! SOURCE/B/C are accepted for CLI compatibility and passed through; the native worker always measures
//! this binary's own library code (there is no source tree to import). Scenarios: `signed_token`
//! (OAuth access-token validation, synthetic ES256 fixture key, same claim rules as the HTTP server),
//! `request_json` (strict bounded JSON body parse), `relay_lifecycle` (pair, submit, poll, ack, result), each at
//! concurrency 1 and 4; OVG_BENCH_REGISTRY=1 adds `registry_tool_call` (typed tool validation).
//! No network, credentials or live GIS session. UNVERIFIED: not compiled or run.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine as _};
use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation};
use openvietgis_mcp_rust::{relay::Relay, strict, tools::Registry};
use serde_json::{json, Value};
use std::{
    sync::{atomic::{AtomicUsize, Ordering}, Mutex},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

type Res<T> = Result<T, Box<dyn std::error::Error>>;
const ISSUER: &str = "https://openvietgis.cloud/realms/openvietgis";
const RESOURCE: &str = "https://openvietgis.cloud/mcp";
// Synthetic P-256 fixture (same as the unit tests); never a deployed key.
const FIXTURE_PKCS8: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgrGLPM6NqREu0NwxB0WOpeBv5nY_lBEIcFzzmILeREhahRANCAARCxKOk1-YmMLOye51mxqc_Xkp0jbRLrW6flNuUpWOgfti9RBOujbwAaS_fCWJROxaAXk8NFIw-seqfPdt9uK4Z";
const FIXTURE_X: &str = "QsSjpNfmJjCzsnudZsanP15KdI20S61un5TblKVjoH4";
const FIXTURE_Y: &str = "2L1EE66NvABpL98JYlE7FoBeTw0UjD6x6p892324rhk";

fn percentile(samples: &[f64], p: usize) -> f64 {
    let mut s = samples.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let index = ((s.len() * p + 99) / 100).saturating_sub(1);
    (s[index] * 1000.0).round() / 1000.0
}

/// `count` timed samples spread over `concurrency` threads; result slot `i` is sample `i` (like pool.map).
fn measure(count: usize, concurrency: usize, op: &(dyn Fn() -> bool + Sync)) -> Vec<(f64, bool)> {
    let results = Mutex::new(vec![(0.0, true); count]);
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..concurrency {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                if i >= count { break; }
                let started = Instant::now();
                let ok = op();
                let ms = started.elapsed().as_nanos() as f64 / 1e6;
                if let Ok(mut r) = results.lock() { r[i] = (ms, !ok); }
            });
        }
    });
    results.into_inner().unwrap_or_default()
}

fn peak_rss_kib() -> u64 {
    // Linux VmHWM; other platforms report 0 (the Python script used getrusage ru_maxrss, also Linux-oriented).
    std::fs::read_to_string("/proc/self/status").ok()
        .and_then(|s| s.lines().find(|l| l.starts_with("VmHWM:")).and_then(|l| l.split_whitespace().nth(1)?.parse().ok()))
        .unwrap_or(0)
}

fn now_secs() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) }

fn worker(count: usize) -> Res<Value> {
    let started = Instant::now();
    let der = B64.decode(FIXTURE_PKCS8)?;
    let t = now_secs();
    let mut header = Header::new(Algorithm::ES256);
    header.kid = Some("bench-key".into());
    header.typ = Some("JWT".into());
    let token = encode(&header, &json!({"iss":ISSUER,"sub":"alice","aud":RESOURCE,"azp":"openvietgis-mcp-claude","scope":"openid gis:live","typ":"Bearer","iat":t,"exp":t+900}), &EncodingKey::from_ec_der(&der))?;
    let decoding = DecodingKey::from_ec_components(FIXTURE_X, FIXTURE_Y)?;
    let mut validation = Validation::new(Algorithm::ES256);
    validation.set_audience(&[RESOURCE]);
    validation.set_issuer(&[ISSUER]);
    validation.set_required_spec_claims(&["exp", "iat", "iss", "aud", "sub"]);
    validation.leeway = 0;
    let auth = || decode::<Value>(&token, &decoding, &validation).is_ok_and(|c| {
        c.claims["sub"] == "alice" && c.claims["scope"].as_str().is_some_and(|s| s.split_whitespace().any(|x| x == "gis:live"))
    });
    let body = br#"{"longitude":106.6,"latitude":10.6,"zoom":15}"#;
    let request = || strict::object(body).is_ok_and(|v| v["zoom"] == 15);
    let cycle = || {
        let mut relay = Relay::default();
        let Ok(s) = relay.create(0) else { return false };
        let (sid, browser, ai) = (s["session_id"].as_str().unwrap_or(""), s["browser_token"].as_str().unwrap_or(""), s["ai_token"].as_str().unwrap_or(""));
        let nav = json!({"longitude":106.6,"latitude":10.6,"zoom":15});
        let Ok(c) = relay.submit(sid, ai, "map_navigate", &nav, 1) else { return false };
        let cid = c["command_id"].as_str().unwrap_or("").to_string();
        relay.poll(sid, browser, 2).is_ok_and(|p| p["command"]["id"] == cid.as_str())
            && relay.ack(sid, browser, &cid, Some(true), &Value::Null, 3).is_ok()
            && relay.result(sid, ai, &cid, 4).is_ok_and(|r| r == json!({"state":"done","result":null}))
    };
    let registry = Registry::new();
    let registry_call = || registry.call("gis_live_navigate", &json!({"longitude":106.6,"latitude":10.6,"zoom":15})).is_ok();
    assert!(auth() && request() && cycle(), "scenario self-check failed");
    let cold_ms = started.elapsed().as_nanos() as f64 / 1e6;
    let mut scenarios: Vec<(&str, &(dyn Fn() -> bool + Sync))> = vec![("signed_token", &auth as &(dyn Fn() -> bool + Sync)), ("request_json", &request), ("relay_lifecycle", &cycle)];
    if std::env::var("OVG_BENCH_REGISTRY").as_deref() == Ok("1") { scenarios.push(("registry_tool_call", &registry_call as &(dyn Fn() -> bool + Sync))); }
    let mut rows = Vec::new();
    for (name, op) in scenarios {
        for concurrency in [1usize, 4] {
            let results = measure(count, concurrency, op);
            let samples: Vec<f64> = results.iter().map(|r| r.0).collect();
            rows.push(json!({
                "operation": name, "concurrency": concurrency, "samples": count,
                "p50_ms": percentile(&samples, 50), "p95_ms": percentile(&samples, 95), "p99_ms": percentile(&samples, 99),
                "errors": results.iter().filter(|r| r.1).count(),
                "raw_ms": samples.iter().map(|t| (t * 1e6).round() / 1e6).collect::<Vec<_>>(),
            }));
        }
    }
    Ok(json!({"cold_import_and_first_operations_ms": (cold_ms * 1000.0).round() / 1000.0, "peak_rss_kib": peak_rss_kib(), "measurements": rows}))
}

fn main() -> Res<()> {
    let (mut worker_source, mut baseline, mut candidate, mut count) = (None, None, None, 100usize);
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--worker" => worker_source = Some(value),
            "--baseline" => baseline = Some(value),
            "--candidate" => candidate = Some(value),
            "--count" => count = value.parse().map_err(|_| "--count must be a positive integer")?,
            _ => return Err(format!("unknown option {flag}").into()),
        }
    }
    if count == 0 { return Err("--count must be a positive integer".into()); }
    if worker_source.is_some() {
        println!("{}", worker(count)?);
        return Ok(());
    }
    let exe = std::env::current_exe()?;
    let mut result = serde_json::Map::new();
    for (label, source) in [("baseline", baseline), ("candidate", candidate)] {
        let source = source.ok_or_else(|| format!("--{label} is required"))?;
        let mut runs = Vec::new();
        let count_arg = count.to_string();
        for _ in 0..3 {
            let out = std::process::Command::new(&exe).args(["--worker", source.as_str(), "--count", count_arg.as_str()]).output()?;
            if !out.status.success() { return Err(format!("worker for {label} failed").into()); }
            runs.push(serde_json::from_slice::<Value>(&out.stdout)?);
        }
        result.insert(label.into(), Value::Array(runs));
    }
    println!("{}", serde_json::to_string_pretty(&Value::Object(result))?);
    Ok(())
}
