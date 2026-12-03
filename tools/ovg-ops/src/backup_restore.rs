//! Native `tools/backup_restore.py` (R015 offline recovery drill): PostgreSQL dump plus
//! verified artifact bytes. The operator must quiesce writers/cleanup and use an
//! isolated instance for restore. Historical access is quarantined unless independently
//! reconciled with a separately attested current authority source. This tool never
//! activates a runtime.
//!
//! The Python module was library-only (imported by `tools/r015_synthetic_drill.py` and
//! `modules/house_numbering/tests/recovery/run_recovery.py`); the CLI below is added so
//! callers can shell out: `backup-restore backup ...` / `backup-restore restore ...`.
//! Both print the Python return value as JSON on stdout; any failure prints
//! `error: <message>` on stderr and exits 1 (the Python raised); usage errors exit 2.
//!
//! Layout, hashes and manifest bytes are those of Python: `database.sql`,
//! `artifacts/<key>`, `backup-manifest.json` (v4, `indent=2`, sorted keys, HMAC-SHA256
//! over `b"OpenVietGIS recovery manifest v4\0" + canonical JSON`). `pg_dump`, `psql`
//! and the `docker exec` wrapper stay subprocess calls with the same argv.
//!
//! UNVERIFIED: not compiled or run.
//!
//! shortcut: `Path.resolve()` is emulated (canonicalise the deepest existing ancestor,
//! lexical `..` for the rest); intermediate directories of `artifacts/<key>` get 0700
//! (Python: umask default); `created_at` is parsed as RFC 3339 (what `isoformat()` of a
//! tz-aware UTC value writes, plus a space separator). The key-file checks are unix-only
//! and fail closed elsewhere.

use crate::args;
use crate::consolidation::{
    dumps_default, hex, py_list_repr, rglob_all, sha256_hex, sha256_stream,
};
use crate::fsutil::rel_posix;
use crate::recovery::{
    reconciliation_sql, safe_human_authority, AUTHORITY_QUERY, GIS_AUTHORITY_QUERY,
    QUARANTINE_REPORT_QUERY,
};
use chrono::{DateTime, SecondsFormat, Utc};
use hmac::{Hmac, Mac};
use ovg_pyjson::{dumps_with, parse, same, Format, COMPACT_SORTED, J};
use sha2::{Digest as _, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

type R<T> = Result<T, String>;

const ARTIFACT_QUERY: &str = r#"
SELECT COALESCE(json_agg(row_to_json(a) ORDER BY storage_key, kind), '[]'::json)
FROM (
    SELECT storage_key, sha256, byte_size, 'source' AS kind, true AS required
    FROM transfers.source_assets
    UNION ALL
    SELECT storage_key, sha256, byte_size, 'derived', state = 'ready'
    FROM transfers.derived_artifacts
    UNION ALL
    SELECT storage_key, sha256, byte_size, 'print', true
    FROM cartography.print_exports
    UNION ALL
    SELECT storage_key, sha256, byte_size, 'cad', true
    FROM cad.conversions
    UNION ALL
    SELECT storage_key, sha256, byte_size, 'offline', true
    FROM field.offline_packages
) a;
"#;
const CAD_DOCUMENT_ARTIFACT_QUERY: &str = r#"
SELECT COALESCE(json_agg(row_to_json(a) ORDER BY storage_key, kind), '[]'::json)
FROM (
    SELECT storage_key, sha256, byte_size, 'cad_document' AS kind, true AS required
    FROM cad.document_versions
) a;
"#;
const DB_CHECK: &str = r#"
SELECT json_build_object(
    'revision', (SELECT version_num FROM alembic_version),
    'features', (SELECT count(*) FROM spatial.reference_features),
    'sources', (SELECT count(*) FROM spatial.data_sources),
    'layers', (SELECT count(*) FROM spatial.layers),
    'inconsistent_publications', (
      SELECT count(*) FROM (
        SELECT id FROM processing.jobs WHERE status<>'succeeded'
          AND (output_source_id IS NOT NULL OR output_layer_id IS NOT NULL)
        UNION ALL
        SELECT id FROM transfers.jobs WHERE status<>'succeeded'
          AND (artifact_id IS NOT NULL OR (kind='import' AND
            (target_source_id IS NOT NULL OR target_layer_id IS NOT NULL)))
        UNION ALL
        SELECT a.id FROM transfers.derived_artifacts a
        JOIN transfers.jobs j ON j.id=a.job_id
          AND j.organization_id=a.organization_id AND j.project_id=a.project_id
        WHERE a.state='ready' AND j.status<>'succeeded'
      ) partial
    ),
    'feature_fingerprint', (
      SELECT encode(sha256(convert_to(COALESCE(string_agg(
        encode(sha256(convert_to(jsonb_build_array(
          organization_id, project_id, source_id, feature_id, attributes,
          encode(ST_AsEWKB(geometry, 'NDR'), 'hex'), geometry_state,
          content_revision, schema_revision
        )::text, 'UTF8')), 'hex'), ''
        ORDER BY organization_id, project_id, source_id, feature_id), ''), 'UTF8')), 'hex')
      FROM spatial.reference_features
    ),
    'source_fingerprint', (
      SELECT encode(sha256(convert_to(COALESCE(string_agg(
        encode(sha256(convert_to(to_jsonb(s)::text,'UTF8')), 'hex'), ''
        ORDER BY s.id), ''), 'UTF8')), 'hex') FROM spatial.data_sources s
    ),
    'layer_fingerprint', (
      SELECT encode(sha256(convert_to(COALESCE(string_agg(
        encode(sha256(convert_to(to_jsonb(l)::text,'UTF8')), 'hex'), ''
        ORDER BY l.id), ''), 'UTF8')), 'hex') FROM spatial.layers l
    )
);
"#;

const MANIFEST_VERSION: i64 = 4;
const MANIFEST_CONTEXT: &[u8] = b"OpenVietGIS recovery manifest v4\x00";
const KEY_CONTEXT: &[u8] = b"OpenVietGIS recovery key identity v4";
const MANIFEST_MAX_BYTES: u64 = 64 * 1024 * 1024;
/// `json.dumps(value, indent=2, sort_keys=True)`.
const PRETTY_SORTED: Format = Format {
    indent: true,
    ascii: true,
    sort_keys: true,
};

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct FileDigest {
    pub(crate) sha256: String,
    pub(crate) byte_size: u64,
}
pub(crate) type Manifest = BTreeMap<String, FileDigest>;
pub(crate) type SqlFn<'a> = &'a dyn Fn(&str, &str, &str, &str) -> R<String>;

fn ioe(error: io::Error, path: &Path) -> String {
    if error.kind() == io::ErrorKind::AlreadyExists {
        format!("[Errno 17] File exists: '{}'", path.display())
    } else {
        format!("{error}: '{}'", path.display())
    }
}

fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// `re.fullmatch(first + rest{0,max_rest})` over ASCII classes.
fn shaped(text: &str, first: fn(char) -> bool, rest: fn(char) -> bool, max_rest: usize) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(first) && {
        let tail: Vec<char> = chars.collect();
        tail.len() <= max_rest && tail.iter().all(|c| rest(*c))
    }
}

fn lower_digit(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit()
}

fn digest(path: &Path) -> R<FileDigest> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
        return Err(format!("Not a regular backup file: {name}"));
    }
    let mut stream = File::open(path).map_err(|e| ioe(e, path))?;
    let (sha256, byte_size) = sha256_stream(&mut stream).map_err(|e| ioe(e, path))?;
    Ok(FileDigest { sha256, byte_size })
}

