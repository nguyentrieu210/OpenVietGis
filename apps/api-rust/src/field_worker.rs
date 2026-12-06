//! E13 runs native package construction and sync validation on bounded blocking tasks.
//! E07 exports natively and inspects incoming GeoPackages and Shapefiles in an isolated Rust process.

use axum::http::StatusCode;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::field_snapshot::MAX_PACKAGE as MAX_PACKAGE_BYTES;
use crate::vector_export::VectorError;
const MAX_REQUEST_BYTES: usize = 64 * 1024 * 1024;
static SLOTS: Semaphore = Semaphore::const_new(2);

#[derive(Debug)]
pub(crate) struct WorkerError {
    pub(crate) status: StatusCode,
    pub(crate) code: &'static str,
    pub(crate) message: String,
    pub(crate) details: Option<Value>,
}

fn unavailable(message: &str) -> WorkerError {
    WorkerError {
        status: StatusCode::SERVICE_UNAVAILABLE,
        code: "OFFLINE_ENGINE_UNAVAILABLE",
        message: message.to_owned(),
        details: None,
    }
}

fn static_code(raw: &str) -> &'static str {
    match raw {
        "SCHEMA_MISMATCH" => "SCHEMA_MISMATCH",
        "OUTSIDE_PACKAGE_SCOPE" => "OUTSIDE_PACKAGE_SCOPE",
        "INVALID_OFFLINE_OPERATION_ID" => "INVALID_OFFLINE_OPERATION_ID",
        "INVALID_FEATURE_ID" => "INVALID_FEATURE_ID",
        "PACKAGE_INVALID" => "PACKAGE_INVALID",
        "CONFLICT" => "CONFLICT",
        "FORBIDDEN" => "FORBIDDEN",
        "NOT_FOUND" => "NOT_FOUND",
        "ARCHIVE_BOMB_REJECTED" => "ARCHIVE_BOMB_REJECTED",
        "ARCHIVE_DUPLICATE_ENTRY" => "ARCHIVE_DUPLICATE_ENTRY",
        "ARCHIVE_ENCRYPTED" => "ARCHIVE_ENCRYPTED",
        "ARCHIVE_ENTRY_LIMIT_EXCEEDED" => "ARCHIVE_ENTRY_LIMIT_EXCEEDED",
        "ARCHIVE_PATH_TRAVERSAL" => "ARCHIVE_PATH_TRAVERSAL",
        "ARCHIVE_SIZE_EXCEEDED" => "ARCHIVE_SIZE_EXCEEDED",
        "ARCHIVE_SYMLINK_REJECTED" => "ARCHIVE_SYMLINK_REJECTED",
        "CRS_MISMATCH" => "CRS_MISMATCH",
        "ENCODING_CONFLICT" => "ENCODING_CONFLICT",
        "ENCODING_DECODE_FAILED" => "ENCODING_DECODE_FAILED",
        "FEATURE_LIMIT_EXCEEDED" => "FEATURE_LIMIT_EXCEEDED",
        "INVALID_ATTRIBUTE_VALUE" => "INVALID_ATTRIBUTE_VALUE",
        "INVALID_GEOMETRY" => "INVALID_GEOMETRY",
        "INVALID_GEOPACKAGE" => "INVALID_GEOPACKAGE",
        "INVALID_ZIP" => "INVALID_ZIP",
        "MISSING_SHAPEFILE_COMPONENTS" => "MISSING_SHAPEFILE_COMPONENTS",
        "MIXED_GEOMETRY_FAMILY" => "MIXED_GEOMETRY_FAMILY",
        "NULL_GEOMETRY" => "NULL_GEOMETRY",
        "TOO_MANY_FIELDS" => "TOO_MANY_FIELDS",
        "UNKNOWN_MEMBER" => "UNKNOWN_MEMBER",
        "UNSUPPORTED_DIMENSIONS" => "UNSUPPORTED_DIMENSIONS",
        "UNSUPPORTED_GEOMETRY" => "UNSUPPORTED_GEOMETRY",
        "UNSUPPORTED_CRS" => "UNSUPPORTED_CRS",
        // Vector conversion (ovg-formats readers, `convert_vector_request`).
        "FEATURE_LIMIT" => "FEATURE_LIMIT",
        "FIELD_LIMIT" => "FIELD_LIMIT",
        "FILE_TOO_LARGE" => "FILE_TOO_LARGE",
        "FILE_UNREADABLE" => "FILE_UNREADABLE",
        "INVALID_COORDINATE" => "INVALID_COORDINATE",
        "INVALID_CSV" => "INVALID_CSV",
        "INVALID_FILE" => "INVALID_FILE",
        "INVALID_FLATGEOBUF" => "INVALID_FLATGEOBUF",
        "INVALID_KML" => "INVALID_KML",
        "INVALID_KMZ" => "INVALID_KMZ",
        "INVALID_PARQUET" => "INVALID_PARQUET",
        "INVALID_SHAPEFILE" => "INVALID_SHAPEFILE",
        "INVALID_UTF8" => "INVALID_UTF8",
        "INVALID_WKT" => "INVALID_WKT",
        "MULTIPLE_SHAPEFILES" => "MULTIPLE_SHAPEFILES",
        "NOT_GEOPARQUET" => "NOT_GEOPARQUET",
        "UNSUPPORTED_COMPRESSION" => "UNSUPPORTED_COMPRESSION",
        "UNSUPPORTED_ENCODING" => "UNSUPPORTED_ENCODING",
        "UNSUPPORTED_FORMAT" => "UNSUPPORTED_FORMAT",
        "UPLOAD_SIZE_EXCEEDED" => "UPLOAD_SIZE_EXCEEDED",
        _ => "VALIDATION_ERROR",
    }
}

