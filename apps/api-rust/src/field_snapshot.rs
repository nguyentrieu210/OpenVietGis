//! Typed field projection stored in a real GeoPackage. Authorization and artifact
//! verification belong to the calling HTTP route.
use crate::legacy_json::PythonNumbers;
use rusqlite::{limits::Limit, Connection, OpenFlags};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
};

pub(crate) const MAX_BYTES: usize = 25 * 1024 * 1024;
pub(crate) const MAX_PACKAGE: usize = 75 * 1024 * 1024;
static SERVER_EXECUTABLE: OnceLock<PathBuf> = OnceLock::new();

/// The shipping API also implements the isolated reader. An embedding application
/// may instead install the standard API binary alongside its own executable.
pub fn register_current_server() -> io::Result<()> {
    let _ = SERVER_EXECUTABLE.set(std::env::current_exe()?);
    Ok(())
}

pub(crate) fn reader_executable() -> io::Result<PathBuf> {
    if let Some(exe) = SERVER_EXECUTABLE.get() {
        return Ok(exe.clone());
    }
    Ok(std::env::current_exe()?.with_file_name(format!(
        "openvietgis-api-rust{}",
        std::env::consts::EXE_SUFFIX
    )))
}

struct BoundedJson(Vec<u8>);

impl Write for BoundedJson {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() > MAX_BYTES - self.0.len() {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.0.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Debug)]
pub(crate) enum EmbedError {
    SnapshotTooLarge,
    PackageTooLarge,
    Database,
    InvalidData,
    InvalidAttributes(ovg_sync::field::FieldError),
}

impl From<rusqlite::Error> for EmbedError {
    fn from(error: rusqlite::Error) -> Self {
        if error.sqlite_error_code() == Some(rusqlite::ErrorCode::DiskFull) {
            Self::PackageTooLarge
        } else {
            Self::Database
        }
    }
}

fn connect(path: &Path, mode: OpenFlags) -> rusqlite::Result<Connection> {
    let db = Connection::open_with_flags(path, mode | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY;")?;
    db.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0)?;
    // SQLite applies the row-length limit to the record header as well as the blob.
    db.set_limit(Limit::SQLITE_LIMIT_LENGTH, (MAX_BYTES + 1024) as i32)?;
    Ok(db)
}

/// Only receives a private, freshly generated vector database before publication.
pub(crate) fn encode(snapshot: &Value) -> Result<Vec<u8>, EmbedError> {
    let mut buf = BoundedJson(Vec::new());
    snapshot
        .serialize(&mut serde_json::Serializer::with_formatter(
            &mut buf,
            PythonNumbers,
        ))
        .map_err(|_| EmbedError::SnapshotTooLarge)?;
    Ok(buf.0)
}

pub(crate) fn writable(path: &Path, flags: OpenFlags) -> Result<Connection, EmbedError> {
    let db = connect(path, flags)?;
    let page_size: usize = db
        .query_row("PRAGMA page_size", [], |r| r.get(0))
        .map_err(|_| EmbedError::Database)?;
    if !(512..=65536).contains(&page_size) {
        return Err(EmbedError::Database);
    }
    db.pragma_update(None, "max_page_count", MAX_PACKAGE / page_size)
        .map_err(|_| EmbedError::Database)?;
    Ok(db)
}

pub(crate) fn insert(tx: &rusqlite::Transaction<'_>, bytes: &[u8]) -> Result<String, EmbedError> {
    tx.execute(
        "CREATE TABLE ovg_offline_snapshot (payload BLOB NOT NULL)",
        [],
    )
    .map_err(|_| EmbedError::Database)?;
    tx.execute("INSERT INTO ovg_offline_snapshot VALUES (?1)", [bytes])?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

/// The API starts an isolated reader for a checksummed copy in private scratch.
/// Only write output after validating both the size and the digest of the blob.
pub fn write_verified(
    path: &Path,
    digest: &str,
    mut out: impl Write,
) -> Result<(), Box<dyn std::error::Error>> {
    if digest.len() != 64
        || !digest.bytes().all(|b| b.is_ascii_hexdigit())
        || std::fs::metadata(path)?.len() > MAX_PACKAGE as u64
    {
        return Err("invalid snapshot".into());
    }
    let db = connect(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let is_table: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_list WHERE schema='main' AND name='ovg_offline_snapshot' AND type='table')", [], |r| r.get(0))?;
    if !is_table {
        return Err("missing snapshot table".into());
    }
    let bytes: Vec<u8> = db.query_row(
        "SELECT payload FROM main.ovg_offline_snapshot WHERE typeof(payload)='blob' AND length(payload) BETWEEN 1 AND ?1 LIMIT 1",
        [MAX_BYTES], |r| r.get(0))?;
    if hex::encode(Sha256::digest(&bytes)) != digest {
        return Err("snapshot checksum mismatch".into());
    }
    out.write_all(&bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn embed(path: &Path, snapshot: &Value) -> Result<String, EmbedError> {
        let mut db = writable(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        let tx = db.transaction()?;
        let digest = insert(&tx, &encode(snapshot)?)?;
        tx.commit()?;
        Ok(digest)
    }

    #[test]
    fn embeds_legacy_canonical_bytes_without_changing_vector_data() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/community-qa/synthetic_gis_4326.gpkg");
        let path = std::env::temp_dir().join(format!("ovg-{}.gpkg", uuid::Uuid::new_v4()));
        std::fs::copy(source, &path).unwrap();
        let vectors = || {
            let db = connect(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
            db.query_row(
                "SELECT group_concat(hex(geom),'|') FROM synthetic_parcels_4326",
                [],
                |r| r.get::<_, String>(0),
            )
            .unwrap()
        };
        let original = vectors();
        let v = json!({"tên":"Điểm A","fields":[],"features":[{"geometry":{"type":"Point","coordinates":[1e-5,-0.0]},"properties":{"open":true,"tag":null}}]});
        // CPython 3.11 json.dumps(v,sort_keys=True,ensure_ascii=False,separators=(',',':')).
        let digest = embed(&path, &v).unwrap();
        assert_eq!(
            digest,
            "1a8b24869d18a8eac72d444081e98c1c0439c8a909a6edd700f93d83c2d788ed"
        );
        assert!(embed(&path, &json!({})).is_err());
        let mut out = Vec::new();
        write_verified(&path, &digest, &mut out).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&out).unwrap(), v);
        assert_eq!(vectors(), original);
        std::fs::remove_file(path).unwrap();
    }
}
