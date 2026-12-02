//! Native `infra/navigation/smoke.py`: provider-only smoke against private loopback
//! search/reverse and routing endpoints. No production traffic; plain HTTP to 127.0.0.1
//! only, using std sockets (no TLS, redirects or proxies are possible by construction).
//! UNVERIFIED until run against the same provider fixtures as the Python script.

use crate::args;
use ovg_pyjson::{parse, J};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_RESPONSE: u64 = 16 * 1024 * 1024;

fn quote_plus(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => {
                out.push(byte as char)
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

fn urlencode(pairs: &[(&str, String)]) -> String {
    pairs
        .iter()
        .map(|(key, value)| format!("{}={}", quote_plus(key), quote_plus(value)))
        .collect::<Vec<_>>()
        .join("&")
}

fn find(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    haystack
        .get(from..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|offset| offset + from)
}

fn decode_chunked(mut raw: &[u8]) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    loop {
        let line_end = find(raw, b"\r\n", 0).ok_or("truncated chunked body")?;
        let size_text = std::str::from_utf8(&raw[..line_end]).map_err(|_| "bad chunk size")?;
        let size_text = size_text.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_text, 16).map_err(|_| "bad chunk size")?;
        raw = &raw[line_end + 2..];
        if size == 0 {
            return Ok(body);
        }
        if raw.len() < size + 2 {
            return Err("truncated chunk".to_owned());
        }
        body.extend_from_slice(&raw[..size]);
        raw = &raw[size + 2..];
    }
}

/// Status code and body of a complete `Connection: close` HTTP/1.1 response.
fn parse_response(raw: &[u8]) -> Result<(u16, Vec<u8>), String> {
    let split = find(raw, b"\r\n\r\n", 0).ok_or("malformed HTTP response")?;
    let head = std::str::from_utf8(&raw[..split]).map_err(|_| "malformed HTTP headers")?;
    let mut lines = head.split("\r\n");
    let status_line = lines.next().ok_or("missing status line")?;
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .ok_or("malformed status line")?;
    let mut chunked = false;
    let mut length: Option<usize> = None;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            let value = value.trim();
            if name.eq_ignore_ascii_case("transfer-encoding")
                && value.to_ascii_lowercase().contains("chunked")
            {
                chunked = true;
            } else if name.eq_ignore_ascii_case("content-length") {
                length = value.parse().ok();
            }
        }
    }
    let rest = &raw[split + 4..];
    let body = if chunked {
        decode_chunked(rest)?
    } else if let Some(length) = length {
        if rest.len() < length {
            return Err("truncated body".to_owned());
        }
        rest[..length].to_vec()
    } else {
        rest.to_vec()
    };
    Ok((status, body))
}

/// `GET http://127.0.0.1:{port}{path}?{query}` decoded as JSON; any non-2xx status fails.
pub fn get_json(port: u16, path: &str, query: &str) -> Result<J, String> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&address, TIMEOUT)
        .map_err(|error| format!("connect {port}: {error}"))?;
    stream
        .set_read_timeout(Some(TIMEOUT))
        .map_err(|error| error.to_string())?;
    stream
        .set_write_timeout(Some(TIMEOUT))
        .map_err(|error| error.to_string())?;
    let request = format!(
        "GET {path}?{query} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAccept: application/json\r\nUser-Agent: ovg-ops\r\nConnection: close\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|error| format!("send {port}: {error}"))?;
    let mut raw = Vec::new();
    stream
        .take(MAX_RESPONSE + 1)
        .read_to_end(&mut raw)
        .map_err(|error| format!("read {port}: {error}"))?;
    if raw.len() as u64 > MAX_RESPONSE {
        return Err("response too large".to_owned());
    }
    let (status, body) = parse_response(&raw)?;
    if !(200..300).contains(&status) {
        return Err(format!("{path}: HTTP {status}"));
    }
    let text = String::from_utf8(body).map_err(|_| "response is not UTF-8".to_owned())?;
    parse(&text)
}

fn number(value: &J) -> Option<f64> {
    match value {
        J::Int(text) | J::Float(text) => text.parse().ok(),
        _ => None,
    }
}

fn near_vietnam(point: &J) -> bool {
    let Some(coordinates) = point.as_array() else {
        return false;
    };
    match (
        coordinates.first().and_then(number),
        coordinates.get(1).and_then(number),
    ) {
        (Some(lon), Some(lat)) => (102.0..=110.0).contains(&lon) && (8.0..=24.0).contains(&lat),
        _ => false,
    }
}

fn features(response: &J) -> Result<&Vec<J>, String> {
    response
        .get("features")
        .and_then(J::as_array)
        .ok_or_else(|| "response has no features list".to_owned())
}