struct WorkerScratch(PathBuf);

impl Drop for WorkerScratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn private_directory() -> Result<WorkerScratch, WorkerError> {
    let path = std::env::temp_dir().join(format!("ovg-field-{}", Uuid::new_v4()));
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(&path)
        .map_err(|_| unavailable("offline scratch unavailable"))?;
    Ok(WorkerScratch(path))
}

async fn run_driver(
    scratch: &WorkerScratch,
    req: &impl serde::Serialize,
    inspector: &str,
) -> Result<Value, WorkerError> {
    let _permit = SLOTS
        .acquire()
        .await
        .map_err(|_| unavailable("offline worker pool closed"))?;
    let req_bytes =
        serde_json::to_vec(req).map_err(|_| unavailable("invalid offline worker payload"))?;
    if req_bytes.len() > MAX_REQUEST_BYTES {
        return Err(WorkerError {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            code: "VALIDATION_ERROR",
            message: "offline package request exceeds worker size limit".to_owned(),
            details: None,
        });
    }
    let req_path = scratch.0.join("request.json");
    tokio::fs::write(&req_path, &req_bytes)
        .await
        .map_err(|_| unavailable("offline worker request staging failed"))?;

    let binary = crate::field_snapshot::reader_executable()
        .map_err(|_| unavailable("binary format inspector unavailable"))?;
    let mut command = tokio::process::Command::new(binary);
    command.arg(inspector);
    command
        .arg(&req_path)
        .current_dir(&scratch.0)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("LANG", "C.UTF-8")
        .env("HOME", &scratch.0)
        .env("TMPDIR", &scratch.0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);

    let output = tokio::time::timeout(Duration::from_secs(20), command.output())
        .await
        .map_err(|_| unavailable("offline worker timed out"))?
        .map_err(|_| unavailable("offline worker launch failed"))?;
    if !output.status.success() {
        return Err(unavailable("offline format worker failed"));
    }
    let parsed: Value = serde_json::from_slice(&output.stdout)
        .map_err(|_| unavailable("offline worker returned invalid JSON"))?;
    if parsed.get("ok").and_then(Value::as_bool) == Some(true) {
        return Ok(parsed);
    }
    let status = parsed
        .get("status")
        .and_then(Value::as_u64)
        .and_then(|s| u16::try_from(s).ok())
        .and_then(|s| StatusCode::from_u16(s).ok())
        .unwrap_or(StatusCode::UNPROCESSABLE_ENTITY);
    if status == StatusCode::INTERNAL_SERVER_ERROR {
        return Err(unavailable("offline format engine failed"));
    }
    let code = parsed
        .get("code")
        .and_then(Value::as_str)
        .map_or("VALIDATION_ERROR", static_code);
    let message = parsed
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("offline validation failed")
        .to_owned();
    let details = parsed.get("details").cloned().filter(Value::is_object);
    Err(WorkerError {
        status,
        code,
        message,
        details,
    })
}

