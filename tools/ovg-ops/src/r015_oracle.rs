//! Native `tools/r015_extension_oracle.py`: independent oracle for the R015 head drill
//! (schema 0019 extension history). It is an assertion library, not a golden producer:
//! `fingerprint` hashes every row of the extension, organization and workspace tables
//! and re-checks append-only privileges, forced RLS, legacy baselines, scoped core
//! links and the persisted import receipt; `seed` drives the public HTTP API to create
//! the proof data; `verify_http` / `verify_denied` replay the owner and denied views.
//! Only disposable fixture databases may be used.
//!
//! CLI (`ovg-ops r015-extension-oracle fingerprint ...`) prints one fingerprint so an
//! operator can compare two databases by hand; the drill (`r015_drill`) uses the
//! library functions.
//!
//! Differences from the Python (deliberate, each isolated in one place):
//! - SQLAlchemy/psycopg is replaced by `docker exec ... psql` (`Db`), the same transport
//!   the drill and `backup_restore` use; rows come back as `jsonb::text` and are parsed
//!   with `ovg_pyjson`, so numbers and key order canonicalise like `json.loads`.
//! - The in-process FastAPI `TestClient` with a `SET ROLE openvietgis_runtime` listener
//!   is replaced by the native `openvietgis-api-rust` binary (`OVG_API_BIN`, default
//!   `target/debug/openvietgis-api-rust`) started on loopback with the startup option
//!   `-c role=openvietgis_runtime` in its database URL (`ApiServer`), driven through
//!   `http_mini`. Sessions are the same `ovgs_<hex>.<secret>` tokens in
//!   `identity.web_sessions`.
//! - `bundle_digest` reimplements `domains.extensions.domain.canonical_bytes`.
//!
//! UNVERIFIED: not compiled or run.

use crate::args;
use crate::control_kit::{hex_lower, sha256_bytes};
use crate::http_mini::{self, Response};
use ovg_pyjson::{dumps_with, parse, same, Format, J};
use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub type R<T> = Result<T, String>;

pub const TABLES: [&str; 9] = [
    "extensions.manifests",
    "extensions.project_activations",
    "extensions.records",
    "extensions.record_revisions",
    "extensions.activation_events",
    "extensions.import_receipts",
    "org.organizations",
    "workspace.workspaces",
    "workspace.projects",
];
pub const HISTORY_TABLES: [&str; 3] = [TABLES[3], TABLES[4], TABLES[5]];
pub const REVISION: &str = "0019_extension_history";
pub const KEY: &str = "recovery_notes";

const CANONICAL: Format = Format {
    indent: false,
    ascii: false,
    sort_keys: true,
};
const REQUEST: Format = Format {
    indent: false,
    ascii: true,
    sort_keys: false,
};
const MAX_PORTABLE: i128 = 9_007_199_254_740_991;

macro_rules! ensure {
    ($cond:expr, $($msg:tt)+) => {
        if !($cond) {
            return Err(format!("AssertionError: {}", format!($($msg)+)));
        }
    };
}

// ---------------------------------------------------------------- randomness / ids

pub fn random_bytes(count: usize) -> R<Vec<u8>> {
    let mut bytes = vec![0u8; count];
    fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|error| format!("no entropy source (/dev/urandom): {error}"))?;
    Ok(bytes)
}

pub fn uuid4() -> R<String> {
    let mut b = [0u8; 16];
    b.copy_from_slice(&random_bytes(16)?);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h = hex_lower(&b);
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    ))
}

