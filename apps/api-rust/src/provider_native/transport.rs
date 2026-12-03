//! Restricted HTTPS transport, port of `external_provider_transport.py`:
//! HTTPS GET only, every DNS answer public, one pinned IPv4 address, no
//! redirects/proxies/credentials/retries, absolute deadline, bounded body,
//! expected media type and exact immutable range semantics. Unlike the
//! reference, requests of one proof share the vetted pin and its connection
//! (`Session`).
use super::{unavailable, urlsplit, Fail, Media, RangeResponse};
use crate::connectors::provider_policy::{strong_etag, CogRange, CogResponseHeaders};
use reqwest::header::{HeaderMap, HeaderName};
use std::cell::OnceCell;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;
use tokio::sync::Semaphore;
use tokio::time::{timeout_at, Instant};

const REQUEST_SECONDS: f64 = 5.0;
const MAX_LIMIT: usize = 2 * 1024 * 1024;
static DNS_SLOTS: Semaphore = Semaphore::const_new(4);
static REQUEST_SLOTS: Semaphore = Semaphore::const_new(8);

/// Accepted media types, sorted as the reference joins them for `Accept`.
fn media_types(media: Media) -> &'static [&'static str] {
    match media {
        Media::Xml => &[
            "application/vnd.ogc.wfs_xml",
            "application/vnd.ogc.wms_xml",
            "application/vnd.ogc.wmts_xml",
            "application/xml",
            "text/xml",
        ],
        Media::Png => &["image/png"],
        Media::Json => &["application/geo+json", "application/json"],
        Media::Tiff => &["application/geotiff", "image/geotiff", "image/tiff"],
    }
}

fn in_net(v: u128, base: u128, bits: u32) -> bool {
    bits == 0 || v >> (128 - bits) == base >> (128 - bits)
}

/// CPython 3.13 `IPv6Address.is_private` for a non-IPv4-mapped address.
fn v6_private(ip: Ipv6Addr) -> bool {
    let v = u128::from(ip);
    let net = |s: &str, bits| {
        s.parse::<Ipv6Addr>()
            .is_ok_and(|b| in_net(v, u128::from(b), bits))
    };
    let listed = [
        ("::1", 128),
        ("::", 128),
        ("::ffff:0:0", 96),
        ("64:ff9b:1::", 48),
        ("100::", 64),
        ("2001::", 23),
        ("2001:db8::", 32),
        ("2002::", 16),
        ("3fff::", 20),
        ("fc00::", 7),
        ("fe80::", 10),
    ];
    let exceptions = [
        ("2001:1::1", 128),
        ("2001:1::2", 128),
        ("2001:3::", 32),
        ("2001:4:112::", 48),
        ("2001:20::", 28),
        ("2001:30::", 28),
    ];
    listed.iter().any(|&(s, b)| net(s, b)) && !exceptions.iter().any(|&(s, b)| net(s, b))
}

/// CPython 3.13 `IPv6Address.is_reserved`.
fn v6_reserved(ip: Ipv6Addr) -> bool {
    let v = u128::from(ip);
    [
        ("::", 8),
        ("100::", 8),
        ("200::", 7),
        ("400::", 6),
        ("800::", 5),
        ("1000::", 4),
        ("4000::", 3),
        ("6000::", 3),
        ("8000::", 3),
        ("a000::", 3),
        ("c000::", 3),
        ("e000::", 4),
        ("f000::", 5),
        ("f800::", 6),
        ("fe00::", 9),
    ]
    .iter()
    .any(|&(s, b)| {
        s.parse::<Ipv6Addr>()
            .is_ok_and(|n| in_net(v, u128::from(n), b))
    })
}

