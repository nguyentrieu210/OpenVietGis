//! UNVERIFIED: written without compiling or running.
//!
//! SPEC 090 SEC-003a: every shipped nginx gateway writes its access log through the
//! `access_token` redaction maps. The maps' own regexes are run here (`~*` becomes `(?i)`; the
//! Rust `regex` crate and PCRE agree on these leftmost-first patterns).

use regex::Regex;
use std::path::Path;

const GATEWAYS: [&str; 3] = [
    "infra/prod/nginx.conf",
    "infra/rust-platform/native-gateway.conf",
    "infra/rust-platform/tile-acl-gateway.conf",
];

fn repo_file(relative: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The regex and value of the one regex entry in the map block opened by `header`.
fn map_entry(conf: &str, header: &str) -> (Regex, String) {
    let block = conf
        .split(header)
        .nth(1)
        .unwrap_or_else(|| panic!("missing {header}"));
    let line = block
        .lines()
        .find(|line| line.trim_start().starts_with("\"~*"))
        .expect("regex entry");
    let quoted: Vec<&str> = line.split('"').collect();
    let pattern = quoted[1].trim_start_matches("~*");
    let regex = Regex::new(&format!("(?i){pattern}")).expect("valid regex");
    (regex, quoted[3].to_owned())
}

/// nginx's evaluation of a map entry: `$1`..`$9` from the match; `None` means the default.
fn apply(regex: &Regex, value: &str, input: &str) -> Option<String> {
    let captures = regex.captures(input)?;
    let mut out = String::new();
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek().and_then(|d| d.to_digit(10))) {
            ('$', Some(n)) => {
                chars.next();
                out.push_str(captures.get(n as usize).map_or("", |m| m.as_str()));
            }
            _ => out.push(c),
        }
    }
    Some(out)
}

#[test]
fn every_gateway_logs_access_tokens_redacted() {
    for file in GATEWAYS {
        let conf = repo_file(file);
        assert!(
            conf.contains("access_log /var/log/nginx/access.log ovg_redacted;"),
            "{file}"
        );
        assert!(
            conf.contains("'\"$ovg_log_request\" $status $body_bytes_sent '"),
            "{file}"
        );
        assert!(
            conf.contains("'\"$ovg_log_referer\" \"$http_user_agent\"'"),
            "{file}"
        );

        let (request, value) = map_entry(&conf, "map $request $ovg_log_request {");
        let logged = |line: &str| apply(&request, &value, line).unwrap_or_else(|| line.to_owned());
        assert_eq!(
            logged("GET /api/v1/o/ogc/wms?SERVICE=WMS&access_token=SECRET&LAYERS=a HTTP/1.1"),
            "GET /api/v1/o/ogc/wms?SERVICE=WMS&access_token=REDACTED HTTP/1.1",
            "{file}"
        );
        for hostile in [
            "GET /x?access_token=SECRET HTTP/1.1",
            "GET /x?ACCESS_TOKEN=SECRET HTTP/2.0",
            "GET /x?access%5Ftoken=SECRET HTTP/1.1",
            "GET /x?a=1&access_token=SECRET&access_token=SECRET HTTP/1.1",
            "GET /x?a b&access_token=SECRET c&access_token=SECRET HTTP/1.1",
            "GET /x?access_token=SECRET",
        ] {
            let line = logged(hostile);
            assert!(
                !line.contains("SECRET") && line.contains("=REDACTED"),
                "{file}: {hostile} -> {line}"
            );
        }
        for plain in [
            "GET /x?bbox=1,2,3,4&limit=10 HTTP/1.1",
            "GET /x?my_access_token_hint=1 HTTP/1.1",
        ] {
            assert_eq!(logged(plain), plain, "{file}");
        }

        let (referer, value) = map_entry(&conf, "map $http_referer $ovg_log_referer {");
        assert_eq!(
            apply(&referer, &value, "https://h/x?a=1&access_token=SECRET&b=2").as_deref(),
            Some("https://h/x?a=1&access_token=REDACTED"),
            "{file}"
        );
        assert_eq!(apply(&referer, &value, "https://h/x?a=1"), None, "{file}");
    }
}
