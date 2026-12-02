//! Forwarded-header trust for the Rust API (SPEC 085, UNVERIFIED: not compiled or run).
//!
//! Reference: FastAPI behind uvicorn honours `X-Forwarded-For/Proto` only when the TCP peer is in
//! `FORWARDED_ALLOW_IPS` (default `127.0.0.1`). The same rule applies here: a forwarded header is
//! read only when the connecting peer is a configured trusted proxy. Cookie `Secure` and the
//! public origin come from configuration, never from request headers. This module is the single
//! place allowed to read `x-forwarded-*` / `x-real-ip` (pinned by `tests/spec085_forwarded_trust.rs`).

use std::net::IpAddr;

use axum::http::HeaderMap;

/// Trusted proxy addresses and networks (`OPENVIETGIS_TRUSTED_PROXIES`, comma separated).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrustedProxies(Vec<(IpAddr, u8)>);

impl TrustedProxies {
    /// Default: only a proxy on the same host (uvicorn's default).
    #[must_use]
    pub fn loopback() -> Self {
        Self::parse("127.0.0.0/8,::1")
    }

    /// Parse IPs or CIDRs. An invalid entry is dropped, so a typo trusts less, never more.
    #[must_use]
    pub fn parse(list: &str) -> Self {
        let entries = list
            .split(',')
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
            .filter_map(|entry| {
                let (address, prefix) = match entry.split_once('/') {
                    Some((address, prefix)) => (address, Some(prefix.parse::<u8>().ok()?)),
                    None => (entry, None),
                };
                let address = address.parse::<IpAddr>().ok()?.to_canonical();
                let max = if address.is_ipv4() { 32 } else { 128 };
                let prefix = prefix.unwrap_or(max);
                (prefix <= max).then_some((address, prefix))
            })
            .collect();
        Self(entries)
    }

    #[must_use]
    pub fn contains(&self, ip: IpAddr) -> bool {
        let ip = ip.to_canonical();
        self.0.iter().any(|(network, prefix)| match (network, ip) {
            (IpAddr::V4(network), IpAddr::V4(ip)) => {
                let mask = u32::MAX.checked_shl(32 - u32::from(*prefix)).unwrap_or(0);
                u32::from(*network) & mask == u32::from(ip) & mask
            }
            (IpAddr::V6(network), IpAddr::V6(ip)) => {
                let mask = u128::MAX.checked_shl(128 - u32::from(*prefix)).unwrap_or(0);
                u128::from(*network) & mask == u128::from(ip) & mask
            }
            _ => false,
        })
    }
}

impl Default for TrustedProxies {
    fn default() -> Self {
        Self::loopback()
    }
}

/// Rightmost header value, trimmed: the hop appended by the nearest proxy.
fn last_token(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(name)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .rfind(|token| !token.is_empty())
        .map(str::to_owned)
}

/// Client address for audit and rate limiting. A direct (untrusted) peer is returned as is and
/// its `X-Forwarded-For` is ignored; a trusted proxy lets the chain be walked from the right to
/// the first address that is not itself a trusted proxy. A malformed chain falls back to the peer.
#[must_use]
pub fn client_ip(
    peer: Option<IpAddr>,
    headers: &HeaderMap,
    trusted: &TrustedProxies,
) -> Option<IpAddr> {
    let peer = peer?.to_canonical();
    if !trusted.contains(peer) {
        return Some(peer);
    }
    let hops: Vec<&str> = headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .collect();
    for hop in hops.into_iter().rev() {
        match hop.parse::<IpAddr>() {
            Ok(ip) if trusted.contains(ip) => {}
            Ok(ip) => return Some(ip.to_canonical()),
            Err(_) => return Some(peer),
        }
    }
    Some(peer)
}