/// `_public_ipv4` address policy: reject the whole answer if any record is
/// non-global, multicast, reserved, unspecified, link-local, loopback or
/// IPv4-mapped; then pin the lexicographically first IPv4 text.
pub(super) fn pick_public_ipv4(addresses: &[IpAddr]) -> Option<Ipv4Addr> {
    let mut candidates = Vec::new();
    for address in addresses {
        let rejected = match address {
            IpAddr::V4(ip) => {
                let o = ip.octets();
                super::v4_private(*ip) || (o[0] == 100 && (64..128).contains(&o[1])) || o[0] >= 224
            }
            IpAddr::V6(ip) => {
                ip.to_ipv4_mapped().is_some()
                    || v6_private(*ip)
                    || ip.segments()[0] >> 8 == 0xff
                    || v6_reserved(*ip)
            }
        };
        if rejected {
            return None;
        }
        if let IpAddr::V4(ip) = address {
            candidates.push(ip.to_string());
        }
    }
    candidates.sort();
    candidates.first()?.parse().ok()
}

fn valid_hostname(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    host.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|l| {
            let b = l.as_bytes();
            (1..=63).contains(&b.len())
                && b.iter()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
                && b[0] != b'-'
                && b[b.len() - 1] != b'-'
        })
}

/// Pinned immutable range request.
#[derive(Clone, Copy)]
pub(super) struct Advanced<'a> {
    pub first: u64,
    pub last: u64,
    pub etag: Option<&'a str>,
    pub total: Option<u64>,
}

/// URL and request policy; returns the pinned hostname.
fn request_host(
    url: &str,
    media: Media,
    limit: usize,
    advanced: Option<Advanced>,
    timeout: f64,
) -> Option<String> {
    if let Some(a) = advanced {
        let length_ok = u64::try_from(limit)
            .is_ok_and(|l| a.last.checked_sub(a.first).map(|d| d + 1) == Some(l));
        if media != Media::Tiff
            || a.first > a.last
            || a.last >= 1 << 31
            || !length_ok
            || a.etag.is_some() != a.total.is_some()
            || a.etag.is_some_and(|e| !strong_etag(e))
            || a.total.is_some_and(|t| !(a.first < t && t <= 1 << 31))
        {
            return None;
        }
    }
    if !(timeout > 0.0 && timeout <= REQUEST_SECONDS) {
        return None;
    }
    let parsed = urlsplit(url);
    let host = parsed.hostname()?;
    (parsed.scheme == "https"
        && (parsed.netloc == host || parsed.netloc == format!("{host}:443"))
        && parsed.fragment.is_empty()
        && (advanced.is_none() || parsed.query.is_empty())
        && parsed.path.starts_with('/')
        && (1..=MAX_LIMIT).contains(&limit)
        && url.bytes().all(|b| b.is_ascii() && b > 32 && b != 127))
    .then_some(host)
}

fn single<'h>(headers: &'h HeaderMap, name: &str) -> Result<Option<&'h str>, ()> {
    let name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| ())?;
    let mut values = headers.get_all(name).iter();
    let first = values.next();
    // The reference joins repeated fields, which never validates; non-ASCII
    // field bytes are rejected outright.
    if values.next().is_some() {
        return Err(());
    }
    first.map(|v| v.to_str().map_err(|_| ())).transpose()
}

fn content_range(value: &str) -> Option<(u64, u64, u64)> {
    let (span, total) = value.strip_prefix("bytes ")?.split_once('/')?;
    let (first, last) = span.split_once('-')?;
    let num = |s: &str| {
        ((1..=10).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse::<u64>().ok())
            .flatten()
    };
    Some((num(first)?, num(last)?, num(total)?))
}

pub(super) struct Checked {
    pub declared: Option<u64>,
    pub range: Option<(u64, String)>,
}

