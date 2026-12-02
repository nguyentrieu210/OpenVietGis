//! The small slice of `urllib.parse` the workers rely on.
//!
//! shortcut: a URL containing whitespace or control characters is rejected outright
//! (urllib silently strips some of them); upgrade only if an operator needs that leniency.

use crate::fault::{value, R};

pub struct Split<'a> {
    pub scheme: String,
    pub netloc: &'a str,
    pub path: &'a str,
    pub query: &'a str,
    pub fragment: &'a str,
}

pub fn urlsplit(input: &str) -> Option<Split<'_>> {
    if input.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let (scheme, rest) = input.split_once(':')?;
    let mut scheme_chars = scheme.chars();
    let first = scheme_chars.next()?;
    if !first.is_ascii_alphabetic()
        || !scheme_chars.all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    {
        return None;
    }
    let (rest, fragment) = rest.split_once('#').unwrap_or((rest, ""));
    let (rest, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (netloc, path) = match rest.strip_prefix("//") {
        Some(after) => match after.find('/') {
            Some(index) => (&after[..index], &after[index..]),
            None => (after, ""),
        },
        None => ("", rest),
    };
    Some(Split {
        scheme: scheme.to_ascii_lowercase(),
        netloc,
        path,
        query,
        fragment,
    })
}

/// `urlsplit(...).hostname`: lower-cased host without userinfo or port.
pub fn hostname(netloc: &str) -> Option<String> {
    let hostinfo = netloc.rsplit_once('@').map_or(netloc, |(_, rest)| rest);
    let host = if let Some(bracketed) = hostinfo.strip_prefix('[') {
        bracketed.split_once(']')?.0
    } else {
        hostinfo.split_once(':').map_or(hostinfo, |(host, _)| host)
    };
    (!host.is_empty()).then(|| host.to_lowercase())
}

/// `https_url`: an explicit HTTPS URL without credentials, query or fragment.
/// Returns the value with trailing slashes removed.
pub fn https_url(input: &str) -> R<String> {
    let invalid = || value("Configure an explicit HTTPS URL without credentials/query/fragment");
    let parts = urlsplit(input).ok_or_else(invalid)?;
    if parts.scheme != "https"
        || hostname(parts.netloc).is_none()
        || parts.netloc.contains('@')
        || !parts.fragment.is_empty()
        || !parts.query.is_empty()
    {
        return Err(invalid());
    }
    Ok(input.trim_end_matches('/').to_owned())
}

/// `urllib.parse.quote_plus` for one query component.
pub fn quote_plus(text: &str) -> String {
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

/// `urllib.parse.urlencode` over string pairs, in the given order.
pub fn urlencode(pairs: &[(&str, String)]) -> String {
    pairs
        .iter()
        .map(|(key, val)| format!("{}={}", quote_plus(key), quote_plus(val)))
        .collect::<Vec<_>>()
        .join("&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_url_accepts_plain_and_trims_slashes() {
        assert_eq!(
            https_url("https://api.example.com/api/v1/").unwrap(),
            "https://api.example.com/api/v1"
        );
    }

    #[test]
    fn https_url_rejects_unsafe_forms() {
        for bad in [
            "http://a.example.com",
            "https://user:pw@a.example.com",
            "https://@a.example.com",
            "https://a.example.com/x?y=1",
            "https://a.example.com/x#f",
            "https:///path",
            "ftp://a.example.com",
            "https://a.example.com/ x",
            "not a url",
        ] {
            assert!(https_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn hostname_lowercases_and_drops_port_and_userinfo() {
        assert_eq!(
            hostname("User@Example.COM:8443").as_deref(),
            Some("example.com")
        );
        assert_eq!(hostname("[::1]:443").as_deref(), Some("::1"));
        assert_eq!(hostname(""), None);
    }

    #[test]
    fn urlencode_matches_cpython_quote_plus() {
        assert_eq!(
            urlencode(&[("after", "0".to_owned()), ("limit", "200".to_owned())]),
            "after=0&limit=200"
        );
        assert_eq!(quote_plus("a b/c~d\u{e9}"), "a+b%2Fc~d%C3%A9");
    }

    #[test]
    fn split_keeps_path_and_empty_query() {
        let parts = urlsplit("https://h.example.com/events?").unwrap();
        assert_eq!(
            (parts.netloc, parts.path, parts.query),
            ("h.example.com", "/events", "")
        );
    }
}
