//! Native `tools/configure_keycloak_e2e_redirect.py` (`configure-keycloak-e2e-redirect`):
//! ensure the local Keycloak `openvietgis-web` client accepts the isolated E2E callback and
//! origin. Loopback `http://` only. Two guards keep an ssh tunnel to a loopback port from
//! silently editing a real Keycloak client: `OVG_ALLOW_KEYCLOAK_REDIRECT_EDIT=<realm>@<host:port>`
//! must name the target exactly, and the admin password comes from
//! OPENVIETGIS_E2E_KEYCLOAK_ADMIN_PASSWORD (never echoed); only the compose dev Keycloak
//! (127.0.0.1:18080 or localhost:18080, infra/dev/compose.identity.yaml) falls back to its
//! documented bootstrap password. The user defaults to OPENVIETGIS_E2E_KEYCLOAK_ADMIN_USER or
//! openvietgis-admin.
//!
//! shortcut: a non-string entry inside the client's redirectUris/webOrigins is dropped
//! when the lists are re-sorted (Keycloak only stores strings there).
//!
//! UNVERIFIED: not compiled or run.

use crate::args;
use crate::http_mini;
use ovg_pyjson::{dumps_with, parse, COMPACT_SORTED, J};
use std::time::Duration;

const REALM: &str = "openvietgis";
/// Port that infra/dev/compose.identity.yaml publishes Keycloak on (127.0.0.1 only).
const COMPOSE_KEYCLOAK_PORT: u16 = 18080;
const COMPOSE_ADMIN_PASSWORD: &str = "openvietgis-development-only";

/// `_local_url`: http scheme, exact loopback host with an explicit port, no userinfo and no
/// wildcard (same strictness as the WHATWG `URL` checks in `tools/native-dev-runtime.mjs`),
/// trailing slashes trimmed.
pub fn local_url(value: &str, label: &str) -> Result<String, String> {
    let fail = || {
        format!(
            "{label} must be an http loopback URL (127.0.0.1, localhost or [::1]) with an explicit port, without credentials or wildcards"
        )
    };
    // A wildcard in a Keycloak redirect/origin would trust more than the one local app.
    if value.contains(['*', '\\', '#', '%'])
        || value.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(fail());
    }
    let (scheme, rest) = value.split_once("://").ok_or_else(fail)?;
    let authority = rest.split(['/', '?']).next().unwrap_or("");
    if !scheme.eq_ignore_ascii_case("http") || authority.contains('@') {
        return Err(fail());
    }
    // IPv6 must be bracketed; an unbracketed host never contains ':' (so ::1:5173 fails).
    let (host_ok, port) = match authority.strip_prefix('[') {
        Some(inner) => {
            let (host, after) = inner.split_once(']').ok_or_else(fail)?;
            (host == "::1", after.strip_prefix(':'))
        }
        None => match authority.split_once(':') {
            Some((host, port)) => (is_loopback_name(host), Some(port)),
            None => (false, None),
        },
    };
    // Digits only: no sign, no whitespace, nonzero u16.
    let port_ok = port.is_some_and(|port| {
        !port.is_empty()
            && port.bytes().all(|byte| byte.is_ascii_digit())
            && port.parse::<u16>().is_ok_and(|port| port != 0)
    });
    if !host_ok || !port_ok {
        return Err(fail());
    }
    Ok(value.trim_end_matches('/').to_owned())
}

fn is_loopback_name(host: &str) -> bool {
    matches!(host.to_ascii_lowercase().as_str(), "127.0.0.1" | "localhost")
}

/// host:port of a URL accepted by local_url, lower-cased ([::1]:5173 keeps its brackets).
fn authority_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?']).next().unwrap_or("").to_ascii_lowercase()
}

/// The dev Keycloak published by the compose file: loopback name plus its fixed port.
fn is_compose_keycloak(base: &str) -> bool {
    let authority = authority_of(base);
    authority
        .strip_suffix(&format!(":{COMPOSE_KEYCLOAK_PORT}"))
        .is_some_and(is_loopback_name)
}