/// `secrets.token_urlsafe(n)`: unpadded URL-safe base64 of `n` random bytes.
pub fn token_urlsafe(n: usize) -> R<String> {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let bytes = random_bytes(n)?;
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let mut buffer = [0u8; 3];
        buffer[..chunk.len()].copy_from_slice(chunk);
        let word = u32::from(buffer[0]) << 16 | u32::from(buffer[1]) << 8 | u32::from(buffer[2]);
        let symbols = chunk.len() + 1;
        for i in 0..symbols {
            out.push(char::from(ALPHABET[((word >> (18 - 6 * i)) & 63) as usize]));
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- database transport

/// A database reachable through `docker exec <container> psql -U <user> -d <database>`.
#[derive(Clone)]
pub struct Db {
    pub container: String,
    pub user: String,
    pub database: String,
}

/// SQL string literal (standard_conforming_strings is on for every supported server).
pub fn lit(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn identifier_ok(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && name.len() <= 63
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

impl Db {
    pub fn new(container: &str, user: &str, database: &str) -> R<Db> {
        ensure!(
            identifier_ok(user) && identifier_ok(database),
            "Database/user must be a PostgreSQL identifier, not a connection URI"
        );
        Ok(Db {
            container: container.to_owned(),
            user: user.to_owned(),
            database: database.to_owned(),
        })
    }

    /// One transaction, one psql session. Returns the output lines of each statement
    /// (statements must produce one line per row, so wrap multi-column rows in JSON).
    pub fn query(&self, prelude: &[&str], statements: &[String]) -> R<Vec<Vec<String>>> {
        let mut script = String::from("BEGIN;\n");
        for line in prelude {
            script.push_str(&format!("{line};\n"));
        }
        for (index, statement) in statements.iter().enumerate() {
            script.push_str(&format!(
                "\\echo @@{index}\n{};\n",
                statement.trim().trim_end_matches(';')
            ));
        }
        script.push_str("\\echo @@END\nCOMMIT;\n");
        let mut child = Command::new("docker")
            .args([
                "exec",
                "-i",
                self.container.as_str(),
                "psql",
                "-X",
                "-U",
                self.user.as_str(),
                "-d",
                self.database.as_str(),
            ])
            .args(["-v", "ON_ERROR_STOP=1", "-A", "-t", "-q"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("docker: {error}"))?;
        child
            .stdin
            .take()
            .expect("piped stdin")
            .write_all(script.as_bytes())
            .map_err(|error| error.to_string())?;
        let output = child
            .wait_with_output()
            .map_err(|error| error.to_string())?;
        if !output.status.success() {
            return Err(format!(
                "psql failed on {}: {}",
                self.database,
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        let mut results: Vec<Vec<String>> = vec![Vec::new(); statements.len()];
        let mut current: Option<usize> = None;
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            match line.strip_prefix("@@") {
                Some("END") => current = None,
                Some(index) => current = index.parse().ok(),
                None => {
                    if let Some(rows) = current.and_then(|i| results.get_mut(i)) {
                        rows.push(line.to_owned());
                    }
                }
            }
        }
        Ok(results)
    }

    /// `result.scalar_one()`.
    pub fn scalar(&self, statement: &str) -> R<String> {
        let mut rows = self.query(&[], &[statement.to_owned()])?.remove(0);
        ensure!(
            rows.len() == 1,
            "expected exactly one row, got {}",
            rows.len()
        );
        Ok(rows.remove(0))
    }

    /// Runs an INSERT and returns the number of rows it wrote.
    pub fn insert(&self, statement: &str) -> R<usize> {
        Ok(self.query(&[], &[format!("{statement} RETURNING 1")])?[0].len())
    }
}

// ---------------------------------------------------------------- JSON helpers

fn get<'a>(value: &'a J, key: &str) -> R<&'a J> {
    value.get(key).ok_or_else(|| format!("KeyError: '{key}'"))
}

fn text(value: &J, key: &str) -> R<String> {
    get(value, key)?
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("TypeError: '{key}' is not a string"))
}

fn items<'a>(value: &'a J, key: &str) -> R<&'a Vec<J>> {
    get(value, key)?
        .as_array()
        .ok_or_else(|| format!("TypeError: '{key}' is not a list"))
}

pub fn with_key(value: &J, key: &str, new: J) -> J {
    let mut entries = value.as_object().cloned().unwrap_or_default();
    match entries.iter().position(|entry| entry.0 == key) {
        Some(at) => entries[at].1 = new,
        None => entries.push((key.to_owned(), new)),
    }
    J::Obj(entries)
}

fn strings(rows: &[J], key: &str) -> R<Vec<String>> {
    rows.iter().map(|row| text(row, key)).collect()
}

fn stable(rows: Vec<J>) -> J {
    let payload = dumps_with(&J::Arr(rows.clone()), CANONICAL);
    J::obj(vec![
        ("rows", J::i(rows.len() as i64)),
        ("sha256", J::s(&sha256_bytes(payload.as_bytes()))),
    ])
}

fn json_rows(lines: &[String]) -> R<Vec<J>> {
    lines
        .iter()
        .map(|line| parse(line).map_err(|error| format!("psql returned invalid JSON: {error}")))
        .collect()
}

/// `canonical_bytes` of the Python domain: integral floats become ints, numbers outside
/// the exact-integer range are rejected, keys are sorted, no NaN.
fn canonical_value(value: &J) -> R<J> {
    Ok(match value {
        J::Int(digits) => {
            let n: i128 = digits
                .parse()
                .map_err(|_| "number out of portable range".to_owned())?;
            ensure!(n.abs() <= MAX_PORTABLE, "number out of portable range");
            value.clone()
        }
        J::Float(token) => {
            let n: f64 = token.parse().map_err(|_| "invalid JSON".to_owned())?;
            ensure!(
                n.is_finite() && n.abs() <= MAX_PORTABLE as f64,
                "number out of portable range"
            );
            if n.fract() == 0.0 {
                J::Int(format!("{}", n as i128))
            } else {
                value.clone()
            }
        }
        J::Arr(rows) => J::Arr(rows.iter().map(canonical_value).collect::<R<Vec<_>>>()?),
        J::Obj(entries) => J::Obj(
            entries
                .iter()
                .map(|(k, v)| Ok((k.clone(), canonical_value(v)?)))
                .collect::<R<Vec<_>>>()?,
        ),
        other => other.clone(),
    })
}

pub fn bundle_digest(bundle: &J) -> R<String> {
    let encoded = dumps_with(&canonical_value(bundle)?, CANONICAL);
    Ok(sha256_bytes(encoded.as_bytes()))
}

// ---------------------------------------------------------------- database fingerprint

/// Independent SQL oracle: every row, not just counts or the current payload.
pub fn fingerprint(db: &Db, expected: &J) -> R<J> {
    let key = text(expected, "key")?;
    let project = text(expected, "project")?;
    let org = text(expected, "org")?;
    let receipt = text(expected, "receipt")?;
    let mut statements: Vec<String> = vec!["SELECT version_num FROM alembic_version".to_owned()];
    for table in TABLES {
        statements.push(format!(
            "SELECT to_jsonb(t)::text FROM {table} t ORDER BY to_jsonb(t)::text"
        ));
    }
    for table in HISTORY_TABLES {
        let t = lit(table);
        statements.push(format!(
            "SELECT has_table_privilege('openvietgis_runtime', {t}, 'SELECT'), \
             has_table_privilege('openvietgis_runtime', {t}, 'INSERT'), \
             has_table_privilege('openvietgis_runtime', {t}, 'UPDATE'), \
             has_table_privilege('openvietgis_runtime', {t}, 'DELETE')"
        ));
        statements.push(format!(
            "SELECT relrowsecurity AND relforcerowsecurity FROM pg_class WHERE oid=CAST({t} AS regclass)"
        ));
    }
    statements.push(
        "SELECT count(*) FROM extensions.record_revisions WHERE event='legacy_baseline'".to_owned(),
    );
    statements.push(
        "SELECT count(*) FROM extensions.activation_events WHERE event='legacy_baseline'"
            .to_owned(),
    );
    // Sampled original and copy point at the same correctly scoped active Core
    // source+feature, revisions and actual attribute/geometry bytes.
    statements.push(format!(
        "SELECT jsonb_build_object('record', to_jsonb(r), 'layer', to_jsonb(l), 'source', to_jsonb(s), \
                'attributes', f.attributes, 'geometry', encode(ST_AsEWKB(f.geometry),'hex'))::text \
         FROM extensions.records r \
         JOIN workspace.projects p ON p.id=r.project_id AND p.organization_id=r.organization_id \
         JOIN extensions.manifests m ON m.id=r.manifest_id AND m.organization_id=r.organization_id \
         JOIN spatial.layers l ON l.id=r.linked_layer_id AND l.project_id=r.project_id AND l.organization_id=r.organization_id \
         JOIN spatial.data_sources s ON s.id=l.source_id AND s.project_id=r.project_id AND s.organization_id=r.organization_id \
         JOIN spatial.reference_features f ON f.source_id=s.id AND f.feature_id=r.linked_feature_id AND f.organization_id=r.organization_id AND f.project_id=r.project_id \
         WHERE r.extension_key={key} AND r.project_id={project} AND r.organization_id={org} \
           AND r.link_context->>'source_id'=s.id::text \
           AND r.link_context->>'content_revision'=s.content_revision \
           AND r.link_context->>'schema_revision'=s.schema_revision \
           AND (r.link_context->>'stored_crs')::integer=s.stored_crs \
           AND f.content_revision=s.content_revision AND f.schema_revision=s.schema_revision \
           AND l.lifecycle='active' AND s.lifecycle='active' AND s.validation_state='ready' \
         ORDER BY r.id",
        key = lit(&key),
        project = lit(&project),
        org = lit(&org),
    ));
    // The receipt is a persisted independent mapping with original import provenance,
    // scoped both to project and its exact manifest.
    statements.push(format!(
        "SELECT jsonb_build_object('id', i.id::text, 'bundle_sha256', i.bundle_sha256, 'mappings', i.mappings, \
                'actor', i.actor_id::text, 'manifest', i.manifest_id::text)::text \
         FROM extensions.import_receipts i \
         JOIN workspace.projects p ON p.id=i.project_id AND p.organization_id=i.organization_id \
         JOIN extensions.manifests m ON m.id=i.manifest_id AND m.organization_id=i.organization_id \
         WHERE i.id={receipt} AND i.organization_id={org} AND i.project_id={project}",
        receipt = lit(&receipt),
        org = lit(&org),
        project = lit(&project),
    ));

    let mut rows = db
        .query(&["SET LOCAL TIME ZONE 'UTC'"], &statements)?
        .into_iter();
    let mut next = || {
        rows.next()
            .ok_or_else(|| "psql returned fewer results than statements".to_owned())
    };
    let version = next()?;
    ensure!(
        version.len() == 1 && version[0] == REVISION,
        "alembic_version is {version:?}, expected {REVISION}"
    );
    let mut result: Vec<(String, J)> = Vec::new();
    for table in TABLES {
        result.push((table.to_owned(), stable(json_rows(&next()?)?)));
    }
    for _ in HISTORY_TABLES {
        let privileges = next()?;
        ensure!(
            privileges == ["t|t|f|f"],
            "history privileges are {privileges:?}, expected insert/select only"
        );
        let forced = next()?;
        ensure!(
            forced == ["t"],
            "forced row level security missing: {forced:?}"
        );
    }
    for table in ["record_revisions", "activation_events"] {
        let count = next()?;
        let n: i64 = count.first().and_then(|c| c.parse().ok()).unwrap_or(0);
        ensure!(n >= 1, "no legacy_baseline row in extensions.{table}");
    }
    let links = json_rows(&next()?)?;
    let expected_records: BTreeSet<String> = items(expected, "records")?
        .iter()
        .filter_map(|r| r.as_str().map(str::to_owned))
        .collect();
    let found: BTreeSet<String> = links
        .iter()
        .filter_map(|row| {
            row.get("record")
                .and_then(|r| r.get("id"))
                .and_then(J::as_str)
                .map(str::to_owned)
        })
        .collect();
    ensure!(
        links.len() == 2 && found == expected_records,
        "scoped core links do not match the proof records"
    );
    ensure!(
        links.iter().all(|row| row
            .get("geometry")
            .and_then(J::as_str)
            .is_some_and(|g| !g.is_empty())),
        "a linked feature has no geometry bytes"
    );
    result.push(("scoped_core_links".to_owned(), stable(links)));
    let receipts = json_rows(&next()?)?;
    ensure!(
        receipts.len() == 1,
        "expected exactly one import receipt row, got {}",
        receipts.len()
    );
    ensure!(
        same(&receipts[0], get(expected, "sql_receipt")?),
        "persisted import receipt differs from the API receipt"
    );
    Ok(J::Obj(result))
}

// ---------------------------------------------------------------- API server and client

/// The native API on loopback under the restricted runtime role.
pub struct ApiServer {
    child: Child,
    pub base: String,
}

impl ApiServer {
    /// `database_url` is a plain `postgresql://user:password@host:port/db`; the runtime
    /// role is applied as a connection startup option, the native counterpart of the
    /// Python `SET ROLE openvietgis_runtime` connect listener.
    pub fn start(
        database_url: &str,
        artifact_dir: &Path,
        secrets: &[(&str, &str)],
    ) -> R<ApiServer> {
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.local_addr())
            .map_err(|error| error.to_string())?
            .port();
        let binary = std::env::var("OVG_API_BIN")
            .unwrap_or_else(|_| "target/debug/openvietgis-api-rust".to_owned());
        let url = format!("{database_url}?options=-c%20role%3Dopenvietgis_runtime");
        let mut command = Command::new(&binary);
        command
            .env("OPENVIETGIS_ENVIRONMENT", "test")
            .env("OPENVIETGIS_BIND_ADDR", format!("127.0.0.1:{port}"))
            .env("OPENVIETGIS_DATABASE_URL", url)
            .env("OPENVIETGIS_ARTIFACT_STORE_DIR", artifact_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for (name, value) in secrets {
            command.env(name, value);
        }
        let mut child = command
            .spawn()
            .map_err(|error| format!("{binary}: {error}"))?;
        let started = Instant::now();
        loop {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                return Ok(ApiServer {
                    child,
                    base: format!("http://127.0.0.1:{port}"),
                });
            }
            if let Ok(Some(status)) = child.try_wait() {
                return Err(format!("API server exited during startup: {status}"));
            }
            if started.elapsed() > Duration::from_secs(60) {
                let _ = child.kill();
                return Err("API server did not open its port within 60s".to_owned());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for ApiServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// One browser-like session: `ovg_session` cookie plus the CSRF header once fetched.
pub struct Client {
    base: String,
    cookie: Option<String>,
    csrf: Option<String>,
}

impl Client {
    pub fn new(base: &str, token: Option<&str>) -> Client {
        Client {
            base: base.to_owned(),
            cookie: token.map(str::to_owned),
            csrf: None,
        }
    }

    pub fn set_token(&mut self, token: Option<&str>) {
        self.cookie = token.map(str::to_owned);
    }

    pub fn set_csrf(&mut self, token: Option<&str>) {
        self.csrf = token.map(str::to_owned);
    }

    pub fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<&J>,
        bearer: Option<&str>,
    ) -> R<Response> {
        let cookie = self
            .cookie
            .as_ref()
            .map(|token| format!("ovg_session={token}"));
        let bearer = bearer.map(|token| format!("Bearer {token}"));
        let mut headers: Vec<(&str, &str)> = vec![("Accept", "application/json")];
        if let Some(cookie) = &cookie {
            headers.push(("Cookie", cookie.as_str()));
        }
        if let Some(csrf) = &self.csrf {
            headers.push(("X-OpenVietGIS-CSRF", csrf.as_str()));
        }
        if let Some(bearer) = &bearer {
            headers.push(("Authorization", bearer.as_str()));
        }
        let payload = body.map(|value| dumps_with(value, REQUEST).into_bytes());
        if payload.is_some() {
            headers.push(("Content-Type", "application/json"));
        } else if method != "GET" {
            // httpx sends an explicit empty body on bodiless POSTs.
            headers.push(("Content-Length", "0"));
        }
        let url = format!("{}{path}", self.base);
        http_mini::request(
            method,
            &url,
            &headers,
            payload.as_deref(),
            Duration::from_secs(60),
        )
    }

    pub fn get(&self, path: &str) -> R<Response> {
        self.send("GET", path, None, None)
    }

    pub fn post(&self, path: &str, body: Option<&J>) -> R<Response> {
        self.send("POST", path, body, None)
    }

    pub fn put(&self, path: &str, body: &J) -> R<Response> {
        self.send("PUT", path, Some(body), None)
    }

    /// `/auth/csrf` then `/me`, as the Python `_client` context did on entry.
    pub fn establish(&mut self) -> R<()> {
        let response = self.get("/api/v1/auth/csrf")?;
        ensure!(
            response.status == 200,
            "csrf endpoint returned {}",
            response.status
        );
        let token = text(&parse(&response.text())?, "token")?;
        self.csrf = Some(token);
        let me = self.get("/api/v1/me")?;
        ensure!(me.status == 200, "/api/v1/me returned {}", me.status);
        Ok(())
    }
}

/// `_response`: status assertion, then the decoded JSON body.
pub fn expect(response: Response, status: u16) -> R<J> {
    let body = response.text();
    ensure!(
        response.status == status,
        "({}, {})",
        response.status,
        body.chars().take(500).collect::<String>()
    );
    parse(&body).map_err(|error| format!("response is not JSON: {error}"))
}

// ---------------------------------------------------------------- seed / verify

#[allow(clippy::too_many_arguments)]
pub fn seed(
    db: &Db,
    api_base: &str,
    org: &str,
    project: &str,
    owner: &str,
    member: &str,
    owner_token: &str,
    member_token: &str,
) -> R<J> {
    let layer_rows = db.query(
        &[],
        &[format!(
            "SELECT jsonb_build_object('layer', l.id::text, 'source', s.id::text, 'feature_id', f.feature_id, \
                    'content_revision', s.content_revision, 'schema_revision', s.schema_revision, \
                    'stored_crs', s.stored_crs)::text \
             FROM spatial.layers l \
             JOIN spatial.data_sources s ON s.id=l.source_id AND s.project_id=l.project_id AND s.organization_id=l.organization_id \
             JOIN spatial.reference_features f ON f.source_id=s.id AND f.project_id=s.project_id AND f.organization_id=s.organization_id \
             WHERE l.organization_id={org} AND l.project_id={project} AND l.lifecycle='active' \
               AND s.lifecycle='active' AND s.validation_state='ready' \
               AND s.stored_crs IS NOT NULL AND f.content_revision=s.content_revision \
               AND f.schema_revision=s.schema_revision AND f.geometry_state='present' \
             ORDER BY l.id, f.feature_id LIMIT 1",
            org = lit(org),
            project = lit(project),
        )],
    )?;
    ensure!(
        layer_rows[0].len() == 1,
        "no active ready layer with a present geometry in the project"
    );
    let layer = parse(&layer_rows[0][0])?;
    let outsider = db.scalar(&format!(
        "SELECT m.user_id::text FROM org.organization_memberships m \
         JOIN identity.identity_links i ON i.user_id=m.user_id \
         WHERE m.organization_id<>{org} AND m.role='owner' AND m.status='active' \
           AND NOT EXISTS (SELECT 1 FROM org.organization_memberships mine \
              WHERE mine.organization_id={org} AND mine.user_id=m.user_id AND mine.status='active') \
         ORDER BY m.user_id LIMIT 1",
        org = lit(org),
    ))?;

    let o = format!("/api/v1/organizations/{org}");
    let p = format!("{o}/projects/{project}");
    let records = format!("{p}/extensions/{KEY}/records");
    let export = format!("{p}/extensions/{KEY}/portable-export");
    let import_route = format!("{p}/extensions/{KEY}/portable-import");
    let manifest = J::obj(vec![
        ("extension_key", J::s(KEY)),
        ("version", J::s("1.0.0")),
        ("api_compatibility", J::s("1.x")),
        ("display_name", J::s("Synthetic Recovery Notes")),
        (
            "permissions",
            J::Arr(vec![
                J::s(&format!("ext.{KEY}.read")),
                J::s(&format!("ext.{KEY}.write")),
            ]),
        ),
        (
            "entity_schemas",
            J::obj(vec![(
                "note",
                J::obj(vec![(
                    "fields",
                    J::obj(vec![
                        (
                            "label",
                            J::obj(vec![("type", J::s("text")), ("required", J::Bool(true))]),
                        ),
                        (
                            "amount",
                            J::obj(vec![("type", J::s("number")), ("required", J::Bool(false))]),
                        ),
                        (
                            "flag",
                            J::obj(vec![
                                ("type", J::s("boolean")),
                                ("required", J::Bool(false)),
                            ]),
                        ),
                    ]),
                )]),
            )]),
        ),
    ]);
    let pin = J::obj(vec![
        ("status", J::s("pinned")),
        ("source_id", get(&layer, "source")?.clone()),
        ("content_revision", get(&layer, "content_revision")?.clone()),
        ("schema_revision", get(&layer, "schema_revision")?.clone()),
        ("stored_crs", get(&layer, "stored_crs")?.clone()),
    ]);
    let before = J::obj(vec![
        ("label", J::s("Synthetic initial")),
        ("amount", J::Float("12.5".to_owned())),
        ("flag", J::Bool(false)),
    ]);
    let after = J::obj(vec![
        ("label", J::s("Synthetic revised")),
        ("amount", J::Float("24.75".to_owned())),
        ("flag", J::Bool(true)),
    ]);

    let mut own = Client::new(api_base, Some(owner_token));
    own.establish()?;
    let mut editor = Client::new(api_base, Some(member_token));
    editor.establish()?;

    let mid = text(
        &expect(
            own.post(&format!("{o}/extensions/manifests"), Some(&manifest))?,
            201,
        )?,
        "id",
    )?;
    let activate_body = J::obj(vec![("manifest_id", J::s(&mid))]);
    let aid = text(
        &expect(
            own.post(&format!("{p}/extensions/activations"), Some(&activate_body))?,
            201,
        )?,
        "id",
    )?;
    let initial = J::obj(vec![
        ("entity_name", J::s("note")),
        ("payload", before.clone()),
        ("linked_layer_id", get(&layer, "layer")?.clone()),
        ("linked_feature_id", get(&layer, "feature_id")?.clone()),
        ("expected_link_context", pin.clone()),
    ]);
    let made = expect(own.post(&records, Some(&initial))?, 201)?;
    let rid = text(&made, "id")?;
    ensure!(
        same(get(&made, "link_context")?, &pin) && get(&made, "revision")?.as_i64() == Some(1),
        "created record has the wrong link context or revision"
    );
    let update = J::obj(vec![
        ("expected_revision", J::i(1)),
        ("expected_manifest_id", J::s(&mid)),
        ("payload", after.clone()),
        ("expected_link_context", pin.clone()),
    ]);
    let revised = expect(editor.put(&format!("{records}/{rid}"), &update)?, 200)?;
    ensure!(
        get(&revised, "revision")?.as_i64() == Some(2) && same(get(&revised, "payload")?, &after),
        "revised record has the wrong revision or payload"
    );
    let history_body = expect(own.get(&format!("{records}/{rid}/history"))?, 200)?;
    let history = items(&history_body, "items")?.clone();
    ensure!(
        strings(&history, "event")? == ["create", "update"],
        "record history events differ"
    );
    ensure!(
        strings(&history, "actor_id")? == [owner, member],
        "record history actors differ"
    );
    ensure!(
        history.len() == 2
            && same(get(&history[0], "payload")?, &before)
            && same(get(&history[1], "payload")?, &after),
        "record history payloads differ"
    );
    ensure!(
        history
            .iter()
            .all(|h| h.get("link_context").is_some_and(|c| same(c, &pin))),
        "record history link contexts differ"
    );
    let portable = expect(own.get(&export)?, 200)?;
    ensure!(
        bundle_digest(get(&portable, "bundle")?)? == text(&portable, "sha256")?,
        "portable export digest mismatch"
    );
    let request = with_key(&portable, "expected_manifest_id", J::s(&mid));
    let receipt = expect(own.post(&import_route, Some(&request))?, 200)?;
    let mappings = items(&receipt, "mappings")?;
    ensure!(
        !get(&receipt, "replayed")?.truthy() && mappings.len() == 1,
        "first import must not be a replay"
    );
    let copied = text(&mappings[0], "record_id")?;
    ensure!(
        copied != rid && text(&mappings[0], "source_record_id")? == rid,
        "import mapping does not point at the source record"
    );
    let replay = expect(own.post(&import_route, Some(&request))?, 200)?;
    ensure!(
        same(&replay, &with_key(&receipt, "replayed", J::Bool(true))),
        "second import is not an exact replay"
    );
    let copied_body = expect(own.get(&format!("{records}/{copied}/history"))?, 200)?;
    let copied_history = items(&copied_body, "items")?.clone();
    ensure!(
        copied_history.len() == 1 && text(&copied_history[0], "event")? == "import",
        "copied record history must be a single import event"
    );
    let origin = get(&copied_history[0], "import_origin")?;
    ensure!(
        text(origin, "bundle_sha256")? == text(&portable, "sha256")?,
        "import origin digest differs"
    );
    ensure!(
        matches!(get(origin, "verified_origin")?, J::Bool(false)),
        "import origin must be unverified"
    );
    ensure!(
        same(get(&copied_history[0], "link_context")?, &pin),
        "copied history link context differs"
    );
    expect(
        own.post(
            &format!("{p}/extensions/activations/{aid}/deactivate"),
            None,
        )?,
        200,
    )?;
    let disabled = expect(own.get(&export)?, 200)?;
    ensure!(
        get(get(&disabled, "bundle")?, "activation_status")?.as_str() == Some("disabled"),
        "export after deactivation must report a disabled activation"
    );
    let reactivated = expect(
        own.post(&format!("{p}/extensions/activations"), Some(&activate_body))?,
        201,
    )?;
    ensure!(
        text(&reactivated, "id")? == aid,
        "re-activation must return the same activation"
    );
    let next_manifest = with_key(&manifest, "version", J::s("1.1.0"));
    let nextid = text(
        &expect(
            own.post(&format!("{o}/extensions/manifests"), Some(&next_manifest))?,
            201,
        )?,
        "id",
    )?;
    let transition = J::obj(vec![
        ("expected_manifest_id", J::s(&mid)),
        ("target_manifest_id", J::s(&nextid)),
    ]);
    expect(
        own.post(
            &format!("{p}/extensions/activations/{aid}/transition"),
            Some(&transition),
        )?,
        200,
    )?;
    let events_body = expect(
        own.get(&format!("{p}/extensions/activations/{aid}/history"))?,
        200,
    )?;
    let events = items(&events_body, "items")?.clone();
    ensure!(
        strings(&events, "event")? == ["activate", "deactivate", "activate", "transition"],
        "activation events differ"
    );
    let last = events.last().ok_or("activation history is empty")?;
    ensure!(
        text(last, "previous_manifest_id")? == mid && text(last, "manifest_id")? == nextid,
        "transition event does not link both manifests"
    );
    let fin = expect(own.get(&export)?, 200)?;
    let bundle = get(&fin, "bundle")?;
    ensure!(
        bundle_digest(bundle)? == text(&fin, "sha256")?,
        "final export digest mismatch"
    );
    let origin_expected = J::obj(vec![
        ("organization_id", J::s(org)),
        ("project_id", J::s(project)),
    ]);
    ensure!(
        same(get(bundle, "origin")?, &origin_expected),
        "final export origin differs"
    );
    ensure!(
        text(bundle, "active_manifest_id")? == nextid,
        "final export active manifest differs"
    );
    ensure!(
        items(bundle, "records")?.len() == 2,
        "final export must carry the original and the copy"
    );

    let receipt_id = text(&receipt, "id")?;
    Ok(J::obj(vec![
        ("org", J::s(org)),
        ("project", J::s(project)),
        ("key", J::s(KEY)),
        ("records", J::Arr(vec![J::s(&rid), J::s(&copied)])),
        ("receipt", J::s(&receipt_id)),
        (
            "sql_receipt",
            J::obj(vec![
                ("id", J::s(&receipt_id)),
                ("bundle_sha256", get(&portable, "sha256")?.clone()),
                ("mappings", get(&receipt, "mappings")?.clone()),
                ("actor", J::s(owner)),
                ("manifest", J::s(&mid)),
            ]),
        ),
        ("history", J::Arr(history)),
        ("copy_history", J::Arr(copied_history)),
        ("events", J::Arr(events)),
        ("export_path", J::s(&export)),
        ("record_path", J::s(&records)),
        (
            "activation_path",
            J::s(&format!("{p}/extensions/activations/{aid}/history")),
        ),
        ("export", fin.clone()),
        ("import_path", J::s(&import_route)),
        (
            "import_request",
            with_key(&portable, "expected_manifest_id", J::s(&nextid)),
        ),
        ("receipt_response", receipt),
        ("outsider", J::s(&outsider)),
    ]))
}

/// Owner sees exact bundle/history; post-restore duplicate import is a replay.
pub fn verify_http(client: &Client, proof: &J) -> R<()> {
    ensure!(
        same(
            &expect(client.get(&text(proof, "export_path")?)?, 200)?,
            get(proof, "export")?
        ),
        "portable export differs after restore"
    );
    let record_path = text(proof, "record_path")?;
    let records = items(proof, "records")?;
    for (rid, key) in records.iter().zip(["history", "copy_history"]) {
        let rid = rid.as_str().ok_or("record id is not a string")?;
        let body = expect(client.get(&format!("{record_path}/{rid}/history"))?, 200)?;
        ensure!(
            same(get(&body, "items")?, get(proof, key)?),
            "{key} differs after restore"
        );
    }
    let events = expect(client.get(&text(proof, "activation_path")?)?, 200)?;
    ensure!(
        same(get(&events, "items")?, get(proof, "events")?),
        "activation history differs after restore"
    );
    let replay = expect(
        client.post(
            &text(proof, "import_path")?,
            Some(get(proof, "import_request")?),
        )?,
        200,
    )?;
    ensure!(
        same(
            &replay,
            &with_key(get(proof, "receipt_response")?, "replayed", J::Bool(true))
        ),
        "duplicate import after restore is not a replay"
    );
    Ok(())
}

pub fn verify_denied(client: &Client, proof: &J) -> R<()> {
    let first = items(proof, "records")?
        .first()
        .and_then(J::as_str)
        .ok_or("proof has no records")?
        .to_owned();
    for path in [
        text(proof, "export_path")?,
        text(proof, "activation_path")?,
        format!("{}/{first}/history", text(proof, "record_path")?),
    ] {
        let status = client.get(&path)?.status;
        ensure!(
            status == 403 || status == 404,
            "{path} answered {status}, expected 403 or 404"
        );
    }
    Ok(())
}

// ---------------------------------------------------------------- sessions

/// `identity.web_sessions` row for `user`, returning the `ovgs_<hex>.<secret>` token.
pub fn issue_session(db: &Db, user: &str) -> R<String> {
    let session_id = uuid4()?;
    let secret = format!("s_{}", token_urlsafe(32)?);
    let written = db.insert(&format!(
        "INSERT INTO identity.web_sessions \
           (id,user_id,identity_link_id,secret_hash,issued_at,expires_at) \
         SELECT {id}, user_id, id, decode('{digest}', 'hex'), now(), now()+interval '1 hour' \
         FROM identity.identity_links WHERE user_id={who} ORDER BY id LIMIT 1",
        id = lit(&session_id),
        digest = sha256_bytes(secret.as_bytes()),
        who = lit(user),
    ))?;
    ensure!(
        written == 1,
        "user {user} has no identity link to attach a session to"
    );
    Ok(format!("ovgs_{}.{secret}", session_id.replace('-', "")))
}

// ---------------------------------------------------------------- CLI

const USAGE: &str = "usage: ovg-ops r015-extension-oracle fingerprint --container C --user U --database D --proof proof.json
  prints the table fingerprints of one disposable fixture database (proof.json is the
  `seed` result of an r015-synthetic-drill run)";

pub fn run(rest: &[String]) -> i32 {
    let Some((command, tail)) = rest.split_first() else {
        eprintln!("{USAGE}");
        return 2;
    };
    if command != "fingerprint" {
        eprintln!("{USAGE}");
        return 2;
    }
    let parsed = match args::parse(tail, &["container", "user", "database", "proof"], &[]) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("error: {error}");
            return 2;
        }
    };
    let (container, user, database, proof) = match (
        parsed.req("container"),
        parsed.req("user"),
        parsed.req("database"),
        parsed.req_path("proof"),
    ) {
        (Ok(c), Ok(u), Ok(d), Ok(p)) => (c.to_owned(), u.to_owned(), d.to_owned(), p),
        (Err(e), ..) | (_, Err(e), ..) | (_, _, Err(e), _) | (_, _, _, Err(e)) => {
            eprintln!("error: {e}");
            return 2;
        }
    };
    let outcome = (|| -> R<J> {
        let proof =
            parse(&fs::read_to_string(&proof).map_err(|e| format!("{}: {e}", proof.display()))?)?;
        fingerprint(&Db::new(&container, &user, &database)?, &proof)
    })();
    match outcome {
        Ok(result) => {
            println!("{}", ovg_pyjson::dumps(&result));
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

    #[test]
    fn literals_escape_quotes() {
        assert_eq!(lit("o'brien"), "'o''brien'");
    }

    #[test]
    fn urlsafe_tokens_have_python_length() {
        // token_urlsafe(32) is 43 characters of the URL-safe alphabet.
        let token = token_urlsafe(32).unwrap();
        assert_eq!(token.len(), 43);
        assert!(token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
    }

    #[test]
    fn canonical_digest_normalises_integral_floats_and_key_order() {
        let a = parse(r#"{"b": 12.0, "a": [1, 2.5]}"#).unwrap();
        let b = parse(r#"{"a": [1, 2.5], "b": 12}"#).unwrap();
        assert_eq!(bundle_digest(&a).unwrap(), bundle_digest(&b).unwrap());
        assert_eq!(
            sha256_bytes(br#"{"a":[1,2.5],"b":12}"#),
            bundle_digest(&a).unwrap()
        );
        assert!(bundle_digest(&parse("9007199254740993").unwrap()).is_err());
    }

    #[test]
    fn identifiers_are_validated_before_any_docker_call() {
        assert!(Db::new("c", "openvietgis", "openvietgis_r015_src_ab12").is_ok());
        assert!(Db::new("c", "x", "postgres://u@h/db").is_err());
        assert!(Db::new("c", "x", "Upper").is_err());
    }

    #[test]
    fn with_key_replaces_in_place_or_appends() {
        let base = parse(r#"{"a": 1}"#).unwrap();
        assert_eq!(with_key(&base, "a", J::i(2)), parse(r#"{"a": 2}"#).unwrap());
        assert_eq!(with_key(&base, "b", J::i(3)).keys().unwrap(), ["a", "b"]);
    }
}
