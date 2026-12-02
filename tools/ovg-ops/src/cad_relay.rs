//! UNVERIFIED: not compiled or run.
//!
//! Native `infra/cad-relay/serve-test.py` and `stage-test.py`: a loopback-only static smoke-test
//! server that adds the restrictive CAD-origin headers, and the stager that prepares a pinned
//! synthetic relay directory (never published automatically). The relay assets (`relay.*`,
//! `release.sha256`) are read from `OVG_CAD_RELAY_DIR`, else `<repo root>/infra/cad-relay`,
//! because a binary has no script directory to anchor on.
//!
//! shortcut: the server sends neither `Date` nor `Last-Modified` and ignores conditional
//! requests (the Python handler honoured `If-Modified-Since`); every response is
//! `Cache-Control: no-store`, so nothing depends on them. Upgrade if a client needs them.

use crate::args;
use crate::fsutil::repo_root;
use ovg_pyjson::{self as pyjson, J};
use regex::Regex;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

type Res<T> = Result<T, String>;

fn is_loopback_origin(origin: &str) -> bool {
    Regex::new(r"^http://127\.0\.0\.1:[1-9][0-9]{0,4}$").is_ok_and(|re| re.is_match(origin))
}

fn csp(origin: &str) -> String {
    format!(
        "default-src 'none'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; connect-src 'self'; worker-src 'self' blob:; frame-src 'self'; frame-ancestors 'self' {origin}; form-action 'none'; object-src 'none'; base-uri 'none'"
    )
}

// ---------------------------------------------------------------- serve-test

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `SimpleHTTPRequestHandler.translate_path`: query/fragment dropped, `..`, `.` and drive or
/// separator tricks never leave `root`.
fn translate_path(root: &Path, target: &str) -> PathBuf {
    let path = target.split('?').next().unwrap_or("");
    let path = path.split('#').next().unwrap_or("");
    let trailing = path.trim_end().ends_with('/');
    let decoded = percent_decode(path);
    let mut stack: Vec<&str> = Vec::new();
    for part in decoded.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                stack.pop();
            }
            word => stack.push(word),
        }
    }
    let mut out = root.to_path_buf();
    for word in stack {
        if word.contains(['\\', ':', '\0']) {
            continue;
        }
        out.push(word);
    }
    if trailing {
        out.push("");
    }
    out
}