/// Editing a client needs OVG_ALLOW_KEYCLOAK_REDIRECT_EDIT=<realm>@<host:port> naming exactly
/// the target, so loopback alone (an ssh tunnel to a real server) never suffices.
pub fn assert_edit_confirmed(
    base: &str,
    get: &dyn Fn(&str) -> Option<String>,
) -> Result<(), String> {
    let expected = format!("{REALM}@{}", authority_of(base));
    if get("OVG_ALLOW_KEYCLOAK_REDIRECT_EDIT").as_deref() != Some(expected.as_str()) {
        return Err(format!(
            "Refusing to edit Keycloak client redirects: set OVG_ALLOW_KEYCLOAK_REDIRECT_EDIT={expected} to confirm this target"
        ));
    }
    Ok(())
}

/// Admin account for base; the password is required from the environment except for the
/// compose dev Keycloak. The returned error never contains a password.
pub fn admin_credentials(
    base: &str,
    get: &dyn Fn(&str) -> Option<String>,
) -> Result<(String, String), String> {
    let non_empty = |key: &str| get(key).filter(|value| !value.is_empty());
    let username = non_empty("OPENVIETGIS_E2E_KEYCLOAK_ADMIN_USER")
        .unwrap_or_else(|| "openvietgis-admin".to_owned());
    let password = match non_empty("OPENVIETGIS_E2E_KEYCLOAK_ADMIN_PASSWORD") {
        Some(password) => password,
        None if is_compose_keycloak(base) => COMPOSE_ADMIN_PASSWORD.to_owned(),
        None => {
            return Err(
                "OPENVIETGIS_E2E_KEYCLOAK_ADMIN_PASSWORD is required for this Keycloak target"
                    .to_owned(),
            )
        }
    };
    Ok((username, password))
}

