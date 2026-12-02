//! Tiny std-only HTTP/1.1 client for the loopback test tools (readiness probes, local
//! Keycloak admin calls, SSE smoke). Plain `http://` only; every request is sent with
//! `Connection: close`, so the body ends at EOF, at `Content-Length` or at the last chunk.
//!
//! shortcut: no TLS, redirects, proxies or keep-alive; the tools only talk to 127.0.0.1,
//! upgrade to `reqwest` if a tool must reach a remote host.
//!
//! UNVERIFIED: not compiled or run.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

pub struct Target {
    pub host: String,
    pub port: u16,
    pub path: String,
}

pub fn parse_http_url(url: &str) -> Result<Target, String> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| format!("only http:// URLs are supported: {url}"))?;
    let (authority, path) = match rest.find(['/', '?']) {
        Some(index) if rest[index..].starts_with('?') => {
            (&rest[..index], format!("/{}", &rest[index..]))
        }
        Some(index) => (&rest[..index], rest[index..].to_owned()),
        None => (rest, "/".to_owned()),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (
            host,
            port.parse::<u16>()
                .map_err(|_| format!("invalid port in URL: {url}"))?,
        ),
        None => (authority, 80),
    };
    if host.is_empty() {
        return Err(format!("missing host in URL: {url}"));
    }
    Ok(Target {
        host: host.to_owned(),
        port,
        path,
    })
}

/// Reads `Transfer-Encoding: chunked` framing and yields only the payload.
struct Chunked<R: BufRead> {
    inner: R,
    remaining: usize,
    done: bool,
}

impl<R: BufRead> Read for Chunked<R> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.done || out.is_empty() {
            return Ok(0);
        }
        if self.remaining == 0 {
            let mut line = String::new();
            if self.inner.read_line(&mut line)? == 0 {
                self.done = true;
                return Ok(0);
            }
            let size = line.trim().split(';').next().unwrap_or("");
            self.remaining = usize::from_str_radix(size, 16).map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::InvalidData, "bad chunk size")
            })?;
            if self.remaining == 0 {
                self.done = true;
                return Ok(0);
            }
        }
        let want = out.len().min(self.remaining);
        let got = self.inner.read(&mut out[..want])?;
        self.remaining -= got;
        if self.remaining == 0 {
            let mut crlf = String::new();
            self.inner.read_line(&mut crlf)?;
        }
        Ok(got)
    }
}

pub type Body = Box<dyn Read + Send>;

/// Sends one request and returns the status plus a reader positioned at the body.
pub fn open(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
    timeout: Duration,
) -> Result<(u16, Body), String> {
    let target = parse_http_url(url)?;
    let address = (target.host.as_str(), target.port)
        .to_socket_addrs()
        .map_err(|error| error.to_string())?
        .next()
        .ok_or_else(|| format!("cannot resolve {}", target.host))?;
    let mut stream =
        TcpStream::connect_timeout(&address, timeout).map_err(|error| error.to_string())?;
    stream
        .set_read_timeout(Some(timeout))
        .and_then(|()| stream.set_write_timeout(Some(timeout)))
        .map_err(|error| error.to_string())?;
    let mut head = format!(
        "{method} {} HTTP/1.1\r\nHost: {}:{}\r\nConnection: close\r\n",
        target.path, target.host, target.port
    );
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    if let Some(payload) = body {
        head.push_str(&format!("Content-Length: {}\r\n", payload.len()));
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .and_then(|()| match body {
            Some(payload) => stream.write_all(payload),
            None => Ok(()),
        })
        .map_err(|error| error.to_string())?;

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|error| error.to_string())?;
    let status = line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| format!("malformed HTTP status line: {}", line.trim()))?;
    let mut chunked = false;
    let mut length: Option<u64> = None;
    loop {
        line.clear();
        if reader
            .read_line(&mut line)
            .map_err(|error| error.to_string())?
            == 0
        {
            break;
        }
        let header = line.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
            if name == "transfer-encoding" && value.to_ascii_lowercase().contains("chunked") {
                chunked = true;
            } else if name == "content-length" {
                length = value.parse().ok();
            }
        }
    }
    let reader: Body = if chunked {
        Box::new(Chunked {
            inner: reader,
            remaining: 0,
            done: false,
        })
    } else if let Some(length) = length {
        Box::new(reader.take(length))
    } else {
        Box::new(reader)
    };
    Ok((status, reader))
}

pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Response {
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

pub fn request(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
    timeout: Duration,
) -> Result<Response, String> {
    let (status, mut reader) = open(method, url, headers, body, timeout)?;
    let mut bytes = Vec::new();
    reader
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    Ok(Response {
        status,
        body: bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn parses_targets() {
        let target = parse_http_url("http://127.0.0.1:18080/a?b=1").unwrap();
        assert_eq!(
            (target.host.as_str(), target.port, target.path.as_str()),
            ("127.0.0.1", 18080, "/a?b=1")
        );
        assert_eq!(
            parse_http_url("http://localhost?x=1").unwrap().path,
            "/?x=1"
        );
        assert!(parse_http_url("https://localhost").is_err());
    }

    #[test]
    fn reads_chunked_and_content_length_bodies() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            for reply in [
                &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n"[..],
                &b"HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\n\r\nno"[..],
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut scratch = [0u8; 512];
                let _ = stream.read(&mut scratch);
                stream.write_all(reply).unwrap();
            }
        });
        let url = format!("http://127.0.0.1:{port}/x");
        let first = request("GET", &url, &[], None, Duration::from_secs(2)).unwrap();
        assert_eq!((first.status, first.text().as_str()), (200, "abcde"));
        let second = request("GET", &url, &[], None, Duration::from_secs(2)).unwrap();
        assert_eq!((second.status, second.is_success()), (404, false));
        server.join().unwrap();
    }
}
