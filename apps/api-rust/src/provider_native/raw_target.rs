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
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::{timeout_at, Instant};
use tokio_rustls::TlsConnector;

/// `http.client` refuses a status or header line longer than 65 536 bytes (with
/// its terminator) and more than 100 headers. It has no total head limit; ours is
/// a sane cap of the same order (100 maximal lines would be 6.5 MiB).
const MAX_LINE: usize = 65_536;
const MAX_HEAD: usize = 1024 * 1024;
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

pub(super) fn tls_config() -> Arc<ClientConfig> {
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

/// A line (terminator included) over `http.client`'s `_MAXLINE`; an unfinished
/// last line counts as soon as it is that long.
fn line_too_long(head: &[u8]) -> bool {
    head.split_inclusive(|b| *b == b'\n')
        .any(|line| line.len() > MAX_LINE)
}

/// Stricter than `http.client` on purpose (httparse): obsolete line folding and
/// whitespace before the colon are refused (502), see the E12 provider notes.
fn parse_head(buf: &[u8]) -> Result<Head, Fail> {
    let mut slots = [httparse::EMPTY_HEADER; MAX_HEADERS];
    let mut response = httparse::Response::new(&mut slots);
    match response.parse(buf) {
        Ok(httparse::Status::Partial) if buf.len() >= MAX_HEAD || line_too_long(buf) => {
            Err(unavailable())
        }
        Ok(httparse::Status::Partial) => Ok(Head::Need),
        Ok(httparse::Status::Complete(used)) if line_too_long(&buf[..used]) => Err(unavailable()),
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

/// Read more bytes into `buf`; 0 is EOF, which is a failure for callers that need
/// more bytes.
async fn fill<R: AsyncRead + Unpin>(
    stream: &mut R,
    buf: &mut Vec<u8>,
    deadline: Instant,
) -> Result<usize, Fail> {
    fill_with(stream, buf, deadline, false).await
}

/// `ragged`: a peer that drops TCP without a TLS close_notify (tokio-rustls
/// `UnexpectedEof`) reads as EOF, like `ssl.SSLSocket` with `suppress_ragged_eofs`
/// under `http.client`. Only a body read to close may accept it; every other
/// reader still fails on the short data it gets.
async fn fill_with<R: AsyncRead + Unpin>(
    stream: &mut R,
    buf: &mut Vec<u8>,
    deadline: Instant,
    ragged: bool,
) -> Result<usize, Fail> {
    let mut chunk = [0u8; 8192];
    let n = match timeout_at(deadline, stream.read(&mut chunk)).await {
        Ok(Ok(n)) => n,
        Ok(Err(e)) if ragged && e.kind() == std::io::ErrorKind::UnexpectedEof => 0,
        _ => return Err(unavailable()),
    };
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

/// Header order and values as `connection.request("GET", path, headers=...)`.
fn request_head(request: &Request<'_>) -> String {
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
    head
}

pub(super) async fn fetch(
    request: Request<'_>,
    media: Media,
    limit: usize,
    advanced: Option<Advanced<'_>>,
    deadline: Instant,
    config: Arc<ClientConfig>,
) -> Result<(Vec<u8>, Option<(u64, String)>), Fail> {
    let tcp = within(deadline, TcpStream::connect(request.pinned)).await?;
    // Same check as the reqwest path's `remote_addr`: only the vetted address.
    if tcp.peer_addr().ok() != Some(request.pinned) {
        return Err(unavailable());
    }
    let name = ServerName::try_from(request.host.to_owned()).map_err(|_| unavailable())?;
    let mut tls = within(deadline, TlsConnector::from(config).connect(name, tcp)).await?;
    exchange(
        &mut tls,
        &request_head(&request),
        media,
        limit,
        advanced,
        deadline,
    )
    .await
}

/// Everything after the handshake, over any byte stream (tests use a duplex pipe).
async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    head: &str,
    media: Media,
    limit: usize,
    advanced: Option<Advanced<'_>>,
    deadline: Instant,
) -> Result<(Vec<u8>, Option<(u64, String)>), Fail> {
    within(deadline, stream.write_all(head.as_bytes())).await?;
    within(deadline, stream.flush()).await?;

    let mut buf = Vec::with_capacity(8192);
    let (status, headers, used) = loop {
        match parse_head(&buf)? {
            Head::Done(status, headers, used) => break (status, headers, used),
            Head::Skip(used) => {
                buf.drain(..used);
            }
            Head::Need => {
                if fill(stream, &mut buf, deadline).await? == 0 {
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
        read_chunked(stream, rest, limit, deadline).await?
    } else {
        // With a Content-Length read exactly that many bytes (never more than
        // `limit`, which `check_headers` enforced); otherwise read to close.
        let want = checked.declared.map_or(limit + 1, |d| d as usize);
        let to_close = checked.declared.is_none();
        let mut data = rest;
        while data.len() < want {
            if fill_with(stream, &mut data, deadline, to_close).await? == 0 {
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

    /// A pipe whose end reads as `UnexpectedEof` (TCP dropped without TLS
    /// close_notify) instead of a clean 0.
    struct Ragged(tokio::io::DuplexStream);
    impl AsyncRead for Ragged {
        fn poll_read(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
            buf: &mut tokio::io::ReadBuf<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            let before = buf.filled().len();
            match std::pin::Pin::new(&mut self.0).poll_read(cx, buf) {
                std::task::Poll::Ready(Ok(())) if buf.filled().len() == before => {
                    std::task::Poll::Ready(Err(std::io::ErrorKind::UnexpectedEof.into()))
                }
                other => other,
            }
        }
    }
    impl AsyncWrite for Ragged {
        fn poll_write(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
            data: &[u8],
        ) -> std::task::Poll<std::io::Result<usize>> {
            std::pin::Pin::new(&mut self.0).poll_write(cx, data)
        }
        fn poll_flush(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::pin::Pin::new(&mut self.0).poll_flush(cx)
        }
        fn poll_shutdown(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::pin::Pin::new(&mut self.0).poll_shutdown(cx)
        }
    }

    const PNG_HEAD: &str = "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\n";

    fn cat(parts: &[&[u8]]) -> Vec<u8> {
        parts.concat()
    }

    /// The server writes `pieces` and then closes (cleanly, or raggedly).
    async fn serve(pieces: &[&[u8]], ragged: bool) -> Option<Vec<u8>> {
        let (client, mut server) = tokio::io::duplex(1 << 20);
        let pieces: Vec<Vec<u8>> = pieces.iter().map(|p| p.to_vec()).collect();
        let writer = tokio::spawn(async move {
            for piece in pieces {
                server.write_all(&piece).await.unwrap();
                tokio::task::yield_now().await;
            }
        });
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        let request = "GET / HTTP/1.1\r\n\r\n";
        let result = if ragged {
            let mut stream = Ragged(client);
            exchange(&mut stream, request, Media::Png, 1024, None, deadline).await
        } else {
            let mut stream = client;
            exchange(&mut stream, request, Media::Png, 1024, None, deadline).await
        };
        writer.await.unwrap();
        result.ok().map(|(body, _)| body)
    }

    #[tokio::test]
    async fn bodies_follow_http_client_framing() {
        let with =
            |extra: &str, body: &[u8]| cat(&[PNG_HEAD.as_bytes(), extra.as_bytes(), b"\r\n", body]);
        // Content-Length, in one piece and split inside the head.
        let whole = with("Content-Length: 5\r\n", b"hello");
        assert_eq!(serve(&[&whole], false).await.unwrap(), b"hello");
        assert_eq!(
            serve(&[&whole[..20], &whole[20..60], &whole[60..]], false)
                .await
                .unwrap(),
            b"hello"
        );
        // A short body or a longer one than declared is refused.
        assert!(serve(&[&with("Content-Length: 5\r\n", b"hel")], false)
            .await
            .is_none());
        assert!(serve(&[&with("Content-Length: 2000\r\n", b"hello")], false)
            .await
            .is_none());
        // Chunked, split across reads.
        let chunked = with(
            "Transfer-Encoding: chunked\r\n",
            b"3\r\nhel\r\n2\r\nlo\r\n0\r\n\r\n",
        );
        assert_eq!(serve(&[&chunked], false).await.unwrap(), b"hello");
        assert_eq!(
            serve(
                &[&chunked[..chunked.len() - 9], &chunked[chunked.len() - 9..]],
                false
            )
            .await
            .unwrap(),
            b"hello"
        );
        // Truncated chunked bodies fail, also on a ragged close.
        let cut = &chunked[..chunked.len() - 7];
        assert!(serve(&[cut], false).await.is_none());
        assert!(serve(&[cut], true).await.is_none());
        // Read to close: a clean close and a ragged one both end the body.
        let to_close = with("", b"hello");
        assert_eq!(serve(&[&to_close], false).await.unwrap(), b"hello");
        assert_eq!(serve(&[&to_close], true).await.unwrap(), b"hello");
        // A ragged close never completes a declared length or a head.
        assert!(serve(&[&with("Content-Length: 5\r\n", b"hel")], true)
            .await
            .is_none());
        assert!(serve(&[b"HTTP/1.1 200 OK\r\nContent-Ty"], true)
            .await
            .is_none());
        assert!(serve(&[b"HTTP/1.1 200 OK\r\nContent-Ty"], false)
            .await
            .is_none());
        // An empty body is refused.
        assert!(serve(&[&with("Content-Length: 0\r\n", b"")], false)
            .await
            .is_none());
    }

    #[tokio::test]
    async fn interim_responses_and_head_limits_follow_http_client() {
        let ok = cat(&[PNG_HEAD.as_bytes(), b"Content-Length: 2\r\n\r\nhi"]);
        let continued = cat(&[b"HTTP/1.1 100 Continue\r\n\r\n", &ok]);
        assert_eq!(serve(&[&continued], false).await.unwrap(), b"hi");
        // 100 headers are allowed, 101 are not (Content-Type and -Length count).
        let headers = |extra: usize| {
            let mut head = String::from(PNG_HEAD);
            head.push_str("Content-Length: 2\r\n");
            for i in 0..extra {
                head.push_str(&format!("X-{i}: v\r\n"));
            }
            cat(&[head.as_bytes(), b"\r\nhi"])
        };
        assert_eq!(serve(&[&headers(98)], false).await.unwrap(), b"hi");
        assert!(serve(&[&headers(99)], false).await.is_none());
        // A line over 65 536 bytes is refused; one just under it is not.
        let long = |n: usize| {
            cat(&[
                PNG_HEAD.as_bytes(),
                format!("X-Long: {}\r\n", "a".repeat(n)).as_bytes(),
                b"Content-Length: 2\r\n\r\nhi",
            ])
        };
        assert_eq!(serve(&[&long(65_000)], false).await.unwrap(), b"hi");
        assert!(serve(&[&long(66_000)], false).await.is_none());
        assert!(line_too_long(&[b'a'; MAX_LINE + 1]));
        assert!(!line_too_long(&[b'a'; MAX_LINE]));
        assert!(!line_too_long(b"short\r\nlines\r\n"));
        // Intentional httparse strictness (documented): folding and a space
        // before the colon are 502.
        assert!(serve(&[b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: 2\r\nX: a\r\n b\r\n\r\nhi"], false).await.is_none());
        assert!(serve(
            &[b"HTTP/1.1 200 OK\r\nContent-Type : image/png\r\nContent-Length: 2\r\n\r\nhi"],
            false
        )
        .await
        .is_none());
    }
}