pub(crate) struct BuiltPackage {
    pub(crate) gpkg_bytes: Vec<u8>,
    pub(crate) snapshot_sha256: String,
}

pub(crate) async fn build_package(
    srid: i32,
    geometry_family: String,
    mappings: Vec<Value>,
    snapshot: Value,
) -> Result<BuiltPackage, WorkerError> {
    let permit = SLOTS
        .acquire()
        .await
        .map_err(|_| unavailable("offline worker pool closed"))?;
    let scratch = private_directory()?;
    let (scratch, out_path, snapshot_sha256) = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let out_path = scratch.0.join("package.gpkg");
        let digest =
            crate::vector_export::write(&out_path, srid, &geometry_family, &mappings, &snapshot)?;
        Ok::<_, VectorError>((scratch, out_path, digest))
    })
    .await
    .map_err(|_| unavailable("offline package task failed"))?
    .map_err(|error| {
        let (code, message) = match error {
            VectorError::Storage | VectorError::Timeout => {
                return unavailable("could not store the offline package")
            }
            VectorError::PackageTooLarge => (
                "VALIDATION_ERROR",
                "offline package byte limit exceeded; narrow AOI",
            ),
            VectorError::SnapshotTooLarge => (
                "VALIDATION_ERROR",
                "offline snapshot size exceeded; narrow AOI",
            ),
            VectorError::InvalidAttributes(e)
                if e == ovg_sync::field::FieldError::SchemaMismatch =>
            {
                (e.code(), "invalid typed offline field value")
            }
            VectorError::InvalidAttributes(e) => {
                (e.code(), "offline properties must match packaged fields")
            }
            VectorError::InvalidData | VectorError::DbfOverflow(_) => {
                ("VALIDATION_ERROR", "invalid offline vector data")
            }
        };
        WorkerError {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            code,
            message: message.to_owned(),
            details: None,
        }
    })?;
    let gpkg_bytes = tokio::fs::read(&out_path)
        .await
        .map_err(|_| unavailable("failed to read built offline package"))?;
    if gpkg_bytes.is_empty() || gpkg_bytes.len() > MAX_PACKAGE_BYTES {
        return Err(WorkerError {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            code: "VALIDATION_ERROR",
            message: "offline package byte limit exceeded; narrow AOI".to_owned(),
            details: None,
        });
    }
    drop(scratch);
    Ok(BuiltPackage {
        gpkg_bytes,
        snapshot_sha256,
    })
}

/// Decode format bytes in an unprivileged process. The returned metadata is
/// independently checked by the Rust inspection and storage policy.
pub(crate) async fn inspect_transfer_payload(
    format: &str,
    payload: &[u8],
    selected_member: Option<&str>,
    declared_source_crs: Option<i64>,
    declared_encoding: Option<&str>,
) -> Result<Value, WorkerError> {
    let inspector = match format {
        "geopackage" => "--inspect-geopackage",
        "shapefile_zip" => "--inspect-shapefile",
        _ => return Err(unavailable("unsupported binary import format")),
    };
    let scratch = private_directory()?;
    let input = scratch.0.join("source.bin");
    let output = scratch.0.join("inspection.json");
    tokio::fs::write(&input, payload)
        .await
        .map_err(|_| unavailable("transfer input staging failed"))?;
    let request = json!({
        "selected_member": selected_member,
        "declared_source_crs": declared_source_crs,
        "declared_encoding": declared_encoding,
    });
    run_driver(&scratch, &request, inspector).await?;
    let metadata = tokio::fs::metadata(&output)
        .await
        .map_err(|_| unavailable("missing transfer inspection"))?;
    if metadata.len() == 0 || metadata.len() > MAX_REQUEST_BYTES as u64 {
        return Err(unavailable("invalid transfer inspection size"));
    }
    let bytes = tokio::fs::read(&output)
        .await
        .map_err(|_| unavailable("transfer inspection read failed"))?;
    serde_json::from_slice(&bytes).map_err(|_| unavailable("invalid transfer inspection data"))
}

