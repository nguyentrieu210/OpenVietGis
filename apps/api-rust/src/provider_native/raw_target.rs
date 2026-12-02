//! Raw request-target HTTPS/1.1 GET, the Rust twin of `http.client` in
//! `external_provider_transport.py`. The reqwest client re-encodes characters
//! such as `"<>`{}^` in a path or query; the reference sends the `urlsplit`
//! path and query verbatim, so only those targets take this path. Everything
//! else about the request is decided by the caller (`transport.rs`): URL and
//! host policy, DNS answers, the single pinned IPv4 address, the absolute
//! deadline and the response header policy are shared, not copied.
//!
//! UNVERIFIED (not compiled or run). Trust anchors are the webpki roots the
//! reqwest path already uses (the reference uses the system store).
use super::transport::{check_headers, Advanced};
use super::{unavailable, Fail, Media};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use std::future::Future;
use std::net::SocketAddr;
use std::sync::{Arc, OnceLock};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::{timeout_at, Instant};
use tokio_rustls::TlsConnector;

/// `http.client` refuses longer header lines and more than 100 headers.
const MAX_HEAD: usize = 64 * 1024;
const MAX_HEADERS: usize = 100;

/// One GET over TLS to `pinned`; `accept`, `range` and `if_match` are the
/// exact header values of the reqwest request.
pub(super) struct Request<'a> {
    pub host: &'a str,
    pub pinned: SocketAddr,
    pub target: &'a str,
    pub accept: &'a str,
    pub range: Option<String>,
    pub if_match: Option<&'a str>,
}

fn tls_config() -> Arc<ClientConfig> {
    static CONFIG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let roots = RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            };
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let mut config = ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .expect("ring supports the default TLS versions")
                .with_root_certificates(roots)
                .with_no_client_auth();
            config.alpn_protocols = vec![b"http/1.1".to_vec()];
            Arc::new(config)
        })
        .clone()
}

/// Deadline-bound I/O; every failure is the one customer-safe error.
async fn within<T, E>(
    deadline: Instant,
    io: impl Future<Output = Result<T, E>>,
) -> Result<T, Fail> {
    timeout_at(deadline, io)
        .await
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())
}

enum Head {
    Need,
    /// A `100 Continue` block of this many bytes, skipped like `http.client`.
    Skip(usize),
    Done(u16, HeaderMap, usize),
}

fn parse_head(buf: &[u8]) -> Result<Head, Fail> {
    let mut slots = [httparse::EMPTY_HEADER; MAX_HEADERS];
    let mut response = httparse::Response::new(&mut slots);
    match response.parse(buf) {
        Ok(httparse::Status::Partial) if buf.len() >= MAX_HEAD => Err(unavailable()),
        Ok(httparse::Status::Partial) => Ok(Head::Need),
        Ok(httparse::Status::Complete(used)) => {
            let status = response.code.ok_or_else(unavailable)?;
            if status == 100 {
                return Ok(Head::Skip(used));
            }
            let mut map = HeaderMap::new();
            for header in response.headers.iter() {
                map.append(
                    HeaderName::from_bytes(header.name.as_bytes()).map_err(|_| unavailable())?,
                    HeaderValue::from_bytes(header.value).map_err(|_| unavailable())?,
                );
            }
            Ok(Head::Done(status, map, used))
        }
        Err(_) => Err(unavailable()),
    }
}

/// Read more bytes into `buf`; EOF is a failure for callers that need them.
async fn fill<R: AsyncRead + Unpin>(
    stream: &mut R,
    buf: &mut Vec<u8>,
    deadline: Instant,
) -> Result<usize, Fail> {
    let mut chunk = [0u8; 8192];
    let n = within(deadline, stream.read(&mut chunk)).await?;
    buf.extend_from_slice(&chunk[..n]);
    Ok(n)
}

/// `http.client` `_read_chunked`: hex size line, data, CRLF; the last chunk
/// ends the body and any trailer is ignored.
async fn read_chunked<R: AsyncRead + Unpin>(
    stream: &mut R,
    mut data: Vec<u8>,
    limit: usize,
    deadline: Instant,
) -> Result<Vec<u8>, Fail> {
    let mut payload = Vec::new();
    loop {
        match httparse::parse_chunk_size(&data) {
            Ok(httparse::Status::Complete((used, size))) => {
                data.drain(..used);
                if size == 0 {
                    return Ok(payload);
                }
                let size = usize::try_from(size).map_err(|_| unavailable())?;
                if payload.len().checked_add(size).is_none_or(|n| n > limit) {
                    return Err(unavailable());
                }
                while data.len() < size + 2 {
                    if fill(stream, &mut data, deadline).await? == 0 {
                        return Err(unavailable());
                    }
                }
                if &data[size..size + 2] != b"\r\n" {
                    return Err(unavailable());
                }
                payload.extend_from_slice(&data[..size]);
                data.drain(..size + 2);
            }
            Ok(httparse::Status::Partial) => {
                if data.len() >= MAX_HEAD || fill(stream, &mut data, deadline).await? == 0 {
                    return Err(unavailable());
                }
            }
            Err(_) => return Err(unavailable()),
        }
    }
}