/// Request scheme: `https` only when a trusted proxy says so. Used for URLs echoed to clients;
/// cookie `Secure` is configuration (`OPENVIETGIS_SESSION_COOKIE_SECURE`), not a header.
#[must_use]
pub fn request_scheme(
    peer: Option<IpAddr>,
    headers: &HeaderMap,
    trusted: &TrustedProxies,
) -> &'static str {
    let from_trusted_proxy = peer.is_some_and(|peer| trusted.contains(peer));
    let https = last_token(headers, "x-forwarded-proto")
        .is_some_and(|proto| proto.eq_ignore_ascii_case("https"));
    if from_trusted_proxy && https {
        "https"
    } else {
        "http"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn ip(text: &str) -> IpAddr {
        text.parse().expect("ip")
    }

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.append(*name, HeaderValue::from_str(value).expect("header"));
        }
        map
    }

    #[test]
    fn parse_accepts_ips_and_cidrs_and_drops_invalid_entries() {
        let trusted = TrustedProxies::parse("10.1.2.3, 172.29.85.0/24, ::1, bogus, 10.0.0.0/40");
        assert!(trusted.contains(ip("10.1.2.3")));
        assert!(trusted.contains(ip("172.29.85.200")));
        assert!(trusted.contains(ip("::1")));
        assert!(!trusted.contains(ip("172.29.86.1")));
        assert!(!trusted.contains(ip("10.0.0.1")));
        assert!(TrustedProxies::parse("").0.is_empty());
    }

    #[test]
    fn default_trusts_only_loopback() {
        let trusted = TrustedProxies::default();
        assert!(trusted.contains(ip("127.0.0.1")));
        assert!(trusted.contains(ip("::ffff:127.0.0.1")));
        assert!(!trusted.contains(ip("10.0.0.5")));
        assert!(!trusted.contains(ip("192.168.1.10")));
    }

    #[test]
    fn zero_prefix_trusts_everything_of_that_family_only_when_configured() {
        let trusted = TrustedProxies::parse("0.0.0.0/0");
        assert!(trusted.contains(ip("203.0.113.9")));
        assert!(!trusted.contains(ip("2001:db8::1")));
    }

    #[test]
    fn untrusted_peer_cannot_set_the_client_address_or_scheme() {
        let trusted = TrustedProxies::default();
        let spoof = headers(&[
            ("x-forwarded-for", "198.51.100.7"),
            ("x-forwarded-proto", "https"),
        ]);
        let peer = Some(ip("203.0.113.9"));
        assert_eq!(client_ip(peer, &spoof, &trusted), peer);
        assert_eq!(request_scheme(peer, &spoof, &trusted), "http");
        assert_eq!(request_scheme(None, &spoof, &trusted), "http");
        assert_eq!(client_ip(None, &spoof, &trusted), None);
    }

    #[test]
    fn trusted_proxy_chain_is_walked_from_the_right() {
        let trusted = TrustedProxies::parse("127.0.0.1, 10.0.0.2");
        // The client prepends a forged hop; the nearest untrusted address still wins.
        let chain = headers(&[("x-forwarded-for", "9.9.9.9, 198.51.100.7, 10.0.0.2")]);
        assert_eq!(
            client_ip(Some(ip("127.0.0.1")), &chain, &trusted),
            Some(ip("198.51.100.7"))
        );
        let plain = headers(&[("x-forwarded-for", "198.51.100.7")]);
        assert_eq!(
            client_ip(Some(ip("127.0.0.1")), &plain, &trusted),
            Some(ip("198.51.100.7"))
        );
    }

    #[test]
    fn malformed_or_missing_chain_falls_back_to_the_proxy_peer() {
        let trusted = TrustedProxies::default();
        let peer = Some(ip("127.0.0.1"));
        let garbage = headers(&[("x-forwarded-for", "not-an-ip")]);
        assert_eq!(client_ip(peer, &garbage, &trusted), peer);
        assert_eq!(client_ip(peer, &HeaderMap::new(), &trusted), peer);
    }

    #[test]
    fn trusted_proxy_can_declare_https_and_the_nearest_value_wins() {
        let trusted = TrustedProxies::default();
        let peer = Some(ip("127.0.0.1"));
        let https = headers(&[("x-forwarded-proto", "https")]);
        assert_eq!(request_scheme(peer, &https, &trusted), "https");
        let forged = headers(&[("x-forwarded-proto", "https, http")]);
        assert_eq!(request_scheme(peer, &forged, &trusted), "http");
        assert_eq!(request_scheme(peer, &HeaderMap::new(), &trusted), "http");
    }
}