/// Response metadata policy before any body byte is accepted.
pub(super) fn check_headers(
    status: u16,
    headers: &HeaderMap,
    media: Media,
    limit: usize,
    advanced: Option<Advanced>,
) -> Result<Checked, ()> {
    let location = single(headers, "location")?.is_some_and(|l| !l.is_empty());
    let expected = if media == Media::Tiff { 206 } else { 200 };
    if status != expected || location {
        return Err(());
    }
    let encoding = single(headers, "content-encoding")?;
    if super::py_strip(&encoding.unwrap_or("identity").to_lowercase()) != "identity" {
        return Err(());
    }
    let content_type = single(headers, "content-type")?.unwrap_or("");
    let media_type = super::py_strip(content_type.split(';').next().unwrap_or("")).to_lowercase();
    if !media_types(media).contains(&media_type.as_str()) {
        return Err(());
    }
    let declared = match single(headers, "content-length")? {
        Some(v) if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) => {
            let n = v.parse::<u64>().unwrap_or(u64::MAX);
            if n > limit as u64 {
                return Err(());
            }
            Some(n)
        }
        Some(_) => return Err(()),
        None => None,
    };
    let range_header = single(headers, "content-range")?;
    if media != Media::Tiff {
        return if range_header.is_some() {
            Err(())
        } else {
            Ok(Checked {
                declared,
                range: None,
            })
        };
    }
    let (first, last, total) = range_header.and_then(content_range).ok_or(())?;
    let declared_len = declared.ok_or(())?;
    if let Some(a) = advanced {
        // Every subsequent range is pinned with a strong If-Match validator
        // and exact original size: no ignored, clipped or mixed version.
        let request = CogRange::new(a.first, a.last, a.etag.zip(a.total)).map_err(|_| ())?;
        let response = CogResponseHeaders {
            status,
            location_present: location,
            encoding,
            media_type: content_type,
            etag: single(headers, "etag")?,
            content_range: range_header,
            content_length: Some(declared_len),
        };
        let validated = request.validate_headers(response).map_err(|_| ())?;
        let (total, etag) = validated.validate_body_len(declared_len).map_err(|_| ())?;
        return Ok(Checked {
            declared,
            range: Some((total, etag.to_owned())),
        });
    }
    if first != 0
        || total == 0
        || total > limit as u64
        || last != total - 1
        || declared_len != total
    {
        return Err(());
    }
    Ok(Checked {
        declared,
        range: Some((total, String::new())),
    })
}

async fn resolve(host: &str, deadline: Instant) -> Option<Ipv4Addr> {
    if !valid_hostname(host) {
        return None;
    }
    let permit = DNS_SLOTS.try_acquire().ok()?;
    let name = host.to_owned();
    // The slot stays held until the resolver returns, even after a timeout.
    let lookup = tokio::spawn(async move {
        let _permit = permit;
        let answers = tokio::net::lookup_host((name, 443)).await?;
        Ok::<Vec<_>, std::io::Error>(answers.map(|a| a.ip()).collect())
    });
    let addresses = timeout_at(deadline, lookup).await.ok()?.ok()?.ok()?;
    pick_public_ipv4(&addresses)
}

/// Per-proof transport state: the first request vets the DNS answers and pins
/// one address; later requests of the same proof to that host (GetMap after
/// capabilities, COG ranges) reuse that pin and its TLS connection instead of
/// resolving and handshaking again. Never shared between proofs.
#[derive(Default)]
pub(crate) struct Session(OnceCell<Pinned>);

#[derive(Clone)]
struct Pinned {
    host: String,
    address: SocketAddr,
    client: reqwest::Client,
}

impl Session {
    async fn pin(&self, host: &str, deadline: Instant) -> Option<Pinned> {
        if let Some(pinned) = self.0.get().filter(|p| p.host == host) {
            return Some(pinned.clone());
        }
        let address = SocketAddr::new(IpAddr::V4(resolve(host, deadline).await?), 443);
        let client = reqwest::Client::builder()
            .https_only(true)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            // Never decode bodies: size/identity checks apply to wire bytes, even
            // if another crate later enables reqwest's compression features.
            .no_gzip()
            .no_brotli()
            .no_deflate()
            .http1_only()
            .pool_max_idle_per_host(1)
            .resolve(host, address)
            .build()
            .ok()?;
        let pinned = Pinned {
            host: host.to_owned(),
            address,
            client,
        };
        let _ = self.0.set(pinned.clone());
        Some(pinned)
    }
}

/// Would the URL parser change the path or query the reference sends verbatim?
fn reencoded(parsed: &reqwest::Url, split: &super::Split<'_>) -> bool {
    parsed.path() != split.path
        || parsed.query() != (!split.query.is_empty()).then_some(split.query)
}