pub(super) async fn fetch(
    request: Request<'_>,
    media: Media,
    limit: usize,
    advanced: Option<Advanced<'_>>,
    deadline: Instant,
) -> Result<(Vec<u8>, Option<(u64, String)>), Fail> {
    let tcp = within(deadline, TcpStream::connect(request.pinned)).await?;
    // Same check as the reqwest path's `remote_addr`: only the vetted address.
    if tcp.peer_addr().ok() != Some(request.pinned) {
        return Err(unavailable());
    }
    let name = ServerName::try_from(request.host.to_owned()).map_err(|_| unavailable())?;
    let mut tls = within(
        deadline,
        TlsConnector::from(tls_config()).connect(name, tcp),
    )
    .await?;
    // Header order and values as `connection.request("GET", path, headers=...)`.
    let mut head = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nAccept: {}\r\nAccept-Encoding: identity\r\n\
         Connection: close\r\nUser-Agent: OpenVietGIS-restricted-provider/1\r\n",
        request.target, request.host, request.accept
    );
    if let Some(range) = &request.range {
        head.push_str(&format!("Range: {range}\r\n"));
    }
    if let Some(tag) = request.if_match {
        head.push_str(&format!("If-Match: {tag}\r\n"));
    }
    head.push_str("\r\n");
    within(deadline, tls.write_all(head.as_bytes())).await?;
    within(deadline, tls.flush()).await?;

    let mut buf = Vec::with_capacity(8192);
    let (status, headers, used) = loop {
        match parse_head(&buf)? {
            Head::Done(status, headers, used) => break (status, headers, used),
            Head::Skip(used) => {
                buf.drain(..used);
            }
            Head::Need => {
                if fill(&mut tls, &mut buf, deadline).await? == 0 {
                    return Err(unavailable());
                }
            }
        }
    };
    let checked =
        check_headers(status, &headers, media, limit, advanced).map_err(|_| unavailable())?;
    let rest = buf.split_off(used);
    let chunked = headers
        .get("transfer-encoding")
        .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"chunked"));
    let payload = if chunked {
        read_chunked(&mut tls, rest, limit, deadline).await?
    } else {
        // With a Content-Length read exactly that many bytes (never more than
        // `limit`, which `check_headers` enforced); otherwise read to close.
        let want = checked.declared.map_or(limit + 1, |d| d as usize);
        let mut data = rest;
        while data.len() < want {
            if fill(&mut tls, &mut data, deadline).await? == 0 {
                break;
            }
        }
        data.truncate(want);
        data
    };
    if payload.len() > limit
        || Instant::now() >= deadline
        || payload.is_empty()
        || checked.declared.is_some_and(|d| payload.len() as u64 != d)
    {
        return Err(unavailable());
    }
    Ok((payload, checked.range))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn head_parser_skips_continue_and_builds_the_header_map() {
        let buf =
            b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Type: image/png\r\n\r\nxyz";
        let Ok(Head::Skip(used)) = parse_head(buf) else {
            panic!("expected skip")
        };
        match parse_head(&buf[used..]) {
            Ok(Head::Done(200, headers, n)) => {
                assert_eq!(headers.get("content-type").unwrap(), "image/png");
                assert_eq!(&buf[used + n..], b"xyz");
            }
            _ => panic!("expected head"),
        }
        assert!(matches!(
            parse_head(b"HTTP/1.1 200 OK\r\nA: b\r\n"),
            Ok(Head::Need)
        ));
        assert!(parse_head(b"garbage\r\n\r\n").is_err());
    }

    #[tokio::test]
    async fn chunked_bodies_are_decoded_and_bounded() {
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        let mut tail: &[u8] = b"llo\r\n0\r\n\r\n";
        let body = read_chunked(&mut tail, b"5\r\nhe".to_vec(), 10, deadline)
            .await
            .unwrap();
        assert_eq!(body, b"hello");
        let mut tail: &[u8] = b"";
        assert!(read_chunked(
            &mut tail,
            b"b\r\n01234567890\r\n0\r\n\r\n".to_vec(),
            10,
            deadline
        )
        .await
        .is_err());
        let mut tail: &[u8] = b"";
        assert!(read_chunked(&mut tail, b"5\r\nhe".to_vec(), 10, deadline)
            .await
            .is_err());
    }
}