/// KML, KMZ, CSV, FlatGeobuf or GeoParquet as RFC 7946 GeoJSON, decoded by the same
/// resource-limited child as the binary inspectors. The parent still inspects the result.
pub(crate) async fn convert_transfer_payload(
    format: &str,
    payload: &[u8],
) -> Result<Vec<u8>, WorkerError> {
    let scratch = private_directory()?;
    tokio::fs::write(scratch.0.join("source.bin"), payload)
        .await
        .map_err(|_| unavailable("transfer input staging failed"))?;
    run_driver(&scratch, &json!({"format": format}), "--convert-vector").await?;
    let bytes = tokio::fs::read(scratch.0.join("inspection.json"))
        .await
        .map_err(|_| unavailable("missing converted transfer"))?;
    if bytes.is_empty() || bytes.len() > crate::transfers::codec::MAX_UPLOAD_BYTES {
        return Err(unavailable("invalid converted transfer size"));
    }
    Ok(bytes)
}

/// Encode already-authorized, revision-pinned rows. The adapter receives no
/// identity, session, database credentials, or permission to publish artifacts.
pub(crate) async fn build_transfer_artifact(
    format: &str,
    layer_name: &str,
    srid: i32,
    geometry_family: &str,
    mappings: Vec<Value>,
    features: Vec<Value>,
) -> Result<Vec<u8>, WorkerError> {
    #[derive(serde::Serialize)]
    struct Export {
        action: &'static str,
        format: String,
        layer_name: String,
        srid: i32,
        geometry_family: String,
        mappings: Vec<Value>,
        features: Vec<Value>,
        out_path: PathBuf,
    }

    let scratch = private_directory()?;
    let out_path = scratch.0.join("transfer.bin");
    let request = Export {
        action: "export_transfer",
        format: format.to_owned(),
        layer_name: layer_name.to_owned(),
        srid,
        geometry_family: geometry_family.to_owned(),
        mappings,
        features,
        out_path: out_path.clone(),
    };
    let permit = SLOTS
        .acquire()
        .await
        .map_err(|_| unavailable("format worker pool closed"))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let _scratch = scratch;
        let invalid = |message: &str| WorkerError {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            code: "VALIDATION_ERROR",
            message: message.to_owned(),
            details: None,
        };
        serde_json::to_writer(Remaining(MAX_REQUEST_BYTES), &request)
            .map_err(|_| invalid("offline package request exceeds worker size limit"))?;
        let layer = crate::vector_export::Layer {
            name: &request.layer_name,
            srid: request.srid,
            family: &request.geometry_family,
            features: &request.features,
            deadline: Some(std::time::Instant::now() + Duration::from_secs(15)),
        };
        match request.format.as_str() {
            "geopackage" => layer.geopackage(&out_path, &request.mappings),
            "shapefile_zip" => layer.shapefile(&out_path, &request.mappings),
            _ => return Err(unavailable("unsupported binary export format")),
        }
        .map_err(|error| match error {
            VectorError::DbfOverflow(message) => invalid(message),
            VectorError::Timeout => unavailable("binary export timed out"),
            VectorError::PackageTooLarge => {
                invalid("binary export exceeds format engine output limit")
            }
            _ => unavailable("binary format export failed"),
        })?;
        std::fs::read(out_path).map_err(|_| unavailable("unable to read binary export artifact"))
    })
    .await
    .map_err(|_| unavailable("binary export task failed"))?
}