async fn fetch_response(
    session: &Session,
    url: &str,
    media: Media,
    limit: usize,
    advanced: Option<Advanced<'_>>,
    timeout: f64,
) -> Result<(Vec<u8>, Option<(u64, String)>), Fail> {
    let host = request_host(url, media, limit, advanced, timeout).ok_or_else(unavailable)?;
    // The request target must be sent exactly as the reference sends it; a
    // target the URL parser would re-encode takes the raw-target client.
    let parsed = reqwest::Url::parse(url).map_err(|_| unavailable())?;
    let split = urlsplit(url);
    let raw_target = reencoded(&parsed, &split);
    // The resolve() pin applies only to a DNS name. If the URL parser reads the
    // host as anything else (e.g. a numeric-looking label), refuse before any
    // request is sent rather than let the client connect to an unvetted address.
    if !matches!(parsed.host(), Some(url::Host::Domain(d)) if d.eq_ignore_ascii_case(&host)) {
        return Err(unavailable());
    }
    let _slot = REQUEST_SLOTS.try_acquire().map_err(|_| unavailable())?;
    let deadline = Instant::now() + Duration::from_secs_f64(timeout);
    let Pinned {
        address: pinned,
        client,
        ..
    } = session.pin(&host, deadline).await.ok_or_else(unavailable)?;
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(unavailable());
    }
    if raw_target {
        let target = if split.query.is_empty() {
            split.path.to_owned()
        } else {
            format!("{}?{}", split.path, split.query)
        };
        let range = (media == Media::Tiff).then(|| match advanced {
            Some(a) => format!("bytes={}-{}", a.first, a.last),
            None => format!("bytes=0-{}", limit - 1),
        });
        let accept = media_types(media).join(", ");
        let request = super::raw_target::Request {
            host: &host,
            pinned,
            target: &target,
            accept: &accept,
            range,
            if_match: advanced
                .and_then(|a| a.etag)
                .filter(|_| media == Media::Tiff),
        };
        return super::raw_target::fetch(
            request,
            media,
            limit,
            advanced,
            deadline,
            super::raw_target::tls_config(),
        )
        .await;
    }
    let mut request = client
        .get(parsed)
        .timeout(remaining)
        .header("Accept", media_types(media).join(", "))
        .header("Accept-Encoding", "identity")
        .header("User-Agent", "OpenVietGIS-restricted-provider/1");
    if media == Media::Tiff {
        request = match advanced {
            Some(a) => {
                let r = request.header("Range", format!("bytes={}-{}", a.first, a.last));
                match a.etag {
                    Some(tag) => r.header("If-Match", tag),
                    None => r,
                }
            }
            None => request.header("Range", format!("bytes=0-{}", limit - 1)),
        };
    }
    let mut response = timeout_at(deadline, request.send())
        .await
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())?;
    if response.remote_addr() != Some(pinned) {
        return Err(unavailable());
    }
    let checked = check_headers(
        response.status().as_u16(),
        response.headers(),
        media,
        limit,
        advanced,
    )
    .map_err(|_| unavailable())?;
    // `check_headers` already refused a declared length above `limit`.
    let mut payload = Vec::with_capacity(checked.declared.unwrap_or(0) as usize);
    while let Some(chunk) = timeout_at(deadline, response.chunk())
        .await
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())?
    {
        if payload.len() + chunk.len() > limit {
            return Err(unavailable());
        }
        payload.extend_from_slice(&chunk);
    }
    if Instant::now() >= deadline
        || payload.is_empty()
        || checked.declared.is_some_and(|d| payload.len() as u64 != d)
    {
        return Err(unavailable());
    }
    Ok((payload, checked.range))
}

/// `fetch_provider_bytes`; called from a blocking worker thread.
pub(crate) fn fetch_bytes(
    session: &Session,
    url: &str,
    media: Media,
    limit: usize,
) -> Result<Vec<u8>, Fail> {
    tokio::runtime::Handle::current()
        .block_on(fetch_response(
            session,
            url,
            media,
            limit,
            None,
            REQUEST_SECONDS,
        ))
        .map(|(payload, _)| payload)
}