fn safe_key(key: &str) -> R<()> {
    let ok = shaped(
        key,
        lower_digit,
        |c| lower_digit(c) || matches!(c, '/' | '_' | '.' | '-'),
        199,
    ) && !key.split('/').any(|p| matches!(p, "" | "." | ".."));
    if ok {
        Ok(())
    } else {
        Err("Unsafe artifact storage key".to_owned())
    }
}

/// `Path.resolve()` (non-strict): symlinks resolved for the existing prefix.
pub(crate) fn resolve(path: &Path) -> R<PathBuf> {
    let absolute = std::path::absolute(path).map_err(|e| ioe(e, path))?;
    let mut base = PathBuf::new();
    for part in absolute.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                base.pop();
            }
            other => base.push(other),
        }
    }
    let mut tail = Vec::new();
    while !base.exists() {
        match base.file_name().map(ToOwned::to_owned) {
            Some(name) => tail.push(name),
            None => break,
        }
        if !base.pop() {
            break;
        }
    }
    let mut resolved = base.canonicalize().map_err(|e| ioe(e, &base))?;
    resolved.extend(tail.into_iter().rev());
    Ok(resolved)
}

fn disjoint(a: &Path, b: &Path) -> R<()> {
    let (a, b) = (resolve(a)?, resolve(b)?);
    if a == b || a.starts_with(&b) || b.starts_with(&a) {
        return Err("Backup and artifact roots must be disjoint".to_owned());
    }
    Ok(())
}

/// Hash every stored regular file, rejecting unreadable or unsafe trees.
fn compute_artifact_manifest(artifact_dir: &Path) -> R<Manifest> {
    if is_symlink(artifact_dir) || !artifact_dir.is_dir() {
        return Err("Artifact directory missing or unsafe".to_owned());
    }
    let mut manifest = Manifest::new();
    for path in rglob_all(artifact_dir)? {
        let meta = fs::symlink_metadata(&path).map_err(|e| ioe(e, &path))?;
        if meta.file_type().is_symlink() {
            return Err("Artifact symbolic links are forbidden".to_owned());
        }
        if meta.is_dir() {
            continue;
        }
        let key = rel_posix(artifact_dir, &path);
        safe_key(&key)?;
        manifest.insert(key, digest(&path)?);
    }
    Ok(manifest)
}

fn manifest_json(manifest: &Manifest) -> J {
    J::Obj(
        manifest
            .iter()
            .map(|(k, d)| {
                (
                    k.clone(),
                    J::obj(vec![
                        ("sha256", J::s(&d.sha256)),
                        ("byte_size", J::i(d.byte_size as i64)),
                    ]),
                )
            })
            .collect(),
    )
}

pub(crate) fn manifest_from_json(value: &J) -> R<Manifest> {
    let invalid = || "Invalid backup manifest".to_owned();
    let mut manifest = Manifest::new();
    for (key, row) in value.as_object().ok_or_else(invalid)? {
        let sha256 = row.get("sha256").and_then(J::as_str).ok_or_else(invalid)?;
        let size = row
            .get("byte_size")
            .and_then(J::as_i64)
            .ok_or_else(invalid)?;
        manifest.insert(
            key.clone(),
            FileDigest {
                sha256: sha256.to_owned(),
                byte_size: u64::try_from(size).map_err(|_| invalid())?,
            },
        );
    }
    Ok(manifest)
}

fn exclusive(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

fn mkdir(path: &Path, recursive: bool) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(recursive);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

pub(crate) fn copy_verified(source: &Path, target: &Path, expected: &Manifest) -> R<()> {
    if compute_artifact_manifest(source)? != *expected {
        return Err("Artifact manifest missing, extra, or corrupt files".to_owned());
    }
    mkdir(target, false).map_err(|e| ioe(e, target))?;
    for key in expected.keys() {
        safe_key(key)?;
        let destination = target.join(key);
        if let Some(parent) = destination.parent() {
            mkdir(parent, true).map_err(|e| ioe(e, parent))?;
        }
        let mut from = File::open(source.join(key)).map_err(|e| ioe(e, &source.join(key)))?;
        let mut to = exclusive(&destination).map_err(|e| ioe(e, &destination))?;
        io::copy(&mut from, &mut to).map_err(|e| ioe(e, &destination))?;
        to.flush().map_err(|e| ioe(e, &destination))?;
        to.sync_all().map_err(|e| ioe(e, &destination))?;
    }
    if compute_artifact_manifest(target)? != *expected {
        return Err("Copied artifact verification failed".to_owned());
    }
    Ok(())
}

/// Publish the completion marker atomically, after durable bytes. A partial marker is
/// never a valid backup; neither path may overwrite an older file.
fn finish_manifest(root: &Path, manifest: &J) -> R<()> {
    let staged = root.join(".backup-manifest-staged");
    let mut stream = exclusive(&staged).map_err(|e| ioe(e, &staged))?;
    stream
        .write_all(dumps_with(manifest, PRETTY_SORTED).as_bytes())
        .and_then(|()| stream.flush())
        .and_then(|()| stream.sync_all())
        .map_err(|e| ioe(e, &staged))?;
    let marker = root.join("backup-manifest.json");
    fs::hard_link(&staged, &marker).map_err(|e| ioe(e, &marker))?;
    fs::remove_file(&staged).map_err(|e| ioe(e, &staged))?;
    #[cfg(unix)]
    {
        File::open(root)
            .and_then(|directory| directory.sync_all())
            .map_err(|e| ioe(e, root))?;
    }
    Ok(())
}

#[cfg(unix)]
fn read_key_file(path: &Path) -> R<Vec<u8>> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let unavailable = |_: io::Error| "Independent manifest key is unavailable or unsafe".to_owned();
    // A symlink may not choose its own trust root (O_NOFOLLOW), nor block on a FIFO.
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(unavailable)?;
    let info = file.metadata().map_err(unavailable)?;
    // SAFETY: geteuid has no preconditions and cannot fail.
    let euid = unsafe { libc::geteuid() };
    if !info.is_file() || info.uid() != euid || info.mode() & 0o077 != 0 || info.nlink() != 1 {
        return Err("Manifest key must be a private operator-owned regular file".to_owned());
    }
    let mut key = Vec::new();
    file.take(33).read_to_end(&mut key).map_err(unavailable)?;
    Ok(key)
}

#[cfg(not(unix))]
fn read_key_file(_path: &Path) -> R<Vec<u8>> {
    Err("Independent manifest key is unavailable or unsafe".to_owned())
}

/// Read an independent, operator-managed 256-bit key, never backup material.
fn load_manifest_key(key_file: &Path, data_roots: &[&Path]) -> R<Vec<u8>> {
    for root in data_roots {
        disjoint(key_file, root)?;
    }
    let key = read_key_file(key_file)?;
    if key.len() != 32 {
        return Err("Manifest key must contain exactly 32 random bytes".to_owned());
    }
    Ok(key)
}

fn validate_provenance(provenance: &str) -> R<()> {
    let ok = shaped(
        provenance,
        lower_digit,
        |c| lower_digit(c) || matches!(c, '_' | '.' | '-'),
        127,
    );
    if ok {
        Ok(())
    } else {
        Err("Explicit trusted backup provenance identifier required".to_owned())
    }
}

fn hmac_sha256(key: &[u8], message: &[u8]) -> Vec<u8> {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(message);
    mac.finalize().into_bytes().to_vec()
}

fn key_id(key: &[u8]) -> String {
    hex(&hmac_sha256(key, KEY_CONTEXT))
}

fn has_nonfinite(value: &J) -> bool {
    match value {
        J::Float(text) => text.parse::<f64>().map_or(true, |f| !f.is_finite()),
        J::Arr(items) => items.iter().any(has_nonfinite),
        J::Obj(entries) => entries.iter().any(|(_, v)| has_nonfinite(v)),
        _ => false,
    }
}