/// `urllib.parse.quote_plus` for form values.
fn form_quote(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => {
                out.push(byte as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn string_list(record: &J, key: &str) -> Vec<String> {
    record
        .get(key)
        .and_then(J::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn set_key(record: &mut J, key: &str, value: J) {
    if let J::Obj(entries) = record {
        match entries.iter_mut().find(|(name, _)| name == key) {
            Some((_, slot)) => *slot = value,
            None => entries.push((key.to_owned(), value)),
        }
    }
}

/// Add `value` to the string list at `key`, de-duplicated and sorted (`sorted(set(...))`).
pub fn add_sorted_unique(record: &mut J, key: &str, value: &str) {
    let mut items = string_list(record, key);
    if !items.iter().any(|item| item == value) {
        items.push(value.to_owned());
    }
    items.sort();
    items.dedup();
    set_key(record, key, J::Arr(items.iter().map(|s| J::s(s)).collect()));
}

fn ok_json(response: http_mini::Response) -> Result<J, String> {
    if !response.is_success() {
        return Err(format!("HTTP status {}", response.status));
    }
    parse(&response.text())
}

fn configure_once(
    base: &str,
    redirect: &str,
    origin: &str,
    username: &str,
    password: &str,
) -> Result<(), String> {
    let timeout = Duration::from_secs(5);
    let form = format!(
        "client_id=admin-cli&username={}&password={}&grant_type=password",
        form_quote(username),
        form_quote(password)
    );
    let token = ok_json(http_mini::request(
        "POST",
        &format!("{base}/realms/master/protocol/openid-connect/token"),
        &[("Content-Type", "application/x-www-form-urlencoded")],
        Some(form.as_bytes()),
        timeout,
    )?)?
    .get("access_token")
    .and_then(J::as_str)
    .map(str::to_owned)
    .ok_or_else(|| "KeyError: access_token".to_owned())?;
    let bearer = format!("Bearer {token}");
    let auth = [("Authorization", bearer.as_str())];
    let clients = ok_json(http_mini::request(
        "GET",
        &format!("{base}/admin/realms/openvietgis/clients?clientId=openvietgis-web"),
        &auth,
        None,
        timeout,
    )?)?;
    let [record] = clients.as_array().map(Vec::as_slice).unwrap_or(&[]) else {
        return Err("expected exactly one openvietgis-web client".to_owned());
    };
    let mut record = record.clone();
    add_sorted_unique(&mut record, "redirectUris", redirect);
    add_sorted_unique(&mut record, "webOrigins", origin);
    let id = record
        .get("id")
        .and_then(J::as_str)
        .ok_or_else(|| "KeyError: id".to_owned())?
        .to_owned();
    let body = dumps_with(&record, COMPACT_SORTED);
    let headers = [
        ("Authorization", bearer.as_str()),
        ("Content-Type", "application/json"),
    ];
    let update = http_mini::request(
        "PUT",
        &format!("{base}/admin/realms/openvietgis/clients/{id}"),
        &headers,
        Some(body.as_bytes()),
        timeout,
    )?;
    if update.is_success() {
        Ok(())
    } else {
        Err(format!("HTTP status {}", update.status))
    }
}

fn configure(base_url: &str, redirect_uri: &str, web_origin: &str) -> Result<(), String> {
    let base = local_url(base_url, "base_url")?;
    let redirect = local_url(redirect_uri, "redirect_uri")?;
    let origin = local_url(web_origin, "web_origin")?;
    let get = |key: &str| std::env::var(key).ok();
    assert_edit_confirmed(&base, &get)?;
    let (username, password) = admin_credentials(&base, &get)?;
    let mut last_error = String::new();
    for _ in 0..60 {
        match configure_once(&base, &redirect, &origin, &username, &password) {
            Ok(()) => {
                println!("Local Keycloak E2E redirect/origin verified.");
                return Ok(());
            }
            Err(error) => {
                last_error = error;
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    }
    Err(format!(
        "local Keycloak did not become configurable (last error: {last_error})"
    ))
}

pub fn run(rest: &[String]) -> i32 {
    let parsed = match args::parse(rest, &["base-url", "redirect-uri", "web-origin"], &[]) {
        Ok(parsed) if parsed.positional.is_empty() => parsed,
        Ok(_) => {
            eprintln!("error: unrecognized arguments");
            return 2;
        }
        Err(error) => {
            eprintln!("error: {error}");
            return 2;
        }
    };
    let (redirect, origin) = match (parsed.req("redirect-uri"), parsed.req("web-origin")) {
        (Ok(redirect), Ok(origin)) => (redirect, origin),
        (Err(error), _) | (_, Err(error)) => {
            eprintln!("error: {error}");
            return 2;
        }
    };
    let base = parsed.opt("base-url").unwrap_or("http://127.0.0.1:18080");
    match configure(base, redirect, origin) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("RuntimeError: {error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_http_urls_are_accepted() {
        assert_eq!(
            local_url("http://localhost:5173/", "x").unwrap(),
            "http://localhost:5173"
        );
        for bad in [
            "https://localhost:5173",
            "http://example.com:5173",
            "http://localhost.evil.test:5173",
            "http://user@evil.test:5173",
            "localhost",
        ] {
            let error = local_url(bad, "redirect_uri").unwrap_err();
            assert!(error.starts_with("redirect_uri must be an http loopback URL"), "{bad}");
        }
    }

    #[test]
    fn malformed_ipv6_and_port_spellings_are_refused() {
        for bad in [
            "http://::1:5173",
            "http://::1",
            "http://[::1]5173",
            "http://[::1]:+5173",
            "http://localhost:+5173",
            "http://localhost:-1",
            "http://localhost:5173x",
            "http://localhost:0x1F90",
            "http://127.0.0.1:65536",
            "http://127.0.0.1:00",
            "http://[::1:5173",
            "http://[127.0.0.1]:5173",
            "http://[localhost]:5173",
        ] {
            assert!(local_url(bad, "x").is_err(), "{bad}");
        }
        assert_eq!(local_url("http://[::1]:5173", "x").unwrap(), "http://[::1]:5173");
    }

    #[test]
    fn redirect_edit_needs_the_exact_realm_and_target_confirmation() {
        let base = "http://127.0.0.1:18080";
        let with = |value: &'static str| {
            move |key: &str| (key == "OVG_ALLOW_KEYCLOAK_REDIRECT_EDIT").then(|| value.to_owned())
        };
        let none = |_: &str| -> Option<String> { None };
        assert!(assert_edit_confirmed(base, &none)
            .unwrap_err()
            .contains("OVG_ALLOW_KEYCLOAK_REDIRECT_EDIT=openvietgis@127.0.0.1:18080"));
        for wrong in [
            "",
            "openvietgis",
            "openvietgis@localhost:18080",
            "master@127.0.0.1:18080",
            "openvietgis@127.0.0.1:18081",
        ] {
            assert!(assert_edit_confirmed(base, &with(wrong)).is_err(), "{wrong}");
        }
        assert_edit_confirmed(base, &with("openvietgis@127.0.0.1:18080")).unwrap();
        // an ssh tunnel on another loopback port needs its own, exact confirmation
        assert!(
            assert_edit_confirmed("http://127.0.0.1:18443", &with("openvietgis@127.0.0.1:18080"))
                .is_err()
        );
        assert_edit_confirmed("http://[::1]:18443", &with("openvietgis@[::1]:18443")).unwrap();
    }

    #[test]
    fn admin_password_is_required_except_for_the_compose_dev_keycloak() {
        let with_password = |key: &str| {
            (key == "OPENVIETGIS_E2E_KEYCLOAK_ADMIN_PASSWORD").then(|| "s3cret-value".to_owned())
        };
        let none = |_: &str| -> Option<String> { None };
        assert_eq!(
            admin_credentials("http://127.0.0.1:18080", &none).unwrap(),
            (
                "openvietgis-admin".to_owned(),
                "openvietgis-development-only".to_owned()
            )
        );
        assert_eq!(
            admin_credentials("http://localhost:18080", &none).unwrap().1,
            "openvietgis-development-only"
        );
        for base in [
            "http://127.0.0.1:18443",
            "http://localhost:8080",
            "http://[::1]:18080",
        ] {
            let error = admin_credentials(base, &none).unwrap_err();
            assert!(
                error.contains("OPENVIETGIS_E2E_KEYCLOAK_ADMIN_PASSWORD is required"),
                "{base}"
            );
        }
        let (_, password) = admin_credentials("http://127.0.0.1:18443", &with_password).unwrap();
        assert_eq!(password, "s3cret-value");
        let error = admin_credentials("http://127.0.0.1:18443", &none).unwrap_err();
        assert!(!error.contains("s3cret-value") && !error.contains("development-only"));
    }

    #[test]
    fn userinfo_wildcards_and_missing_ports_are_refused() {
        for bad in [
            "http://user@127.0.0.1:1/cb",
            "http://evil@127.0.0.1:1/cb",
            "http://:pw@localhost:5173",
            "http://@localhost:5173",
            "http://localhost@evil.test:5173",
            "http://127.0.0.1/cb",
            "http://localhost",
            "http://localhost:",
            "http://localhost:0",
            "http://localhost:99999",
            "http://localhost:5173/*",
            "http://localhost:*",
            "http://*.localhost:5173",
            "http://127.0.0.1:5173/cb#frag",
            "http://localhost:5173\\@evil.test",
            "http://localhost:5173/a b",
            "http://127.0.0.1.evil.test:5173",
            "http://[::1]",
            "http://[::2]:5173",
        ] {
            assert!(local_url(bad, "x").is_err(), "{bad}");
        }
        for good in [
            "http://127.0.0.1:18080",
            "http://LOCALHOST:5173/cb",
            "http://[::1]:5173/cb/",
        ] {
            assert!(local_url(good, "x").is_ok(), "{good}");
        }
    }

    #[test]
    fn redirect_lists_are_merged_sorted_and_deduplicated() {
        let mut record = parse(r#"{"id":"c1","redirectUris":["http://b/","http://a/"]}"#).unwrap();
        add_sorted_unique(&mut record, "redirectUris", "http://a/");
        add_sorted_unique(&mut record, "redirectUris", "http://127.0.0.1:5000/cb");
        add_sorted_unique(&mut record, "webOrigins", "http://127.0.0.1:5000");
        assert_eq!(
            dumps_with(&record, COMPACT_SORTED),
            r#"{"id":"c1","redirectUris":["http://127.0.0.1:5000/cb","http://a/","http://b/"],"webOrigins":["http://127.0.0.1:5000"]}"#
        );
    }

    #[test]
    fn form_values_are_quoted_like_quote_plus() {
        assert_eq!(form_quote("a b&c=d~"), "a+b%26c%3Dd~");
    }
}
