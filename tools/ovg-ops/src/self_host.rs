//! Native `tools/check_self_host_fixture.py`: read-only HTTPS smoke for an isolated,
//! unaccepted self-host Compose fixture. No credentials, writes, redirects, proxies or
//! public-network targets; it checks packaging and dependency behaviour only and cannot
//! confer release acceptance.
//!
//! TLS trusts only the `--ca-cert` bundle (like `ssl.create_default_context(cafile=...)`),
//! never the bundled Mozilla roots or the OS store.
//!
//! UNVERIFIED: not compiled or run.

use crate::args;
use ovg_pyjson::J;
use regex::Regex;
use std::fs;
use std::time::Duration;

pub struct Resp {
    pub status: u16,
    /// Lower-cased header names.
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Resp {
    fn header(&self, name: &str) -> &str {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map_or("", |(_, value)| value.as_str())
    }
}

pub trait Http {
    fn request(&self, method: &str, path: &str, headers: &[(&str, &str)]) -> Result<Resp, String>;
}

const NOT_ISOLATED: &str = "Expected an explicit loopback HTTPS fixture origin with port";

/// Same acceptance rules as the Python `check_origin` (`urlsplit` based).
pub fn check_origin(origin: &str) -> Result<String, String> {
    let fail = || Err(NOT_ISOLATED.to_owned());
    let Some((scheme, rest)) = origin.split_once("://") else {
        return fail();
    };
    if !scheme.eq_ignore_ascii_case("https") {
        return fail();
    }
    let (rest, fragment) = rest.split_once('#').map_or((rest, ""), |(a, b)| (a, b));
    let (rest, query) = rest.split_once('?').map_or((rest, ""), |(a, b)| (a, b));
    let (netloc, path) = rest.find('/').map_or((rest, ""), |at| rest.split_at(at));
    if !query.is_empty() || !fragment.is_empty() || !(path.is_empty() || path == "/") {
        return fail();
    }
    if netloc.contains('@') {
        return fail();
    }
    let (host, port) = if let Some(inner) = netloc.strip_prefix('[') {
        let Some((host, tail)) = inner.split_once(']') else {
            return fail();
        };
        (host, tail.strip_prefix(':').unwrap_or(""))
    } else {
        netloc.split_once(':').unwrap_or((netloc, ""))
    };
    let port_ok = port.parse::<u32>().is_ok_and(|p| p <= 65535);
    let host = host.to_ascii_lowercase();
    if !matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1") || !port_ok {
        return fail();
    }
    Ok(origin.trim_end_matches('/').to_owned())
}