fn content_type(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" | "cjs" => "text/javascript",
        "json" | "map" | "webmanifest" => "application/json",
        "wasm" => "application/wasm",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/vnd.microsoft.icon",
        "txt" | "sh" => "text/plain",
        "xml" => "application/xml",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

fn write_response(
    stream: &mut TcpStream,
    csp: &str,
    status: (u16, &str),
    headers: &[(&str, String)],
    body: &[u8],
    head_only: bool,
) {
    let mut out = format!("HTTP/1.0 {} {}\r\n", status.0, status.1);
    for (name, value) in headers {
        out.push_str(&format!("{name}: {value}\r\n"));
    }
    out.push_str(&format!("Content-Length: {}\r\n", body.len()));
    // The Python `end_headers` override appends these to every response, errors included.
    out.push_str(&format!("Content-Security-Policy: {csp}\r\n"));
    out.push_str("Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n\r\n");
    let _ = stream.write_all(out.as_bytes());
    if !head_only {
        let _ = stream.write_all(body);
    }
}

fn send_error(
    stream: &mut TcpStream,
    csp: &str,
    code: u16,
    reason: &str,
    message: &str,
    head: bool,
) {
    let body = format!(
        "<!DOCTYPE HTML>\n<html lang=\"en\">\n    <head>\n        <meta charset=\"utf-8\">\n        <title>Error response</title>\n    </head>\n    <body>\n        <h1>Error response</h1>\n        <p>Error code: {code}</p>\n        <p>Message: {message}.</p>\n    </body>\n</html>\n"
    );
    write_response(
        stream,
        csp,
        (code, reason),
        &[("Content-Type", "text/html;charset=utf-8".to_owned())],
        body.as_bytes(),
        head,
    );
}

fn handle(mut stream: TcpStream, root: &Path, csp: &str) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let mut request = String::new();
    {
        let mut reader = BufReader::new((&stream).take(65_536));
        if reader.read_line(&mut request).unwrap_or(0) == 0 {
            return;
        }
        // Headers are not used; drain them so the client sees a clean close.
        let mut header = String::new();
        while reader.read_line(&mut header).unwrap_or(0) > 2 {
            header.clear();
        }
    }
    let parts: Vec<&str> = request.split_whitespace().collect();
    let [method, target, _version] = parts[..] else {
        return send_error(
            &mut stream,
            csp,
            400,
            "Bad Request",
            "Bad request syntax",
            false,
        );
    };
    let head = method == "HEAD";
    if method != "GET" && !head {
        let message = format!("Unsupported method ('{method}')");
        return send_error(&mut stream, csp, 501, "Not Implemented", &message, false);
    }
    let mut path = translate_path(root, target);
    let url_path = target.split(['?', '#']).next().unwrap_or("");
    if path.is_dir() {
        if !url_path.ends_with('/') {
            let query = target
                .split_once('?')
                .map_or(String::new(), |(_, q)| format!("?{q}"));
            let location = format!("{url_path}/{query}");
            return write_response(
                &mut stream,
                csp,
                (301, "Moved Permanently"),
                &[("Location", location)],
                b"",
                head,
            );
        }
        // `list_directory` is overridden to 404: only an index file is ever served.
        match ["index.html", "index.htm"]
            .iter()
            .map(|n| path.join(n))
            .find(|p| p.is_file())
        {
            Some(index) => path = index,
            None => return send_error(&mut stream, csp, 404, "Not Found", "File not found", head),
        }
    }
    let served = if path.to_string_lossy().ends_with(['/', '\\']) {
        None
    } else {
        fs::read(&path).ok()
    };
    match served {
        Some(body) => write_response(
            &mut stream,
            csp,
            (200, "OK"),
            &[("Content-Type", content_type(&path).to_owned())],
            &body,
            head,
        ),
        None => send_error(&mut stream, csp, 404, "Not Found", "File not found", head),
    }
}

/// Serve `root` on `listener` forever, one thread per connection (`ThreadingHTTPServer`).
pub fn serve(listener: TcpListener, root: PathBuf, parent_origin: &str) {
    let (root, csp) = (Arc::new(root), Arc::new(csp(parent_origin)));
    for stream in listener.incoming().flatten() {
        let (root, csp) = (Arc::clone(&root), Arc::clone(&csp));
        std::thread::spawn(move || handle(stream, &root, &csp));
    }
}

/// `infra/cad-relay/serve-test.py ROOT PORT PARENT_ORIGIN`
pub fn serve_test(rest: &[String]) -> i32 {
    let parsed = match args::parse(rest, &[], &[]) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("error: {error}");
            return 2;
        }
    };
    let [root, port, origin] = &parsed.positional[..] else {
        eprintln!("usage: serve-test root port parent_origin");
        return 2;
    };
    let Ok(port) = port.trim().parse::<i64>() else {
        eprintln!("error: argument port: invalid int value: '{port}'");
        return 2;
    };
    if !is_loopback_origin(origin) {
        eprintln!("Only a loopback fixture parent is allowed");
        return 1;
    }
    let Ok(port) = u16::try_from(port) else {
        eprintln!("port out of range: {port}");
        return 1;
    };
    match TcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => {
            serve(listener, PathBuf::from(root), origin);
            0
        }
        Err(error) => {
            eprintln!("Unable to bind 127.0.0.1:{port}: {error}");
            1
        }
    }
}

// ---------------------------------------------------------------- stage-test

fn relay_dir() -> Res<PathBuf> {
    match std::env::var("OVG_CAD_RELAY_DIR") {
        Ok(path) if !path.is_empty() => Ok(PathBuf::from(path)),
        _ => Ok(repo_root(None)?.join("infra/cad-relay")),
    }
}

fn sha256_file(path: &Path) -> Res<String> {
    let mut file = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 65_536];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if read == 0 {
            return Ok(format!("{:x}", hasher.finalize()));
        }
        hasher.update(&buffer[..read]);
    }
}