/// `fetch_provider_range`; called from a blocking worker thread.
pub(crate) fn fetch_range(
    session: &Session,
    url: &str,
    first: u64,
    last: u64,
    etag: Option<&str>,
    total: Option<u64>,
    timeout: f64,
) -> Result<RangeResponse, Fail> {
    let limit =
        usize::try_from(last.saturating_sub(first).saturating_add(1)).map_err(|_| unavailable())?;
    let advanced = Advanced {
        first,
        last,
        etag,
        total,
    };
    let (data, range) = tokio::runtime::Handle::current().block_on(fetch_response(
        session,
        url,
        Media::Tiff,
        limit,
        Some(advanced),
        timeout,
    ))?;
    let (total, etag) = range.ok_or_else(unavailable)?;
    Ok(RangeResponse { data, total, etag })
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (k, v) in pairs {
            map.append(
                HeaderName::from_bytes(k.as_bytes()).unwrap(),
                HeaderValue::from_str(v).unwrap(),
            );
        }
        map
    }

    #[test]
    fn dns_answers_must_all_be_public_and_pin_ipv4() {
        let pick = |s: &[&str]| {
            pick_public_ipv4(&s.iter().map(|a| a.parse().unwrap()).collect::<Vec<_>>())
        };
        assert_eq!(
            pick(&["93.184.216.34", "8.8.8.8", "2606:2800:220:1::1"]),
            Some("8.8.8.8".parse().unwrap())
        );
        assert_eq!(pick(&["10.0.0.1", "8.8.8.8"]), None);
        for bad in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
            "192.0.2.1",
            "198.18.0.1",
            "::1",
            "::",
            "::ffff:8.8.8.8",
            "fe80::1",
            "fc00::1",
            "ff02::1",
            "2001:db8::1",
            "64:ff9b:1::1",
        ] {
            assert_eq!(pick(&["8.8.8.8", bad]), None, "{bad}");
        }
        assert_eq!(pick(&["2606:2800:220:1::1"]), None); // IPv6 only: nothing to pin
        assert_eq!(pick(&["192.0.0.9"]), Some("192.0.0.9".parse().unwrap()));
    }

    #[test]
    fn request_policy() {
        let ok = |u: &str| request_host(u, Media::Png, 10, None, 5.0);
        assert_eq!(
            ok("https://maps.example.org/a?x=1").as_deref(),
            Some("maps.example.org")
        );
        assert!(ok("https://maps.example.org:443/a").is_some());
        for bad in [
            "http://maps.example.org/a",
            "https://Maps.example.org/a",
            "https://maps.example.org:8443/a",
            "https://user@maps.example.org/a",
            "https://maps.example.org/a#f",
            "https://maps.example.org/a b",
            "https://[::1]/a",
            "https://maps.example.org",
        ] {
            assert!(ok(bad).is_none(), "{bad}");
        }
        assert!(request_host("https://m.example.org/a", Media::Png, 10, None, 5.1).is_none());
        assert!(request_host("https://m.example.org/a", Media::Png, 0, None, 5.0).is_none());
        let adv = Advanced {
            first: 0,
            last: 9,
            etag: None,
            total: None,
        };
        assert!(request_host("https://m.example.org/a", Media::Tiff, 10, Some(adv), 5.0).is_some());
        assert!(
            request_host("https://m.example.org/a?q", Media::Tiff, 10, Some(adv), 5.0).is_none()
        );
        assert!(request_host("https://m.example.org/a", Media::Tiff, 11, Some(adv), 5.0).is_none());
        let weak = Advanced {
            etag: Some("W/\"a\""),
            total: Some(10),
            ..adv
        };
        assert!(
            request_host("https://m.example.org/a", Media::Tiff, 10, Some(weak), 5.0).is_none()
        );
        assert!(
            !valid_hostname("localhost")
                && !valid_hostname("a-.example.org")
                && valid_hostname("a.b")
        );
    }

    #[test]
    fn response_policy_refuses_redirects_encodings_and_bad_ranges() {
        let png = [
            ("content-type", "image/png; charset=x"),
            ("content-length", "5"),
        ];
        assert!(check_headers(200, &headers(&png), Media::Png, 10, None).is_ok());
        let redirect = [
            ("content-type", "image/png"),
            ("location", "https://evil.example/"),
        ];
        assert!(check_headers(302, &headers(&redirect), Media::Png, 10, None).is_err());
        assert!(check_headers(200, &headers(&redirect), Media::Png, 10, None).is_err());
        for bad in [
            vec![("content-type", "text/html")],
            vec![("content-type", "image/png"), ("content-encoding", "gzip")],
            vec![("content-type", "image/png"), ("content-length", "11")],
            vec![("content-type", "image/png"), ("content-length", "+5")],
            vec![
                ("content-type", "image/png"),
                ("content-range", "bytes 0-1/2"),
            ],
            vec![("content-type", "image/png"), ("content-type", "image/png")],
        ] {
            assert!(
                check_headers(200, &headers(&bad), Media::Png, 10, None).is_err(),
                "{bad:?}"
            );
        }
        let whole = [
            ("content-type", "image/tiff"),
            ("content-length", "10"),
            ("content-range", "bytes 0-9/10"),
        ];
        assert_eq!(
            check_headers(206, &headers(&whole), Media::Tiff, 10, None)
                .unwrap()
                .range,
            Some((10, String::new()))
        );
        let partial = [
            ("content-type", "image/tiff"),
            ("content-length", "5"),
            ("content-range", "bytes 0-4/10"),
        ];
        assert!(check_headers(206, &headers(&partial), Media::Tiff, 10, None).is_err());
        assert!(check_headers(200, &headers(&whole), Media::Tiff, 10, None).is_err());
        let adv = Advanced {
            first: 0,
            last: 9,
            etag: Some("\"v1\""),
            total: Some(10),
        };
        let pinned = [
            ("content-type", "image/tiff"),
            ("content-length", "10"),
            ("content-range", "bytes 0-9/10"),
            ("etag", "\"v1\""),
        ];
        assert_eq!(
            check_headers(206, &headers(&pinned), Media::Tiff, 10, Some(adv))
                .unwrap()
                .range,
            Some((10, "\"v1\"".into()))
        );
        let changed = [
            ("content-type", "image/tiff"),
            ("content-length", "10"),
            ("content-range", "bytes 0-9/10"),
            ("etag", "\"v2\""),
        ];
        assert!(check_headers(206, &headers(&changed), Media::Tiff, 10, Some(adv)).is_err());
    }

    #[test]
    fn blocking_entry_points_fail_closed_before_network() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let (plain, unpinnable, range) = runtime.block_on(async {
            tokio::task::spawn_blocking(|| {
                let session = Session::default();
                (
                    fetch_bytes(&session, "http://maps.example.org/a", Media::Png, 10),
                    fetch_bytes(&session, "https://localhost/a", Media::Png, 10),
                    fetch_range(
                        &session,
                        "https://maps.example.org/a",
                        0,
                        9,
                        Some("W/\"x\""),
                        Some(10),
                        5.0,
                    ),
                )
            })
            .await
            .unwrap()
        });
        assert!(matches!(plain, Err(Fail::Domain(s, _)) if s.as_u16() == 502));
        assert!(matches!(unpinnable, Err(Fail::Domain(s, _)) if s.as_u16() == 502));
        assert!(range.is_err());
    }

    #[test]
    fn re_encoded_targets_take_the_raw_target_client() {
        let check = |url: &str| reencoded(&reqwest::Url::parse(url).unwrap(), &urlsplit(url));
        assert!(check("https://maps.example.org/a{b}"));
        assert!(check("https://maps.example.org/a?x=<1>"));
        assert!(!check("https://maps.example.org/a/b?x=1&y=2"));
        assert!(!check("https://maps.example.org/a%7Bb%7D"));
    }
}