pub fn check(client: &dyn Http, origin: &str) -> Result<(), String> {
    let get = |path: &str, expected: u16| -> Result<Resp, String> {
        let response = client.request("GET", path, &[])?;
        if response.status != expected {
            return Err(format!(
                "{path}: expected {expected}, got {}",
                response.status
            ));
        }
        Ok(response)
    };
    let entry_re =
        Regex::new(r#"src="(/assets/index-[A-Za-z0-9_-]+\.js)""#).map_err(|e| e.to_string())?;
    let worker_re = Regex::new(r"(/assets/maplibre-gl-worker-[A-Za-z0-9_-]+\.mjs)")
        .map_err(|e| e.to_string())?;

    for page in ["/", "/app", "/rewrite/?live=1"] {
        let html = get(page, 200)?.body;
        if !html.contains("OpenVietGIS") || !entry_re.is_match(&html) {
            return Err(format!("{page}: missing Studio entry bundle"));
        }
    }
    let index = get("/", 200)?;
    let Some(entry) = entry_re.captures(&index.body) else {
        return Err("Studio bundle missing".to_owned());
    };
    let bundle = get(&entry[1], 200)?;
    if !bundle.header("content-type").contains("javascript") {
        return Err("Studio bundle is not JavaScript".to_owned());
    }
    let Some(worker) = worker_re.captures(&bundle.body) else {
        return Err("MapLibre module worker missing from the Studio bundle".to_owned());
    };
    if !get(&worker[1], 200)?
        .header("content-type")
        .contains("javascript")
    {
        return Err("MapLibre module worker must be served as JavaScript".to_owned());
    }
    if !get("/brand/ovg-mark.png", 200)?
        .header("content-type")
        .starts_with("image/")
    {
        return Err("Studio branding asset missing or invalid".to_owned());
    }
    get("/assets/nonexistent-release-fixture.js", 404)?;
    get("/brand/nonexistent-release-fixture.png", 404)?;
    get("/api/v1/me", 401)?;

    let ready = ovg_pyjson::parse(&get("/api/v1/ops/health/ready", 200)?.body)?;
    if ready.get("status").and_then(J::as_str) != Some("ready")
        || ready.get("scope").and_then(J::as_str) != Some("dependency_probe_only")
        || ready.get("production_ready") != Some(&J::Bool(false))
    {
        return Err("Unexpected dependency or release-reporting state".to_owned());
    }
    let releases = ovg_pyjson::parse(&get("/api/v1/ops/release-capabilities", 200)?.body)?;
    if releases.get("total_releases").and_then(J::as_i64) != Some(15)
        || releases.get("accepted_release_count").and_then(J::as_i64) != Some(0)
        || releases.get("production_ready") != Some(&J::Bool(false))
    {
        return Err("Unaccepted fixture must not advertise certified releases".to_owned());
    }
    for (test_origin, expected) in [(origin, 200u16), ("https://foreign.invalid", 400)] {
        let response = client.request(
            "OPTIONS",
            "/api/v1/me",
            &[
                ("Origin", test_origin),
                ("Access-Control-Request-Method", "POST"),
            ],
        )?;
        if response.status != expected {
            return Err("Unexpected CORS status".to_owned());
        }
        let allow = response.header("access-control-allow-origin");
        if expected == 200 && allow != origin {
            return Err("Configured origin not permitted".to_owned());
        }
        if expected == 400 && !allow.is_empty() {
            return Err("Foreign origin unexpectedly permitted".to_owned());
        }
    }
    Ok(())
}

struct Live {
    runtime: tokio::runtime::Runtime,
    client: reqwest::Client,
    base: String,
}

impl Http for Live {
    fn request(&self, method: &str, path: &str, headers: &[(&str, &str)]) -> Result<Resp, String> {
        let method = reqwest::Method::from_bytes(method.as_bytes()).map_err(|e| e.to_string())?;
        let mut request = self.client.request(method, format!("{}{path}", self.base));
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        self.runtime.block_on(async {
            let response = request.send().await.map_err(|e| e.to_string())?;
            let status = response.status().as_u16();
            let headers = response
                .headers()
                .iter()
                .map(|(k, v)| {
                    (
                        k.as_str().to_ascii_lowercase(),
                        String::from_utf8_lossy(v.as_bytes()).into_owned(),
                    )
                })
                .collect();
            let body = response.text().await.map_err(|e| e.to_string())?;
            Ok(Resp {
                status,
                headers,
                body,
            })
        })
    }
}

fn live_client(origin: &str, ca_path: &str) -> Result<Live, String> {
    let pem = fs::read(ca_path).map_err(|e| format!("{ca_path}: {e}"))?;
    let certificate = reqwest::Certificate::from_pem(&pem).map_err(|e| e.to_string())?;
    let client = reqwest::Client::builder()
        .tls_built_in_root_certs(false)
        .add_root_certificate(certificate)
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    Ok(Live {
        runtime,
        client,
        base: origin.to_owned(),
    })
}

pub fn run(rest: &[String]) -> i32 {
    let parsed = match args::parse(rest, &["origin", "ca-cert"], &[]) {
        Ok(parsed) => parsed,
        Err(message) => {
            eprintln!("usage: ovg-ops check-self-host-fixture --origin ORIGIN --ca-cert PATH\nerror: {message}");
            return 2;
        }
    };
    let (Ok(origin), Ok(ca)) = (parsed.req("origin"), parsed.req("ca-cert")) else {
        eprintln!("usage: ovg-ops check-self-host-fixture --origin ORIGIN --ca-cert PATH\nerror: the following arguments are required: --origin, --ca-cert");
        return 2;
    };
    let outcome = check_origin(origin)
        .and_then(|origin| live_client(&origin, ca).map(|client| (origin, client)))
        .and_then(|(origin, client)| check(&client, &origin));
    match outcome {
        Ok(()) => {
            println!("Self-host fixture HTTPS, Studio assets/worker, CORS, readiness and release truth: PASS");
            0
        }
        Err(message) => {
            eprintln!("{message}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_nonisolated_targets() {
        for origin in [
            "http://localhost:8000",
            "https://public.example:443",
            "https://localhost",
            "https://user:password@localhost:8000",
            "https://localhost:8000/path",
            "https://localhost:8000?query=1",
        ] {
            assert_eq!(check_origin(origin).unwrap_err(), NOT_ISOLATED, "{origin}");
        }
    }

    #[test]
    fn normalizes_loopback() {
        assert_eq!(
            check_origin("https://localhost:8000/").unwrap(),
            "https://localhost:8000"
        );
        assert!(check_origin("https://[::1]:8443").is_ok());
    }

    struct Mock;

    impl Http for Mock {
        fn request(
            &self,
            _method: &str,
            path: &str,
            _headers: &[(&str, &str)],
        ) -> Result<Resp, String> {
            let (content_type, body) = match path {
                "/assets/index-fixture.js" => (
                    "application/javascript",
                    r#"const worker="/assets/maplibre-gl-worker-fixture.mjs";"#,
                ),
                "/assets/maplibre-gl-worker-fixture.mjs" => ("application/octet-stream", ""),
                _ => (
                    "text/html",
                    r#"OpenVietGIS<script src="/assets/index-fixture.js"></script>"#,
                ),
            };
            Ok(Resp {
                status: 200,
                headers: vec![("content-type".to_owned(), content_type.to_owned())],
                body: body.to_owned(),
            })
        }
    }

    #[test]
    fn smoke_rejects_octet_stream_module_worker() {
        let error = check(&Mock, "https://localhost:8000").unwrap_err();
        assert!(
            error.contains("worker must be served as JavaScript"),
            "{error}"
        );
    }
}