fn collect_inventory(base: &Path, dir: &Path, out: &mut BTreeMap<String, String>) -> Res<()> {
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let meta = fs::symlink_metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if meta.file_type().is_symlink() {
            return Err("Unexpected symlink".to_owned());
        }
        if meta.is_dir() {
            collect_inventory(base, &path, out)?;
        } else if meta.is_file() {
            let relative = path.strip_prefix(base).map_err(|e| e.to_string())?;
            let key = relative
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            out.insert(key, sha256_file(&path)?);
        }
    }
    Ok(())
}

fn copy_tree(from: &Path, to: &Path) -> Res<()> {
    fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for entry in fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let target = to.join(entry.file_name());
        if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target).map_err(|e| format!("{}: {e}", target.display()))?;
        }
    }
    Ok(())
}

const ANALYTICS_LOADER: &str = r#"<script id="openaec-analytics-loader" src="https://open-aec.com/shared/analytics.js?v=20261026" defer></script>"#;
const OCS_CONTROL: &str = r#"<script src="ocs-control.js" defer></script>"#;

/// Prepare a pinned synthetic-test relay directory at `target`; `here` holds the relay assets.
pub fn stage(source: &Path, target: &Path, parent_origin: &str, here: &Path) -> Res<()> {
    if !is_loopback_origin(parent_origin) {
        return Err("Synthetic test staging requires a loopback parent".to_owned());
    }
    if target.exists() {
        return Err("Refuse to overwrite an existing staging target".to_owned());
    }
    let listing = fs::read_to_string(here.join("release.sha256"))
        .map_err(|e| format!("{}: {e}", here.join("release.sha256").display()))?;
    let digest_re = Regex::new(r"^[a-f0-9]{64}$").map_err(|e| e.to_string())?;
    let mut manifest: BTreeMap<String, String> = BTreeMap::new();
    for line in listing.lines() {
        let (digest, name) = line.split_once("  ").ok_or("Invalid manifest")?;
        if !digest_re.is_match(digest)
            || !name.starts_with("./")
            || name.split('/').any(|part| part == "..")
        {
            return Err("Invalid manifest".to_owned());
        }
        manifest.insert(name[2..].to_owned(), digest.to_owned());
    }
    let mut actual = BTreeMap::new();
    collect_inventory(source, source, &mut actual)?;
    if actual != manifest {
        return Err("Release hash or file inventory differs".to_owned());
    }
    copy_tree(source, &target.join("app"))?;
    let html_path = target.join("app/index.html");
    let html =
        fs::read_to_string(&html_path).map_err(|e| format!("{}: {e}", html_path.display()))?;
    if html.matches(ANALYTICS_LOADER).count() != 1 {
        return Err("Unexpected analytics loader".to_owned());
    }
    let html = html.replace(ANALYTICS_LOADER, "").replace(OCS_CONTROL, "");
    fs::write(&html_path, html).map_err(|e| format!("{}: {e}", html_path.display()))?;
    for name in ["relay.html", "relay.css", "relay.js"] {
        fs::copy(here.join(name), target.join(name)).map_err(|e| format!("{name}: {e}"))?;
    }
    let config = format!(
        "window.OVG_CAD_PARENT_ORIGIN = {};\n",
        pyjson::dumps(&J::s(parent_origin))
    );
    fs::write(target.join("relay-config.js"), config).map_err(|e| format!("relay-config.js: {e}"))
}