/// `json.dumps(sort_keys=True, separators=(",", ":"), ensure_ascii=True, allow_nan=False)`.
fn canonical_manifest(manifest: &J) -> R<Vec<u8>> {
    if has_nonfinite(manifest) {
        return Err("Invalid backup manifest".to_owned());
    }
    Ok(dumps_with(manifest, COMPACT_SORTED).into_bytes())
}

/// Dict union `base | extra`: existing keys keep their position, new keys append.
fn merged(base: &J, extra: Vec<(&str, J)>) -> R<J> {
    let mut entries = base.as_object().ok_or("Invalid backup manifest")?.clone();
    for (key, value) in extra {
        match entries.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = value,
            None => entries.push((key.to_owned(), value)),
        }
    }
    Ok(J::Obj(entries))
}

fn authenticate_manifest(manifest: &J, key: &[u8], provenance: &str) -> R<J> {
    validate_provenance(provenance)?;
    let payload = merged(
        manifest,
        vec![
            ("manifest_version", J::i(MANIFEST_VERSION)),
            ("provenance", J::s(provenance)),
            ("key_id", J::s(&key_id(key))),
        ],
    )?;
    let mut message = MANIFEST_CONTEXT.to_vec();
    message.extend(canonical_manifest(&payload)?);
    merged(
        &payload,
        vec![(
            "manifest_hmac_sha256",
            J::s(&hex(&hmac_sha256(key, &message))),
        )],
    )
}

/// True when some object has two members with the same decoded name (the CPython
/// `object_pairs_hook` check; ovg-pyjson keeps the last value silently). Expects text
/// that already parsed as JSON.
fn has_duplicate_member(text: &str) -> bool {
    struct Frame {
        keys: Option<BTreeSet<String>>,
        expect_key: bool,
    }
    let bytes = text.as_bytes();
    let mut stack: Vec<Frame> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                stack.push(Frame {
                    keys: Some(BTreeSet::new()),
                    expect_key: true,
                });
                i += 1;
            }
            b'[' => {
                stack.push(Frame {
                    keys: None,
                    expect_key: false,
                });
                i += 1;
            }
            b'}' | b']' => {
                stack.pop();
                i += 1;
            }
            b',' => {
                if let Some(frame) = stack.last_mut().filter(|f| f.keys.is_some()) {
                    frame.expect_key = true;
                }
                i += 1;
            }
            b'"' => {
                let start = i;
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
                let end = i.min(bytes.len());
                if let Some(frame) = stack
                    .last_mut()
                    .filter(|f| f.keys.is_some() && f.expect_key)
                {
                    frame.expect_key = false;
                    if let Ok(J::Str(name)) = parse(&text[start..end]) {
                        if !frame.keys.as_mut().is_some_and(|keys| keys.insert(name)) {
                            return true;
                        }
                    }
                }
            }
            _ => i += 1,
        }
    }
    false
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn read_authenticated_manifest(path: &Path, key: &[u8], provenance: &str) -> R<J> {
    validate_provenance(provenance)?;
    if !fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
        return Err("Backup completion marker is missing or unsafe".to_owned());
    }
    let mut encoded = Vec::new();
    File::open(path)
        .and_then(|f| f.take(MANIFEST_MAX_BYTES + 1).read_to_end(&mut encoded))
        .map_err(|e| ioe(e, path))?;
    if encoded.len() as u64 > MANIFEST_MAX_BYTES {
        return Err("Backup manifest exceeds supported size".to_owned());
    }
    let invalid = || "Invalid backup manifest".to_owned();
    let text = String::from_utf8(encoded).map_err(|_| invalid())?;
    let manifest = parse(&text).map_err(|_| invalid())?;
    if has_duplicate_member(&text) {
        return Err("Duplicate member in backup manifest".to_owned());
    }
    let unsupported =
        || "Incomplete or unsupported backup format; create a signed v4 snapshot".to_owned();
    let J::Obj(mut entries) = manifest else {
        return Err(unsupported());
    };
    if entries
        .iter()
        .find(|(k, _)| k == "manifest_version")
        .and_then(|(_, v)| v.as_i64())
        != Some(MANIFEST_VERSION)
    {
        return Err(unsupported());
    }
    let mac = entries
        .iter()
        .position(|(k, _)| k == "manifest_hmac_sha256")
        .map(|index| entries.remove(index).1);
    let body = J::Obj(entries);
    let mut message = MANIFEST_CONTEXT.to_vec();
    message.extend(canonical_manifest(&body)?);
    let expected = hex(&hmac_sha256(key, &message));
    let mac = match mac {
        Some(J::Str(mac))
            if mac.len() == 64 && mac.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) =>
        {
            mac
        }
        _ => return Err("Missing or invalid backup manifest authentication".to_owned()),
    };
    if !constant_time_eq(mac.as_bytes(), expected.as_bytes()) {
        return Err("Backup manifest authentication failed".to_owned());
    }
    if body.get("key_id").and_then(J::as_str) != Some(key_id(key).as_str())
        || body.get("provenance").and_then(J::as_str) != Some(provenance)
    {
        return Err("Backup key or provenance mismatch".to_owned());
    }
    Ok(body)
}

fn field<'a>(manifest: &'a J, name: &str) -> R<&'a J> {
    manifest
        .get(name)
        .ok_or_else(|| format!("Invalid backup manifest: missing '{name}'"))
}

fn field_str<'a>(manifest: &'a J, name: &str) -> R<&'a str> {
    field(manifest, name)?
        .as_str()
        .ok_or_else(|| format!("Invalid backup manifest: '{name}' is not a string"))
}

/// Verify the exact private copy that will be interpreted by privileged psql.
fn stage_verified_dump(path: &Path, target: &mut File, manifest: &J) -> R<()> {
    let mismatch = || "Backup SQL dump integrity mismatch".to_owned();
    if !fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
        return Err("Backup SQL dump missing or unsafe".to_owned());
    }
    let expected_bytes = field(manifest, "dump_bytes")?
        .as_i64()
        .ok_or_else(mismatch)? as u64;
    let mut source = File::open(path).map_err(|e| ioe(e, path))?;
    let mut sha = Sha256::new();
    let mut size = 0u64;
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let n = source.read(&mut buffer).map_err(|e| ioe(e, path))?;
        if n == 0 {
            break;
        }
        size += n as u64;
        if size > expected_bytes {
            return Err(mismatch());
        }
        sha.update(&buffer[..n]);
        target.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
    }
    if hex(&sha.finalize()) != field_str(manifest, "dump_sha256")? || size != expected_bytes {
        return Err(mismatch());
    }
    target.flush().map_err(|e| e.to_string())?;
    target.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    Ok(())
}

fn validate_db_identifier(name: &str) -> R<()> {
    let ok = shaped(
        name,
        |c| c.is_ascii_lowercase(),
        |c| lower_digit(c) || c == '_',
        62,
    );
    if ok {
        Ok(())
    } else {
        Err("Database/user must be a PostgreSQL identifier, not a connection URI".to_owned())
    }
}

fn status_error(argv: &[String], code: Option<i32>) -> String {
    format!(
        "Command '{}' returned non-zero exit status {}.",
        py_list_repr(argv),
        code.unwrap_or(-1)
    )
}

fn spawn_error(argv: &[String], error: io::Error) -> String {
    format!("{error}: '{}'", argv[0])
}

fn argv(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|p| (*p).to_owned()).collect()
}

fn command(argv: &[String]) -> Command {
    let mut command = Command::new(&argv[0]);
    command.args(&argv[1..]);
    command
}

