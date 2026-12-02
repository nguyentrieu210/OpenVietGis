//! Public-destination checks for webhook delivery (SSRF boundary).
//!
//! The Python worker allowed a destination only if every DNS answer was a global unicast
//! address, then pinned one public IPv4 address with hostname-validated TLS. This module
//! keeps that rule: the IPv6 acceptance set is global unicast `2000::/3` minus the special
//! blocks CPython's `is_private` lists, *including* its IANA-global exceptions inside
//! 2001::/23 (2001:1::1, 2001:1::2, 2001:3::/32, 2001:4:112::/48, 2001:20::/28, 2001:30::/28),
//! which CPython accepts. The one deliberate difference is fec0::/10 (deprecated site-local),
//! which CPython accepts and this refuses. IPv4 denies every special-purpose block CPython's
//! `is_private` lists (plus 192.0.0.0/24 as a whole).

use crate::fault::{value, Fault, R};
use crate::url::{hostname, https_url, urlsplit};
use regex::Regex;
use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs};

pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            !(o[0] == 0
                || o[0] == 10
                || o[0] == 127
                || (o[0] == 100 && (64..=127).contains(&o[1]))
                || (o[0] == 169 && o[1] == 254)
                || (o[0] == 172 && (16..=31).contains(&o[1]))
                || (o[0] == 192 && o[1] == 0 && (o[2] == 0 || o[2] == 2))
                || (o[0] == 192 && o[1] == 168)
                || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
                || (o[0] == 198 && o[1] == 51 && o[2] == 100)
                || (o[0] == 203 && o[1] == 0 && o[2] == 113)
                // 224.0.0.0/4 multicast, 240.0.0.0/4 reserved and the limited broadcast.
                || o[0] >= 224)
        }
        IpAddr::V6(v6) => {
            if v6.to_ipv4_mapped().is_some() {
                return false;
            }
            let s = v6.segments();
            let in_2001_23 = s[0] == 0x2001 && s[1] < 0x0200;
            let iana_global = s[0] == 0x2001
                && ((s[1] == 0x0001 && s[2..7].iter().all(|x| *x == 0) && matches!(s[7], 1 | 2))
                    || s[1] == 0x0003
                    || (s[1] == 0x0004 && s[2] == 0x0112)
                    || (0x0020..=0x003f).contains(&s[1]));
            (s[0] & 0xe000) == 0x2000
                && (!in_2001_23 || iana_global)
                && !(s[0] == 0x2001 && s[1] == 0x0db8)
                && s[0] != 0x2002
                && !(s[0] == 0x3fff && s[1] < 0x1000)
        }
    }
}

/// Resolve `host` to its IP addresses (port 443, any family).
pub fn system_resolver(host: &str) -> std::io::Result<Vec<IpAddr>> {
    Ok((host, 443u16)
        .to_socket_addrs()?
        .map(|addr| addr.ip())
        .collect())
}

fn dns_hostname_ok(host: &str) -> bool {
    Regex::new(r"^(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?[.])+[a-z]{2,63}$")
        .map(|pattern| pattern.is_match(host))
        .unwrap_or(false)
}

/// `(host, pinned public IPv4, request path)` for a receiver URL, or a `ValueError`.
pub fn public_target(
    url: &str,
    resolve: &dyn Fn(&str) -> std::io::Result<Vec<IpAddr>>,
) -> R<(String, Ipv4Addr, String)> {
    let normalised = https_url(url)?;
    let parts = urlsplit(&normalised).ok_or_else(|| value("invalid webhook URL"))?;
    let host = hostname(parts.netloc).unwrap_or_default();
    if parts.netloc != host || !dns_hostname_ok(&host) {
        return Err(value(
            "webhook target must use a public DNS hostname and default HTTPS port",
        ));
    }
    let answers = resolve(&host).map_err(|error| Fault::Os(format!("dns: {error}")))?;
    let mut candidates: BTreeSet<String> = BTreeSet::new();
    for ip in answers {
        if !is_public_ip(ip) {
            return Err(value("non-public webhook address"));
        }
        if let IpAddr::V4(v4) = ip {
            candidates.insert(v4.to_string());
        }
    }
    // CPython sorted the textual addresses; keep that choice for identical pinning.
    let chosen = candidates
        .into_iter()
        .next()
        .ok_or_else(|| value("no public IPv4 webhook address"))?;
    let ip: Ipv4Addr = chosen
        .parse()
        .map_err(|_| value("no public IPv4 webhook address"))?;
    let path = if parts.path.is_empty() {
        "/"
    } else {
        parts.path
    };
    Ok((host, ip, path.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ips(items: &[&str]) -> Vec<IpAddr> {
        items.iter().map(|s| s.parse().unwrap()).collect()
    }

    fn fixed(items: &'static [&'static str]) -> impl Fn(&str) -> std::io::Result<Vec<IpAddr>> {
        move |_| Ok(ips(items))
    }

    #[test]
    fn special_purpose_addresses_are_not_public() {
        for bad in [
            "0.0.0.0",
            "10.1.2.3",
            "100.64.0.1",
            "127.0.0.1",
            "169.254.169.254",
            "172.16.0.1",
            "172.31.255.255",
            "192.0.0.8",
            "192.0.2.1",
            "192.168.1.1",
            "198.18.0.1",
            "198.51.100.7",
            "203.0.113.9",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "fe80::1",
            "fc00::1",
            "::ffff:8.8.8.8",
            "2001:db8::1",
            "2001::1",
            "2001:2::1",
            "2001:10::1",
            "fec0::1",
            "2002::1",
            "64:ff9b::808:808",
        ] {
            assert!(!is_public_ip(bad.parse().unwrap()), "{bad}");
        }
    }

    #[test]
    fn global_unicast_addresses_are_public() {
        for good in [
            "8.8.8.8",
            "1.1.1.1",
            "172.32.0.1",
            "100.128.0.1",
            "2606:4700:4700::1111",
            "2001:1::1",
            "2001:3::1",
            "2001:4:112::1",
            "2001:20::1",
            "2001:3f::1",
        ] {
            assert!(is_public_ip(good.parse().unwrap()), "{good}");
        }
    }

    #[test]
    fn mixed_public_and_private_dns_answers_are_denied() {
        let resolver = fixed(&["8.8.8.8", "127.0.0.1"]);
        assert!(public_target("https://webhooks.example.com/events", &resolver).is_err());
    }

    #[test]
    fn public_target_pins_the_textually_first_ipv4_and_keeps_path() {
        let resolver = fixed(&["8.8.8.8", "104.16.0.1", "2606:4700:4700::1111"]);
        let (host, ip, path) =
            public_target("https://webhooks.example.com/events", &resolver).unwrap();
        assert_eq!(
            (host.as_str(), ip.to_string().as_str(), path.as_str()),
            ("webhooks.example.com", "104.16.0.1", "/events")
        );
        let root = public_target("https://webhooks.example.com", &resolver).unwrap();
        assert_eq!(root.2, "/");
    }

    #[test]
    fn only_ipv6_answers_are_rejected_and_odd_hosts_refused() {
        let v6_only = fixed(&["2606:4700:4700::1111"]);
        assert!(public_target("https://webhooks.example.com/x", &v6_only).is_err());
        let resolver = fixed(&["8.8.8.8"]);
        for bad in [
            "https://localhost/x",
            "https://webhooks.example.com:8443/x",
            "https://Webhooks.Example.com/x",
            "https://8.8.8.8/x",
            "http://webhooks.example.com/x",
        ] {
            assert!(public_target(bad, &resolver).is_err(), "{bad}");
        }
    }
}