/// `infra/cad-relay/stage-test.py SOURCE TARGET --parent-origin ORIGIN`
pub fn stage_test(rest: &[String]) -> i32 {
    let parsed = match args::parse(rest, &["parent-origin"], &[]) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("error: {error}");
            return 2;
        }
    };
    let (Some(source), Some(target), Ok(origin), 2) = (
        parsed.positional.first(),
        parsed.positional.get(1),
        parsed.req("parent-origin"),
        parsed.positional.len(),
    ) else {
        eprintln!("usage: stage-test source target --parent-origin ORIGIN");
        return 2;
    };
    let result =
        relay_dir().and_then(|here| stage(Path::new(source), Path::new(target), origin, &here));
    match result {
        Ok(()) => {
            println!("Pinned synthetic relay prepared: {target}");
            0
        }
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGIN: &str = "http://127.0.0.1:4173";
    // sha256("abc")
    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ovg-cad-relay-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_loopback_parent_origins_are_accepted() {
        assert!(is_loopback_origin("http://127.0.0.1:4173"));
        assert!(is_loopback_origin("http://127.0.0.1:1"));
        for bad in [
            "http://localhost:4173",
            "https://127.0.0.1:4173",
            "http://127.0.0.1:0",
            "http://127.0.0.1:123456",
            "http://127.0.0.1:4173/",
            "http://127.0.0.1:4173\n",
            "http://127.0.0.1",
        ] {
            assert!(!is_loopback_origin(bad), "{bad}");
        }
        assert_eq!(
            serve_test(&["r".into(), "1".into(), "http://evil.test:1".into()]),
            1
        );
        assert_eq!(serve_test(&["r".into(), "x".into(), ORIGIN.into()]), 2);
        assert_eq!(serve_test(&[]), 2);
    }

    #[test]
    fn csp_restricts_framing_to_the_parent() {
        let value = csp(ORIGIN);
        assert!(value.starts_with(
            "default-src 'none'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval';"
        ));
        assert!(value.contains(&format!(
            "frame-ancestors 'self' {ORIGIN}; form-action 'none';"
        )));
        assert!(value.ends_with("object-src 'none'; base-uri 'none'"));
    }

    #[test]
    fn translate_path_never_leaves_the_root() {
        let root = Path::new("/srv/root");
        assert_eq!(
            translate_path(root, "/a/b.txt?x=1#f"),
            Path::new("/srv/root/a/b.txt")
        );
        assert_eq!(
            translate_path(root, "/../../etc/passwd"),
            Path::new("/srv/root/etc/passwd")
        );
        assert_eq!(
            translate_path(root, "/a/%2e%2e/b"),
            Path::new("/srv/root/b")
        );
        assert_eq!(translate_path(root, "/a%5C..%5Cb"), Path::new("/srv/root"));
        assert!(translate_path(root, "/dir/")
            .to_string_lossy()
            .ends_with(std::path::is_separator));
    }

    fn request(addr: std::net::SocketAddr, text: &str) -> String {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream.write_all(text.as_bytes()).unwrap();
        let mut out = Vec::new();
        stream.read_to_end(&mut out).unwrap();
        String::from_utf8_lossy(&out).into_owned()
    }

    #[test]
    fn server_serves_files_with_restrictive_headers_and_never_lists_directories() {
        let dir = scratch("serve");
        let root = dir.join("root");
        fs::create_dir_all(root.join("empty")).unwrap();
        fs::create_dir_all(root.join("withindex")).unwrap();
        fs::write(root.join("a.txt"), "hello").unwrap();
        fs::write(root.join("withindex/index.html"), "<p>i</p>").unwrap();
        fs::write(dir.join("outside.txt"), "secret").unwrap();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || serve(listener, root, ORIGIN));

        let ok = request(addr, "GET /a.txt HTTP/1.0\r\n\r\n");
        assert!(ok.starts_with("HTTP/1.0 200 OK\r\n"), "{ok}");
        assert!(ok.contains("Content-Type: text/plain\r\n"));
        assert!(ok.contains(&format!("frame-ancestors 'self' {ORIGIN};")));
        assert!(ok.contains("Cache-Control: no-store\r\n"));
        assert!(ok.contains("Referrer-Policy: no-referrer\r\n"));
        assert!(ok.contains("X-Content-Type-Options: nosniff\r\n"));
        assert!(ok.ends_with("\r\n\r\nhello"));

        assert!(request(addr, "HEAD /a.txt HTTP/1.0\r\n\r\n").ends_with("\r\n\r\n"));
        assert!(request(addr, "GET /empty/ HTTP/1.0\r\n\r\n").starts_with("HTTP/1.0 404"));
        assert!(request(addr, "GET /missing HTTP/1.0\r\n\r\n").starts_with("HTTP/1.0 404"));
        assert!(request(addr, "GET /../outside.txt HTTP/1.0\r\n\r\n").starts_with("HTTP/1.0 404"));
        assert!(request(addr, "POST /a.txt HTTP/1.0\r\n\r\n").starts_with("HTTP/1.0 501"));
        let moved = request(addr, "GET /withindex HTTP/1.0\r\n\r\n");
        assert!(moved.starts_with("HTTP/1.0 301") && moved.contains("Location: /withindex/\r\n"));
        assert!(request(addr, "GET /withindex/ HTTP/1.0\r\n\r\n").ends_with("<p>i</p>"));
        let _ = fs::remove_dir_all(dir);
    }

    fn relay_assets(dir: &Path) -> PathBuf {
        let here = dir.join("here");
        fs::create_dir_all(&here).unwrap();
        for name in ["relay.html", "relay.css", "relay.js"] {
            fs::write(here.join(name), name).unwrap();
        }
        fs::write(
            here.join("release.sha256"),
            format!("{ABC}  ./index.html\n"),
        )
        .unwrap();
        here
    }

    #[test]
    fn stage_requires_exact_inventory_and_strips_the_analytics_loader() {
        let dir = scratch("stage");
        let here = relay_assets(&dir);
        let source = dir.join("source");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("index.html"), "abc").unwrap();

        // The pinned hash is of "abc", so the analytics-free page cannot pass the staging check.
        let target = dir.join("target");
        assert_eq!(
            stage(&source, &target, ORIGIN, &here).unwrap_err(),
            "Unexpected analytics loader"
        );
        assert_eq!(
            stage(&source, &target, "http://example.test", &here).unwrap_err(),
            "Synthetic test staging requires a loopback parent"
        );
        fs::create_dir_all(&target).unwrap();
        assert_eq!(
            stage(&source, &target, ORIGIN, &here).unwrap_err(),
            "Refuse to overwrite an existing staging target"
        );

        // Extra file or tampered content: inventory differs.
        let tampered = dir.join("tampered");
        fs::create_dir_all(&tampered).unwrap();
        fs::write(tampered.join("index.html"), "abd").unwrap();
        assert_eq!(
            stage(&tampered, &dir.join("t2"), ORIGIN, &here).unwrap_err(),
            "Release hash or file inventory differs"
        );
        fs::write(source.join("extra.js"), "x").unwrap();
        assert_eq!(
            stage(&source, &dir.join("t3"), ORIGIN, &here).unwrap_err(),
            "Release hash or file inventory differs"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn stage_prepares_app_relay_files_and_loopback_config() {
        let dir = scratch("stage-ok");
        let here = dir.join("here");
        fs::create_dir_all(&here).unwrap();
        for name in ["relay.html", "relay.css", "relay.js"] {
            fs::write(here.join(name), name).unwrap();
        }
        let page = format!("<html>{ANALYTICS_LOADER}{OCS_CONTROL}<body></body></html>");
        let source = dir.join("source");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("index.html"), &page).unwrap();
        let digest = format!("{:x}", Sha256::digest(page.as_bytes()));
        fs::write(
            here.join("release.sha256"),
            format!("{digest}  ./index.html\n"),
        )
        .unwrap();

        let target = dir.join("out");
        stage(&source, &target, ORIGIN, &here).unwrap();
        assert_eq!(
            fs::read_to_string(target.join("app/index.html")).unwrap(),
            "<html><body></body></html>"
        );
        assert_eq!(
            fs::read_to_string(target.join("relay.js")).unwrap(),
            "relay.js"
        );
        assert_eq!(
            fs::read_to_string(target.join("relay-config.js")).unwrap(),
            "window.OVG_CAD_PARENT_ORIGIN = \"http://127.0.0.1:4173\";\n"
        );
        // Never overwrite a previous staging directory.
        assert!(stage(&source, &target, ORIGIN, &here).is_err());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn stage_rejects_manifest_traversal_and_symlinks() {
        let dir = scratch("stage-bad");
        let here = relay_assets(&dir);
        fs::write(here.join("release.sha256"), format!("{ABC}  ./../escape\n")).unwrap();
        let source = dir.join("source");
        fs::create_dir_all(&source).unwrap();
        assert_eq!(
            stage(&source, &dir.join("t"), ORIGIN, &here).unwrap_err(),
            "Invalid manifest"
        );
        fs::write(here.join("release.sha256"), "not-a-digest  ./index.html\n").unwrap();
        assert_eq!(
            stage(&source, &dir.join("t"), ORIGIN, &here).unwrap_err(),
            "Invalid manifest"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cli_usage_errors_exit_two() {
        assert_eq!(stage_test(&[]), 2);
        assert_eq!(stage_test(&["only-source".into()]), 2);
    }
}