pub fn smoke(search_port: u16, route_port: u16) -> Result<(), String> {
    for query in ["Biên Hòa", "Bien Hoa", "Hà Nội"] {
        let encoded = urlencode(&[("q", query.to_owned()), ("limit", "5".to_owned())]);
        let result = get_json(search_port, "/api/", &encoded)?;
        let near = features(&result)?.iter().any(|feature| {
            feature
                .get("geometry")
                .and_then(|geometry| geometry.get("coordinates"))
                .is_some_and(near_vietnam)
        });
        if !near {
            return Err(format!("search: no result near Vietnam for {query}"));
        }
    }
    let reverse = urlencode(&[("lon", "106.842".to_owned()), ("lat", "10.95".to_owned())]);
    if features(&get_json(search_port, "/reverse", &reverse)?)?.is_empty() {
        return Err("reverse: no features".to_owned());
    }
    for profile in ["auto", "motorcycle", "pedestrian", "bicycle", "truck"] {
        // Same text json.dumps produced, so provider logs and caches see identical requests.
        let request = format!(
            "{{\"locations\": [{{\"lat\": 10.95, \"lon\": 106.842}}, {{\"lat\": 10.96, \"lon\": 106.85}}], \"costing\": \"{profile}\", \"shape_format\": \"polyline6\"}}"
        );
        let response = get_json(route_port, "/route", &urlencode(&[("json", request)]))?;
        let trip = response
            .get("trip")
            .ok_or_else(|| format!("{profile}: no trip"))?;
        let length = trip
            .get("summary")
            .and_then(|summary| summary.get("length"))
            .and_then(number)
            .unwrap_or(0.0);
        let shape = trip
            .get("legs")
            .and_then(J::as_array)
            .and_then(|legs| legs.first())
            .and_then(|leg| leg.get("shape"))
            .is_some_and(J::truthy);
        if !(length > 0.0 && shape) {
            return Err(format!("route: invalid trip for {profile}"));
        }
    }
    Ok(())
}

pub fn run(argv: &[String]) -> i32 {
    let parsed = match args::parse(argv, &["search-port", "route-port"], &[]) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("error: {error}");
            return 2;
        }
    };
    let port = |name: &str, default: u16| -> Result<u16, String> {
        match parsed.opt(name) {
            Some(text) => text
                .parse()
                .map_err(|_| format!("--{name} must be a port number")),
            None => Ok(default),
        }
    };
    let (search_port, route_port) = match (port("search-port", 12322), port("route-port", 18002)) {
        (Ok(search), Ok(route)) => (search, route),
        (Err(error), _) | (_, Err(error)) => {
            eprintln!("error: {error}");
            return 2;
        }
    };
    match smoke(search_port, route_port) {
        Ok(()) => {
            println!("PASS: provider search, reverse, five routing profiles");
            0
        }
        Err(error) => {
            eprintln!("FAIL: {error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    fn serve_once(response: Vec<u8>) -> u16 {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buffer = [0u8; 2048];
                let _ = stream.read(&mut buffer);
                let _ = stream.write_all(&response);
            }
        });
        port
    }

    #[test]
    fn reads_content_length_and_chunked_json() {
        let body = b"{\"features\": []}";
        let plain =
            format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
        let mut response = plain;
        response.extend_from_slice(body);
        let port = serve_once(response);
        assert!(get_json(port, "/x", "a=b")
            .unwrap()
            .get("features")
            .is_some());

        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n6\r\n{\"a\": \r\n2\r\n1}\r\n0\r\n\r\n".to_vec();
        let port = serve_once(chunked);
        assert_eq!(
            get_json(port, "/x", "")
                .unwrap()
                .get("a")
                .and_then(J::as_i64),
            Some(1)
        );
    }

    #[test]
    fn non_success_status_and_connection_failure_are_errors() {
        let port = serve_once(
            b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 2\r\n\r\n{}".to_vec(),
        );
        assert!(get_json(port, "/x", "").is_err());
        // Nothing listens on a freshly released port.
        let free = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        assert!(get_json(free, "/x", "").is_err());
    }

    #[test]
    fn queries_are_encoded_like_urllib() {
        assert_eq!(
            urlencode(&[("q", "Biên Hòa".to_owned()), ("limit", "5".to_owned())]),
            "q=Bi%C3%AAn+H%C3%B2a&limit=5"
        );
    }

    #[test]
    fn near_vietnam_bounds() {
        let inside = parse("[106.842, 10.95]").unwrap();
        let outside = parse("[0, 0]").unwrap();
        assert!(near_vietnam(&inside));
        assert!(!near_vietnam(&outside));
        assert!(!near_vietnam(&parse("[106]").unwrap()));
    }
}