pub(crate) fn sql(container: &str, user: &str, database: &str, query: &str) -> R<String> {
    validate_db_identifier(user)?;
    validate_db_identifier(database)?;
    let argv = argv(&[
        "docker",
        "exec",
        container,
        "psql",
        "-X",
        "-U",
        user,
        "-d",
        database,
        "-v",
        "ON_ERROR_STOP=1",
        "-tAc",
        query,
    ]);
    let output = command(&argv).output().map_err(|e| spawn_error(&argv, e))?;
    if !output.status.success() {
        return Err(status_error(&argv, output.status.code()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn sql_script(container: &str, user: &str, database: &str, script: &str) -> R<()> {
    let argv = argv(&[
        "docker",
        "exec",
        "-i",
        container,
        "psql",
        "-X",
        "-U",
        user,
        "-d",
        database,
        "-v",
        "ON_ERROR_STOP=1",
    ]);
    let mut child = command(&argv)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| spawn_error(&argv, e))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(script.as_bytes())
            .map_err(|e| e.to_string())?;
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(status_error(&argv, output.status.code()));
    }
    Ok(())
}

/// `json.loads(text.splitlines()[-1])`.
fn last_json(text: &str) -> R<J> {
    let line = text.lines().last().ok_or("psql returned no output")?;
    parse(line).map_err(|e| format!("psql returned invalid JSON: {e}"))
}

fn authority(run: SqlFn, container: &str, user: &str, database: &str) -> R<J> {
    let snapshot = last_json(&run(
        container,
        user,
        database,
        &format!("SET row_security=off; {AUTHORITY_QUERY}"),
    )?)?;
    // Pre-0023 backups retain their original fingerprint format. A newer authority
    // snapshot must include the finer GIS permission envelope.
    let scoped = run(
        container,
        user,
        database,
        "SELECT to_regclass('gis_access.scoped_members') IS NOT NULL",
    )?;
    if scoped != "t" {
        return Ok(snapshot);
    }
    let policy = run(
        container,
        user,
        database,
        &format!("SET row_security=off; {GIS_AUTHORITY_QUERY}"),
    )?;
    let line = policy.lines().last().ok_or("psql returned no output")?;
    merged(&snapshot, vec![("gis_access", J::s(line))])
}

fn json_rows(value: J) -> R<Vec<J>> {
    match value {
        J::Arr(items) => Ok(items),
        _ => Err("psql returned a non-array artifact inventory".to_owned()),
    }
}

pub(crate) fn inventory(run: SqlFn, container: &str, user: &str, database: &str) -> R<(Vec<J>, J)> {
    let query = |text: &str| {
        run(
            container,
            user,
            database,
            &format!("SET row_security=off; {text}"),
        )
    };
    let mut references = json_rows(last_json(&query(ARTIFACT_QUERY)?)?)?;
    let checks = last_json(&query(DB_CHECK)?)?;
    let has_cad_documents = run(
        container,
        user,
        database,
        "SELECT to_regclass('cad.document_versions') IS NOT NULL",
    )? == "t";
    let revision = checks.get("revision").and_then(J::as_str);
    if has_cad_documents
        || matches!(
            revision,
            Some("0029_cad_documents" | "0032_unified_collaboration")
        )
    {
        // An unexpectedly missing table on the current schema fails closed.
        references.extend(json_rows(last_json(&query(CAD_DOCUMENT_ARTIFACT_QUERY)?)?)?);
        let mut keyed = Vec::new();
        for reference in references {
            let name = |k: &str| {
                reference
                    .get(k)
                    .and_then(J::as_str)
                    .map(str::to_owned)
                    .ok_or_else(|| format!("artifact reference missing '{k}'"))
            };
            keyed.push(((name("storage_key")?, name("kind")?), reference));
        }
        keyed.sort_by(|a, b| a.0.cmp(&b.0));
        references = keyed.into_iter().map(|(_, r)| r).collect();
    }
    let inconsistent = checks
        .get("inconsistent_publications")
        .ok_or("database check missing 'inconsistent_publications'")?;
    if inconsistent.truthy() {
        return Err("Snapshot contains a partially published unsuccessful job".to_owned());
    }
    Ok((references, checks))
}

fn verify_references(references: &[J], files: &Manifest) -> R<()> {
    for reference in references {
        let key = reference
            .get("storage_key")
            .and_then(J::as_str)
            .ok_or("Unsafe artifact storage key")?;
        safe_key(key)?;
        let required = reference
            .get("required")
            .ok_or("artifact reference missing 'required'")?;
        if !files.contains_key(key) && !required.truthy() {
            continue;
        }
        let matches = files.get(key).is_some_and(|stored| {
            reference.get("sha256").and_then(J::as_str) == Some(stored.sha256.as_str())
                && reference.get("byte_size").and_then(J::as_i64)
                    == i64::try_from(stored.byte_size).ok()
        });
        if !matches {
            return Err(format!(
                "Database artifact reference missing or corrupt: {key}"
            ));
        }
    }
    Ok(())
}

fn isoformat(time: &DateTime<Utc>) -> String {
    let format = if time.timestamp_subsec_micros() == 0 {
        SecondsFormat::Secs
    } else {
        SecondsFormat::Micros
    };
    time.to_rfc3339_opts(format, false)
}

fn same_inventory(a: &(Vec<J>, J), b: &(Vec<J>, J)) -> bool {
    same(&J::Arr(a.0.clone()), &J::Arr(b.0.clone())) && same(&a.1, &b.1)
}

fn fingerprint(authority: &J) -> String {
    sha256_hex(dumps_default(authority, true).as_bytes())
}

pub struct BackupArgs {
    pub container_name: String,
    pub db_user: String,
    pub db_name: String,
    pub artifact_dir: PathBuf,
    pub backup_dir: PathBuf,
    pub manifest_key_file: PathBuf,
    pub provenance: String,
    pub quiesced: bool,
}

/// Create a recoverable set; a completed manifest is written last.
pub fn backup_docker_postgres_and_artifacts(a: &BackupArgs) -> R<J> {
    if !a.quiesced {
        return Err("Quiesce all database/artifact writers and expiry cleanup first".to_owned());
    }
    disjoint(&a.artifact_dir, &a.backup_dir)?;
    validate_provenance(&a.provenance)?;
    let key = load_manifest_key(&a.manifest_key_file, &[&a.backup_dir, &a.artifact_dir])?;
    validate_db_identifier(&a.db_user)?;
    validate_db_identifier(&a.db_name)?;
    let started = Utc::now();
    let (container, user, name) = (
        a.container_name.as_str(),
        a.db_user.as_str(),
        a.db_name.as_str(),
    );
    let first = inventory(&sql, container, user, name)?;
    let snapshot = authority(&sql, container, user, name)?;
    let files = compute_artifact_manifest(&a.artifact_dir)?;
    verify_references(&first.0, &files)?;
    mkdir(&a.backup_dir, false).map_err(|e| ioe(e, &a.backup_dir))?;
    let dump = a.backup_dir.join("database.sql");
    let out = exclusive(&dump).map_err(|e| ioe(e, &dump))?;
    let dump_argv = argv(&[
        "docker", "exec", container, "pg_dump", "-U", user, "-d", name,
    ]);
    let status = command(&dump_argv)
        .stdout(Stdio::from(out.try_clone().map_err(|e| ioe(e, &dump))?))
        .stderr(Stdio::null())
        .status()
        .map_err(|e| spawn_error(&dump_argv, e))?;
    if !status.success() {
        return Err(status_error(&dump_argv, status.code()));
    }
    out.sync_all().map_err(|e| ioe(e, &dump))?;
    copy_verified(&a.artifact_dir, &a.backup_dir.join("artifacts"), &files)?;
    if !same_inventory(&inventory(&sql, container, user, name)?, &first) {
        return Err("Database changed during backup".to_owned());
    }
    if !same(&authority(&sql, container, user, name)?, &snapshot) {
        return Err("Authority changed during backup".to_owned());
    }
    if compute_artifact_manifest(&a.artifact_dir)? != files {
        return Err("Artifact store changed during backup".to_owned());
    }
    let dump_digest = digest(&dump)?;
    let meta = J::obj(vec![
        ("created_at", J::s(&isoformat(&started))),
        ("consistency", J::s("operator-attested-quiesced")),
        ("database", J::s(name)),
        ("dump_file", J::s("database.sql")),
        ("dump_sha256", J::s(&dump_digest.sha256)),
        ("dump_bytes", J::i(dump_digest.byte_size as i64)),
        ("artifact_count", J::i(files.len() as i64)),
        ("artifacts", manifest_json(&files)),
        ("references", J::Arr(first.0)),
        ("database_checks", first.1),
        ("authority_fingerprint", J::s(&fingerprint(&snapshot))),
        ("authorization_reconciled", J::Bool(false)),
    ]);
    let authenticated = authenticate_manifest(&meta, &key, &a.provenance)?;
    if dumps_with(&authenticated, PRETTY_SORTED).len() as u64 > MANIFEST_MAX_BYTES {
        return Err("Backup manifest exceeds supported size".to_owned());
    }
    finish_manifest(&a.backup_dir, &authenticated)?;
    Ok(authenticated)
}

pub struct RestoreArgs {
    pub container_name: String,
    pub db_user: String,
    pub restore_db_name: String,
    pub backup_dir: PathBuf,
    pub restore_artifact_dir: PathBuf,
    pub manifest_key_file: PathBuf,
    pub expected_provenance: String,
    pub isolated_target_confirmed: bool,
    /// `(container, user, database)` of an attested independent current authority.
    pub current_authority: Option<(String, String, String)>,
    pub current_authority_confirmed: bool,
}

struct Prepared {
    manifest: J,
    files: Manifest,
    created_at: DateTime<Utc>,
    verified_sql: File,
}

/// An anonymous private file (`tempfile.TemporaryFile`): created 0600, unlinked at once.
fn anonymous_tempfile() -> R<File> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let path = std::env::temp_dir().join(format!(
        "ovg-verified-sql-{}-{nanos}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(&path).map_err(|e| ioe(e, &path))?;
    let _ = fs::remove_file(&path);
    Ok(file)
}

/// Every check that must pass before a restore target may be created: no database or
/// docker call happens here.
fn prepare_restore(a: &RestoreArgs) -> R<Prepared> {
    if !a.isolated_target_confirmed {
        return Err("Confirm a dedicated isolated instance, not an application runtime".to_owned());
    }
    disjoint(&a.backup_dir, &a.restore_artifact_dir)?;
    if is_symlink(&a.backup_dir) || !a.backup_dir.is_dir() {
        return Err("Backup root missing or unsafe".to_owned());
    }
    let key = load_manifest_key(
        &a.manifest_key_file,
        &[&a.backup_dir, &a.restore_artifact_dir],
    )?;
    let manifest = read_authenticated_manifest(
        &a.backup_dir.join("backup-manifest.json"),
        &key,
        &a.expected_provenance,
    )?;
    if a.current_authority.is_some() != a.current_authority_confirmed {
        return Err("Explicitly confirm an independent current authority source".to_owned());
    }
    validate_db_identifier(&a.db_user)?;
    if let Some((_, authority_user, authority_db)) = &a.current_authority {
        validate_db_identifier(authority_user)?;
        validate_db_identifier(authority_db)?;
        if *authority_db == a.restore_db_name {
            return Err("A restored historical database is not current authority".to_owned());
        }
    }
    let name = a.restore_db_name.as_str();
    if validate_db_identifier(name).is_err()
        || name == field_str(&manifest, "database")?
        || matches!(name, "postgres" | "template0" | "template1")
    {
        return Err("Unsafe or non-isolated restore database name".to_owned());
    }
    let stamp = field_str(&manifest, "created_at")?;
    let created_at = DateTime::parse_from_rfc3339(&stamp.replacen(' ', "T", 1))
        .map_err(|_| "Invalid backup consistency timestamp".to_owned())?
        .with_timezone(&Utc);
    if created_at > Utc::now() {
        return Err("Invalid backup consistency timestamp".to_owned());
    }
    if manifest.get("dump_file").and_then(J::as_str) != Some("database.sql") {
        return Err("Invalid dump file".to_owned());
    }
    let files = manifest_from_json(field(&manifest, "artifacts")?)?;
    if field(&manifest, "artifact_count")?.as_i64() != i64::try_from(files.len()).ok() {
        return Err("Backup artifact count mismatch".to_owned());
    }
    let references = field(&manifest, "references")?
        .as_array()
        .ok_or("Invalid backup manifest: 'references' is not an array")?;
    verify_references(references, &files)?;
    if fs::symlink_metadata(&a.restore_artifact_dir).is_ok() {
        return Err("Restore artifact target already exists".to_owned());
    }
    if compute_artifact_manifest(&a.backup_dir.join("artifacts"))? != files {
        return Err("Backup artifact integrity mismatch".to_owned());
    }
    // Never pass a path from mutable backup storage to privileged psql after
    // verification. Stage exact authenticated bytes in a private anonymous file.
    let mut verified_sql = anonymous_tempfile()?;
    stage_verified_dump(
        &a.backup_dir.join("database.sql"),
        &mut verified_sql,
        &manifest,
    )?;
    Ok(Prepared {
        manifest,
        files,
        created_at,
        verified_sql,
    })
}

/// Restore new targets and quarantine historical authority/jobs.
///
/// To retain unchanged human authority, an operator must separately attest that
/// `current_authority` is a trusted current source, frozen during comparison. Otherwise
/// the database stays deny-all.
pub fn verify_isolated_restore_docker(a: &RestoreArgs) -> R<J> {
    let started = Instant::now();
    let prepared = prepare_restore(a)?;
    let name = a.restore_db_name.as_str();
    let (container, user) = (a.container_name.as_str(), a.db_user.as_str());
    // Create atomically closed to all connections, then revoke runtime/PUBLIC before
    // opening for the restore owner. Existing names fail, never DROP.
    sql(
        container,
        user,
        "postgres",
        &format!("CREATE DATABASE \"{name}\" TEMPLATE template0 ALLOW_CONNECTIONS false;"),
    )?;
    match restore_verified(a, prepared, started) {
        Ok(result) => Ok(result),
        Err(error) => {
            // Never drop a target. A partial or failed recovery cannot remain
            // connectable; the operator inspects it only after explicit isolation.
            let closed = sql(
                container,
                user,
                "postgres",
                &format!("ALTER DATABASE \"{name}\" ALLOW_CONNECTIONS false;"),
            );
            match closed {
                Ok(_) => Err(error),
                Err(second) => Err(format!(
                    "{error}; additionally could not close the restore database: {second}"
                )),
            }
        }
    }
}

fn restore_verified(a: &RestoreArgs, prepared: Prepared, started: Instant) -> R<J> {
    let Prepared {
        manifest,
        files,
        created_at,
        verified_sql,
    } = prepared;
    let name = a.restore_db_name.as_str();
    let (container, user) = (a.container_name.as_str(), a.db_user.as_str());
    sql(
        container,
        user,
        "postgres",
        &format!("REVOKE CONNECT ON DATABASE \"{name}\" FROM PUBLIC, openvietgis_runtime;"),
    )?;
    let privilege = sql(
        container,
        user,
        "postgres",
        &format!("SELECT has_database_privilege('openvietgis_runtime', '{name}', 'CONNECT')"),
    )?;
    if privilege != "f" {
        return Err("Runtime role still has database CONNECT privilege".to_owned());
    }
    sql(
        container,
        user,
        "postgres",
        &format!("ALTER DATABASE \"{name}\" ALLOW_CONNECTIONS true;"),
    )?;
    let restore_argv = argv(&[
        "docker",
        "exec",
        "-i",
        container,
        "psql",
        "-X",
        "-U",
        user,
        "-d",
        name,
        "-v",
        "ON_ERROR_STOP=1",
    ]);
    let output = command(&restore_argv)
        .stdin(Stdio::from(verified_sql))
        .output()
        .map_err(|e| spawn_error(&restore_argv, e))?;
    if !output.status.success() {
        return Err(status_error(&restore_argv, output.status.code()));
    }
    let inventory_now = inventory(&sql, container, user, name)?;
    let manifest_refs = J::Arr(
        field(&manifest, "references")?
            .as_array()
            .cloned()
            .unwrap_or_default(),
    );
    if !same(&J::Arr(inventory_now.0.clone()), &manifest_refs)
        || !same(&inventory_now.1, field(&manifest, "database_checks")?)
    {
        return Err("Restored database inventory mismatch".to_owned());
    }
    let old_authority = authority(&sql, container, user, name)?;
    if fingerprint(&old_authority) != field_str(&manifest, "authority_fingerprint")? {
        return Err("Restored authority inventory mismatch".to_owned());
    }
    let current = |c: &(String, String, String)| authority(&sql, &c.0, &c.1, &c.2);
    let latest = a.current_authority.as_ref().map(current).transpose()?;
    let (users, members) = safe_human_authority(&old_authority, latest.as_ref())?;
    sql_script(
        container,
        user,
        name,
        &reconciliation_sql(&users, &members)?,
    )?;
    if let (Some(source), Some(before)) = (&a.current_authority, &latest) {
        if !same(&current(source)?, before) {
            // Authority source changed despite attestation; leave deny-all, no certification.
            sql_script(container, user, name, &reconciliation_sql(&[], &[])?)?;
            return Err("Current authority changed during reconciliation".to_owned());
        }
    }
    let quarantine_report = last_json(&sql(
        container,
        user,
        name,
        &format!("SET row_security=off; {QUARANTINE_REPORT_QUERY}"),
    )?)?;
    if !same_inventory(&inventory(&sql, container, user, name)?, &inventory_now) {
        return Err("Reconciliation unexpectedly changed spatial data or artifacts".to_owned());
    }
    copy_verified(
        &a.backup_dir.join("artifacts"),
        &a.restore_artifact_dir,
        &files,
    )?;
    verify_references(
        &inventory_now.0,
        &compute_artifact_manifest(&a.restore_artifact_dir)?,
    )?;
    let age = Utc::now().signed_duration_since(created_at);
    let age_seconds = age
        .num_microseconds()
        .map_or(age.num_seconds() as f64, |us| us as f64 / 1e6);
    Ok(J::obj(vec![
        (
            "restored_alembic_revision",
            inventory_now
                .1
                .get("revision")
                .cloned()
                .ok_or("database check missing 'revision'")?,
        ),
        ("database_checks", inventory_now.1.clone()),
        ("manifest_authenticated", J::Bool(true)),
        ("manifest_key_id", J::s(field_str(&manifest, "key_id")?)),
        (
            "backup_provenance",
            J::s(field_str(&manifest, "provenance")?),
        ),
        ("dump_sha256_verified", J::Bool(true)),
        ("restored_artifact_count", J::i(files.len() as i64)),
        (
            "artifact_references_verified",
            J::i(inventory_now.0.len() as i64),
        ),
        ("isolated_restore_passed", J::Bool(true)),
        (
            "elapsed_seconds",
            J::Float(started.elapsed().as_secs_f64().to_string()),
        ),
        ("snapshot_age_seconds", J::Float(age_seconds.to_string())),
        ("authority_quarantined", J::Bool(true)),
        ("quarantine_report", quarantine_report),
        (
            "authorization_reconciled",
            J::Bool(a.current_authority_confirmed),
        ),
        (
            "authorization_reconciliation_scope",
            J::s("database_human_authority_intersection"),
        ),
        ("runtime_activation_performed", J::Bool(false)),
        ("production_ready", J::Bool(false)),
    ]))
}

const USAGE: &str = "usage: ovg-ops backup-restore backup --container C --db-user U --db-name N --artifact-dir D --backup-dir D --manifest-key-file F --provenance P [--quiesced]
       ovg-ops backup-restore restore --container C --db-user U --restore-db-name N --backup-dir D --restore-artifact-dir D --manifest-key-file F --expected-provenance P [--isolated-target-confirmed] [--current-authority-container C --current-authority-user U --current-authority-db N --current-authority-confirmed]";

/// Failure of one CLI action: the exit code (2 usage, 1 operation) and the message.
type Cli = (i32, String);

fn opt_text(parsed: &args::Args, name: &str) -> Result<String, Cli> {
    parsed.req(name).map(str::to_owned).map_err(|e| (2, e))
}

fn backup_command(parsed: &args::Args) -> Result<J, Cli> {
    let a = BackupArgs {
        container_name: opt_text(parsed, "container")?,
        db_user: opt_text(parsed, "db-user")?,
        db_name: opt_text(parsed, "db-name")?,
        artifact_dir: opt_text(parsed, "artifact-dir")?.into(),
        backup_dir: opt_text(parsed, "backup-dir")?.into(),
        manifest_key_file: opt_text(parsed, "manifest-key-file")?.into(),
        provenance: opt_text(parsed, "provenance")?,
        quiesced: parsed.opt("quiesced").is_some(),
    };
    backup_docker_postgres_and_artifacts(&a).map_err(|e| (1, e))
}

fn restore_command(parsed: &args::Args) -> Result<J, Cli> {
    let current_authority = match [
        parsed.opt("current-authority-container"),
        parsed.opt("current-authority-user"),
        parsed.opt("current-authority-db"),
    ] {
        [Some(c), Some(u), Some(d)] => Some((c.to_owned(), u.to_owned(), d.to_owned())),
        [None, None, None] => None,
        _ => {
            return Err((
                2,
                "--current-authority-container/-user/-db must be given together".to_owned(),
            ))
        }
    };
    let a = RestoreArgs {
        container_name: opt_text(parsed, "container")?,
        db_user: opt_text(parsed, "db-user")?,
        restore_db_name: opt_text(parsed, "restore-db-name")?,
        backup_dir: opt_text(parsed, "backup-dir")?.into(),
        restore_artifact_dir: opt_text(parsed, "restore-artifact-dir")?.into(),
        manifest_key_file: opt_text(parsed, "manifest-key-file")?.into(),
        expected_provenance: opt_text(parsed, "expected-provenance")?,
        isolated_target_confirmed: parsed.opt("isolated-target-confirmed").is_some(),
        current_authority,
        current_authority_confirmed: parsed.opt("current-authority-confirmed").is_some(),
    };
    verify_isolated_restore_docker(&a).map_err(|e| (1, e))
}

pub fn run(rest: &[String]) -> i32 {
    let parsed = match args::parse(
        rest,
        &[
            "container",
            "db-user",
            "db-name",
            "artifact-dir",
            "backup-dir",
            "manifest-key-file",
            "provenance",
            "restore-db-name",
            "restore-artifact-dir",
            "expected-provenance",
            "current-authority-container",
            "current-authority-user",
            "current-authority-db",
        ],
        &[
            "quiesced",
            "isolated-target-confirmed",
            "current-authority-confirmed",
        ],
    ) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!(
                "{USAGE}
error: {error}"
            );
            return 2;
        }
    };
    // `backup` prints the manifest as stored (sorted keys); `restore` prints the report
    // in insertion order; both indent=2.
    let (outcome, sort_keys) = match parsed.positional.first().map(String::as_str) {
        Some("backup") => (backup_command(&parsed), true),
        Some("restore") => (restore_command(&parsed), false),
        _ => {
            eprintln!("{USAGE}");
            return 2;
        }
    };
    match outcome {
        Ok(result) => {
            let format = Format {
                sort_keys,
                ..PRETTY_SORTED
            };
            println!("{}", dumps_with(&result, format));
            0
        }
        Err((code, message)) => {
            if code == 2 {
                eprintln!("{USAGE}");
            }
            eprintln!("error: {message}");
            code
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::consolidation::testutil::scratch;

    fn digest_of(bytes: &[u8]) -> String {
        sha256_hex(bytes)
    }

    #[cfg(unix)]
    fn signing_key(dir: &Path, bytes: [u8; 32]) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let key = dir.join("operator.key");
        fs::write(&key, bytes).unwrap();
        fs::set_permissions(&key, fs::Permissions::from_mode(0o600)).unwrap();
        key
    }

    #[allow(clippy::type_complexity)]
    fn refs(items: &[(&str, bool, Option<(&str, i64)>)]) -> Vec<J> {
        items
            .iter()
            .map(|(key, required, sha)| {
                let mut entries =
                    vec![("storage_key", J::s(key)), ("required", J::Bool(*required))];
                if let Some((hash, size)) = sha {
                    entries.push(("sha256", J::s(hash)));
                    entries.push(("byte_size", J::i(*size)));
                }
                J::obj(entries)
            })
            .collect()
    }

    #[test]
    fn verified_artifact_copy_and_tamper() {
        let dir = scratch("br-copy");
        let store = dir.join("store");
        fs::create_dir_all(store.join("data")).unwrap();
        fs::write(store.join("data/sample.bin"), b"synthetic geometry").unwrap();
        let manifest = compute_artifact_manifest(&store).unwrap();
        let target = dir.join("fresh");
        copy_verified(&store, &target, &manifest).unwrap();
        assert_eq!(
            fs::read(target.join("data/sample.bin")).unwrap(),
            b"synthetic geometry"
        );
        assert!(copy_verified(&store, &target, &manifest)
            .unwrap_err()
            .contains("File exists"));
        fs::write(store.join("data/sample.bin"), b"tampered").unwrap();
        assert!(copy_verified(&store, &dir.join("bad"), &manifest)
            .unwrap_err()
            .contains("corrupt"));
        fs::remove_file(store.join("data/sample.bin")).unwrap();
        assert!(copy_verified(&store, &dir.join("missing"), &manifest)
            .unwrap_err()
            .contains("missing"));
    }

    #[test]
    fn reject_symlink_and_traversal() {
        #[cfg(unix)]
        {
            let dir = scratch("br-symlink");
            let store = dir.join("store");
            fs::create_dir(&store).unwrap();
            fs::write(dir.join("external"), b"outside store").unwrap();
            std::os::unix::fs::symlink(dir.join("external"), store.join("link")).unwrap();
            assert!(compute_artifact_manifest(&store)
                .unwrap_err()
                .contains("symbolic links"));
        }
        for key in ["../outside", "/absolute", "a/../../b", "a//b", "a\\b"] {
            let error =
                verify_references(&refs(&[(key, false, None)]), &Manifest::new()).unwrap_err();
            assert!(error.contains("Unsafe"), "{key}");
        }
    }

    #[test]
    fn inventory_includes_immutable_cad_versions() {
        let hash_a = "a".repeat(64);
        let hash_b = "b".repeat(64);
        let legacy = format!(
            "{{\"storage_key\": \"z/old\", \"kind\": \"cad\", \"required\": true, \"sha256\": \"{hash_a}\", \"byte_size\": 10}}"
        );
        let version = format!(
            "{{\"storage_key\": \"a/version\", \"kind\": \"cad_document\", \"required\": true, \"sha256\": \"{hash_b}\", \"byte_size\": 20}}"
        );
        for (revision, has_documents) in [
            ("0019_extension_history", false),
            ("0029_cad_documents", true),
            ("0032_unified_collaboration", true),
            ("0032_unified_collaboration", false),
        ] {
            let checks =
                format!("{{\"revision\": \"{revision}\", \"inconsistent_publications\": 0}}");
            let run = |_: &str, _: &str, _: &str, query: &str| -> R<String> {
                if query.contains(ARTIFACT_QUERY) {
                    Ok(format!("[{legacy}]"))
                } else if query.contains(DB_CHECK) {
                    Ok(checks.clone())
                } else if query.contains("to_regclass('cad.document_versions')") {
                    Ok(if has_documents { "t" } else { "f" }.to_owned())
                } else if query.contains(CAD_DOCUMENT_ARTIFACT_QUERY) {
                    if has_documents {
                        Ok(format!("[{version}]"))
                    } else {
                        Err("Missing CAD document table".to_owned())
                    }
                } else {
                    Err(format!("Unexpected inventory query: {query}"))
                }
            };
            let result = inventory(&run, "fixture", "fixture", "fixture");
            if revision == "0032_unified_collaboration" && !has_documents {
                assert!(result.unwrap_err().contains("Missing CAD document table"));
                continue;
            }
            let (references, actual) = result.unwrap();
            assert!(same(&actual, &parse(&checks).unwrap()));
            let expected: Vec<J> = if has_documents {
                vec![parse(&version).unwrap(), parse(&legacy).unwrap()]
            } else {
                vec![parse(&legacy).unwrap()]
            };
            assert!(same(&J::Arr(references.clone()), &J::Arr(expected)));
            if has_documents {
                let mut files = Manifest::new();
                files.insert(
                    "z/old".to_owned(),
                    FileDigest {
                        sha256: hash_a.clone(),
                        byte_size: 10,
                    },
                );
                assert!(verify_references(&references, &files)
                    .unwrap_err()
                    .contains("missing or corrupt"));
            }
        }
    }

    #[test]
    fn required_database_reference_cannot_be_missing() {
        let hash = "a".repeat(64);
        let reference = refs(&[("assets/sample.bin", true, Some((hash.as_str(), 10)))]);
        let error = verify_references(&reference, &Manifest::new()).unwrap_err();
        assert!(error.contains("missing or corrupt"));
    }

    #[cfg(unix)]
    fn restore_args(dir: &Path, key: PathBuf) -> RestoreArgs {
        RestoreArgs {
            container_name: "unused".into(),
            db_user: "unused".into(),
            restore_db_name: "restore_test".into(),
            backup_dir: dir.join("backup"),
            restore_artifact_dir: dir.join("restore"),
            manifest_key_file: key,
            expected_provenance: "synthetic-test".into(),
            isolated_target_confirmed: false,
            current_authority: None,
            current_authority_confirmed: false,
        }
    }

    #[cfg(unix)]
    #[test]
    fn restore_rejects_old_manifest_and_requires_isolation() {
        let dir = scratch("br-old");
        let key = signing_key(&dir, [7; 32]);
        fs::create_dir(dir.join("backup")).unwrap();
        fs::write(
            dir.join("backup/backup-manifest.json"),
            "{\"database\": \"source\"}",
        )
        .unwrap();
        let mut a = restore_args(&dir, key);
        assert!(verify_isolated_restore_docker(&a)
            .unwrap_err()
            .contains("isolated instance"));
        a.isolated_target_confirmed = true;
        assert!(prepare_restore(&a)
            .err()
            .unwrap()
            .contains("unsupported backup"));
    }

    #[test]
    fn backup_requires_consistency_attestation() {
        let dir = scratch("br-quiesce");
        let a = BackupArgs {
            container_name: "unused".into(),
            db_user: "unused".into(),
            db_name: "source".into(),
            artifact_dir: dir.join("store"),
            backup_dir: dir.join("backup"),
            manifest_key_file: dir.join("operator.key"),
            provenance: "synthetic-test".into(),
            quiesced: false,
        };
        assert!(backup_docker_postgres_and_artifacts(&a)
            .unwrap_err()
            .contains("Quiesce"));
    }

    #[test]
    fn completion_marker_is_atomic_and_never_overwritten() {
        let root = scratch("br-marker");
        let original = parse("{\"manifest_version\": 3, \"marker\": \"original\"}").unwrap();
        finish_manifest(&root, &original).unwrap();
        let read =
            |p: &Path| parse(&fs::read_to_string(p.join("backup-manifest.json")).unwrap()).unwrap();
        assert!(same(&read(&root), &original));
        assert!(!root.join(".backup-manifest-staged").exists());
        let replacement = parse("{\"marker\": \"replacement\"}").unwrap();
        assert!(finish_manifest(&root, &replacement)
            .unwrap_err()
            .contains("File exists"));
        assert!(same(&read(&root), &original));
    }

    #[cfg(unix)]
    #[test]
    fn v4_restore_preflight_fails_before_creation() {
        for failure in [
            "missing",
            "tampered",
            "same_authority",
            "future",
            "dump_changed",
            "dump_and_manifest_changed",
            "provenance_changed",
            "wrong_key",
            "missing_mac",
            "old_unsigned",
            "wrong_provenance",
            "duplicate_key",
        ] {
            let dir = scratch("br-preflight");
            let key_path = signing_key(&dir, [7; 32]);
            let backup = dir.join("backup");
            let artifacts = backup.join("artifacts");
            fs::create_dir_all(&artifacts).unwrap();
            let payload = b"GIS synthetic artifact";
            let original = artifacts.join("sample.bin");
            fs::write(&original, payload).unwrap();
            let dump = b"SELECT 1;";
            fs::write(backup.join("database.sql"), dump).unwrap();
            let payload_hash = digest_of(payload);
            let mut created_at = isoformat(&Utc::now());
            if failure == "future" {
                created_at = isoformat(&(Utc::now() + chrono::Duration::hours(1)));
            }
            let manifest = J::obj(vec![
                ("created_at", J::s(&created_at)),
                ("database", J::s("source")),
                ("dump_file", J::s("database.sql")),
                ("dump_bytes", J::i(dump.len() as i64)),
                ("dump_sha256", J::s(&digest_of(dump))),
                ("artifact_count", J::i(1)),
                (
                    "artifacts",
                    manifest_json(&compute_artifact_manifest(&artifacts).unwrap()),
                ),
                (
                    "references",
                    J::Arr(refs(&[(
                        "sample.bin",
                        true,
                        Some((payload_hash.as_str(), payload.len() as i64)),
                    )])),
                ),
            ]);
            let mut a = restore_args(&dir, key_path.clone());
            a.isolated_target_confirmed = true;
            match failure {
                "missing" => fs::remove_file(&original).unwrap(),
                "tampered" => fs::write(&original, b"corrupted").unwrap(),
                "same_authority" => {
                    a.current_authority = Some((
                        "different-name-for-same-db".into(),
                        "unused".into(),
                        "new_restore".into(),
                    ));
                    a.current_authority_confirmed = true;
                }
                _ => {}
            }
            a.restore_db_name = "new_restore".into();
            let mut signed = authenticate_manifest(&manifest, &[7; 32], "synthetic-test").unwrap();
            let malicious = b"\\! touch /tmp/not-allowed\n";
            let set = |j: &mut J, k: &str, v: J| *j = merged(j, vec![(k, v)]).unwrap();
            let remove = |j: &mut J, k: &str| {
                if let J::Obj(entries) = j {
                    entries.retain(|(name, _)| name != k);
                }
            };
            match failure {
                "dump_changed" | "dump_and_manifest_changed" => {
                    fs::write(backup.join("database.sql"), malicious).unwrap();
                    if failure == "dump_and_manifest_changed" {
                        set(&mut signed, "dump_sha256", J::s(&digest_of(malicious)));
                        set(&mut signed, "dump_bytes", J::i(malicious.len() as i64));
                    }
                }
                "provenance_changed" => {
                    set(&mut signed, "provenance", J::s("different-organization"))
                }
                "wrong_key" => {
                    signing_key(&dir, [9; 32]);
                }
                "missing_mac" => remove(&mut signed, "manifest_hmac_sha256"),
                "old_unsigned" => {
                    set(&mut signed, "manifest_version", J::i(3));
                    remove(&mut signed, "manifest_hmac_sha256");
                }
                "wrong_provenance" => a.expected_provenance = "untrusted-source".into(),
                _ => {}
            }
            finish_manifest(&backup, &signed).unwrap();
            if failure == "duplicate_key" {
                let marker = backup.join("backup-manifest.json");
                let text = fs::read_to_string(&marker).unwrap().replacen(
                    '{',
                    "{\"database\":\"other\",",
                    1,
                );
                fs::write(&marker, text).unwrap();
            }
            assert!(prepare_restore(&a).is_err(), "{failure}");
            assert!(!dir.join("restore").exists(), "{failure}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn private_independent_key_required() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("br-key");
        let root = dir.join("backup");
        fs::create_dir(&root).unwrap();
        let key = signing_key(&dir, [7; 32]);
        assert_eq!(load_manifest_key(&key, &[&root]).unwrap(), vec![7; 32]);
        fs::set_permissions(&key, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(load_manifest_key(&key, &[&root])
            .unwrap_err()
            .contains("private"));
        fs::set_permissions(&key, fs::Permissions::from_mode(0o600)).unwrap();
        let inside = root.join("copied.key");
        fs::write(&inside, [7; 32]).unwrap();
        fs::set_permissions(&inside, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(load_manifest_key(&inside, &[&root])
            .unwrap_err()
            .contains("disjoint"));
        let alias = dir.join("symlink.key");
        std::os::unix::fs::symlink(&key, &alias).unwrap();
        assert!(load_manifest_key(&alias, &[&root])
            .unwrap_err()
            .contains("unsafe"));
        fs::write(&key, b"weak").unwrap();
        assert!(load_manifest_key(&key, &[&root])
            .unwrap_err()
            .contains("32 random bytes"));
    }

    #[test]
    fn authenticated_manifest_roundtrip_and_exact_dump_bytes() {
        let dir = scratch("br-roundtrip");
        let key = [7u8; 32];
        let original = b"SELECT 1;";
        let dump = dir.join("database.sql");
        fs::write(&dump, original).unwrap();
        let meta = J::obj(vec![
            ("dump_sha256", J::s(&digest_of(original))),
            ("dump_bytes", J::i(original.len() as i64)),
        ]);
        let signed = authenticate_manifest(&meta, &key, "source-a").unwrap();
        finish_manifest(&dir, &signed).unwrap();
        let checked =
            read_authenticated_manifest(&dir.join("backup-manifest.json"), &key, "source-a")
                .unwrap();
        let mut staged = anonymous_tempfile().unwrap();
        stage_verified_dump(&dump, &mut staged, &checked).unwrap();
        // Simulate substitution of the original after validation but before psql.
        fs::write(&dump, b"malicious replacement").unwrap();
        let mut replayed = Vec::new();
        staged.read_to_end(&mut replayed).unwrap();
        assert_eq!(replayed, original);
    }

    #[test]
    fn duplicate_members_and_hmac_vector() {
        assert!(has_duplicate_member(
            "{\"a\": 1, \"b\": {\"a\": 2}, \"a\": 3}"
        ));
        assert!(has_duplicate_member("{\"a\": 1, \"\\u0061\": 3}"));
        assert!(!has_duplicate_member(
            "{\"a\": [{\"b\": 1}, {\"b\": 2}], \"c\": \"a\"}"
        ));
        // RFC 4231 test case 2.
        assert_eq!(
            hex(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }
}