pub(crate) struct ValidatedOpsHashes {
    pub(crate) scope_hash: String,
    pub(crate) payload_hash: String,
}

#[derive(serde::Serialize)]
struct ValidationInput<'a> {
    // Include the original envelope overhead when enforcing the 64 MiB input limit.
    action: &'static str,
    snapshot: &'a Value,
    operations: &'a [Value],
    base_rev: &'a str,
    scope_tuple: [&'a str; 5],
}

struct Remaining(usize);
impl std::io::Write for Remaining {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 = self
            .0
            .checked_sub(bytes.len())
            .ok_or(std::io::ErrorKind::FileTooLarge)?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn checked_hashes(input: ValidationInput<'_>) -> Result<ValidatedOpsHashes, WorkerError> {
    use ovg_sync::field::{check_offline_ops, FieldRejection};
    use serde::Serialize;
    use sha2::{Digest, Sha256};
    use std::io::Write;

    let invalid = |code, message| WorkerError {
        status: StatusCode::UNPROCESSABLE_ENTITY,
        code,
        message,
        details: None,
    };
    serde_json::to_writer(Remaining(MAX_REQUEST_BYTES), &input).map_err(|_| {
        invalid(
            "VALIDATION_ERROR",
            "offline package request exceeds worker size limit".to_owned(),
        )
    })?;
    check_offline_ops(input.snapshot, input.operations).map_err(|rejection| {
        let code = rejection.kind().code();
        let message = match rejection {
            FieldRejection::Reason(_, message) => message.to_owned(),
            FieldRejection::MalformedFeatureId(id) => {
                let mut message = b"invalid feature_id ".to_vec();
                crate::legacy_json::quoted(&id, |bytes| message.write_all(bytes))
                    .expect("writing to a Vec");
                String::from_utf8(message).expect("UTF-8 feature identity")
            }
        };
        invalid(code, message)
    })?;
    fn hash(value: impl Serialize) -> Result<String, WorkerError> {
        let mut digest = Sha256::new();
        value
            .serialize(&mut serde_json::Serializer::with_formatter(
                &mut digest,
                crate::legacy_json::PythonNumbers,
            ))
            .map_err(|_| unavailable("invalid offline group payload"))?;
        Ok(hex::encode(digest.finalize()))
    }
    let mut scope_hash = hash(input.scope_tuple)?;
    scope_hash.truncate(48);
    Ok(ValidatedOpsHashes {
        scope_hash,
        payload_hash: hash((input.base_rev, input.operations))?,
    })
}

pub(crate) async fn validate_ops(
    snapshot: Value,
    operations: Vec<Value>,
    base_rev: String,
    scope_tuple: [String; 5],
) -> Result<(ValidatedOpsHashes, Vec<Value>), WorkerError> {
    let permit = SLOTS
        .acquire()
        .await
        .map_err(|_| unavailable("offline worker pool closed"))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let input = ValidationInput {
            action: "validate_ops",
            snapshot: &snapshot,
            operations: &operations,
            base_rev: &base_rev,
            scope_tuple: scope_tuple.each_ref().map(String::as_str),
        };
        let hashes = checked_hashes(input)?;
        Ok((hashes, operations))
    })
    .await
    .map_err(|_| unavailable("offline validation task failed"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn geopackage_transfer_exports_a_named_layer_without_field_metadata() {
        let bytes = build_transfer_artifact("geopackage", "  12 Đo đạc — NHÓM 1  ", 4756,
            "Point", vec![json!({"field_id":"rank","source_name":"Thứ hạng","output_name":"select","type":"integer"})],
            vec![json!({"feature_id":"p1","geometry":{"type":"Point","coordinates":[106.5,10.8]},"properties":{"rank":23}})])
            .await.unwrap();
        let scratch = private_directory().unwrap();
        let file = scratch.0.join("transfer.gpkg");
        std::fs::write(&file, bytes).unwrap();
        let db =
            rusqlite::Connection::open_with_flags(file, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        let (table, identifier, srid): (String, String, i32) = db
            .query_row(
                "SELECT table_name,identifier,srs_id FROM gpkg_contents",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(table, "layer_12_o_c_nh_m_1");
        assert_eq!(identifier, "  12 Đo đạc — NHÓM 1  ");
        assert_eq!(srid, 4756);
        let value: i64 = db
            .query_row(
                "SELECT \"select\" FROM layer_12_o_c_nh_m_1 WHERE ovg_feature_id='p1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(value, 23);
        let field_metadata: bool = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='ovg_offline_snapshot')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!field_metadata);
    }

    #[tokio::test]
    async fn build_and_validate_offline_package_round_trip() {
        let org_id = Uuid::new_v4().to_string();
        let proj_id = Uuid::new_v4().to_string();
        let layer_id = Uuid::new_v4().to_string();
        let source_id = Uuid::new_v4().to_string();
        let pkg_id = Uuid::new_v4().to_string();
        let actor_id = Uuid::new_v4().to_string();
        let schema_rev = "a".repeat(64);
        let content_rev = "b".repeat(64);
        let snapshot = json!({
            "version": 1,
            "package_id": pkg_id,
            "actor_id": actor_id,
            "organization_id": org_id,
            "project_id": proj_id,
            "layer_id": layer_id,
            "layer_name": "Points",
            "source_id": source_id,
            "content_revision": content_rev,
            "schema_revision": schema_rev,
            "crs_code": 4326,
            "geometry_family": "Point",
            "aoi_bbox": {"min_x": 106.0, "min_y": 10.0, "max_x": 107.0, "max_y": 11.0},
            "created_at": "2026-11-27T00:00:00+00:00",
            "expires_at": "2026-11-28T00:00:00+00:00",
            "fields": [{"field_id": "name", "name": "Name", "type": "text", "nullable": false}],
            "features": [{
                "feature_id": "pt_1",
                "properties": {"name": "Alpha"},
                "geometry": {"type": "Point", "coordinates": [106.5, 10.5]},
            }],
        });
        let mappings = vec![json!({
            "field_id": "name",
            "name": "Name",
            "output": "name",
            "type": "text",
        })];
        let built = build_package(4326, "Point".to_owned(), mappings, snapshot.clone())
            .await
            .expect("build_package succeeds");
        assert!(built.gpkg_bytes.starts_with(b"SQLite format 3\0"));
        assert_eq!(built.snapshot_sha256.len(), 64);

        let ops = vec![json!({
            "op_type": "create",
            "feature_id": "local_1",
            "client_operation_id": Uuid::new_v4().to_string(),
            "geometry": {"type": "Point", "coordinates": [106.6, 10.6]},
            "properties": {"name": "Beta"},
        })];
        let (hashes, _) = validate_ops(
            snapshot.clone(),
            ops,
            content_rev.clone(),
            [&*org_id, &*proj_id, &*actor_id, &*pkg_id, "op-1"].map(str::to_owned),
        )
        .await
        .expect("validate_ops succeeds");
        assert_eq!(hashes.scope_hash.len(), 48);
        assert_eq!(hashes.payload_hash.len(), 64);

        let oob = vec![json!({
            "op_type": "create",
            "feature_id": "local_2",
            "geometry": {"type": "Point", "coordinates": [108.0, 10.6]},
            "properties": {"name": "Outside"},
        })];
        let err = validate_ops(
            snapshot,
            oob,
            content_rev.clone(),
            [org_id, proj_id, actor_id, pkg_id, "op-2".to_owned()],
        )
        .await
        .err()
        .expect("out-of-AOI point rejected");
        assert_eq!(err.code, "OUTSIDE_PACKAGE_SCOPE");
    }

    #[test]
    fn conversion_codes_reach_the_client() {
        for code in [
            "INVALID_KML",
            "INVALID_WKT",
            "NOT_GEOPARQUET",
            "UPLOAD_SIZE_EXCEEDED",
        ] {
            assert_eq!(static_code(code), code);
        }
        assert_eq!(static_code("anything else"), "VALIDATION_ERROR");
    }
}
