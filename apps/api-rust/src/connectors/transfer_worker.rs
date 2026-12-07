//! Process boundary for E12 connector downloads and uploaded GeoPackage sync.
use super::{native_export::Export, native_sync::Sync};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, BufReader, BufWriter, Write},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::sync::Semaphore;
use uuid::Uuid;

pub(super) const PROCESS_BYTES: usize = 512 * 1024 * 1024;
static SLOTS: Semaphore = Semaphore::const_new(4);
#[derive(Debug)]
pub(crate) struct WorkerError {
    pub(crate) code: Option<&'static str>,
    pub(crate) status: StatusCode,
    pub(crate) message: String,
}
impl WorkerError {
    pub(crate) fn invalid(msg: &str) -> Self {
        Self {
            code: None,
            status: StatusCode::UNPROCESSABLE_ENTITY,
            message: msg.into(),
        }
    }
    pub(crate) fn coded(code: &'static str, msg: &str) -> Self {
        Self {
            code: Some(code),
            ..Self::invalid(msg)
        }
    }
    pub(crate) fn internal(msg: &str) -> Self {
        Self {
            code: None,
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: msg.into(),
        }
    }
}
impl From<io::Error> for WorkerError {
    fn from(_: io::Error) -> Self {
        Self::internal("Connector file operation failed.")
    }
}
impl From<serde_json::Error> for WorkerError {
    fn from(_: serde_json::Error) -> Self {
        Self::internal("Invalid connector worker data.")
    }
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum Request {
    Export(Export),
    SyncDiff(Sync),
    CadDxf(crate::cad_dxf::CadExport),
    InspectCad(crate::cad_import::Inspect),
    InspectPlacedCad(crate::cad_import::PlacedInspect),
    ExportPlacedCad(crate::cad_import::draft::Draft),
    PreviewNativeCad(crate::cad_import::delta::Preview),
    ReferenceCad(crate::cad_import::reference::Reference),
}
fn read_cad_input(dir: &Path, name: &str) -> Result<Vec<u8>, WorkerError> {
    let file = File::open(dir.join(name))?;
    let size = file.metadata()?.len();
    if size == 0 || size > 25 * 1024 * 1024 {
        return Err(WorkerError::coded(
            "CAD_FILE_LIMIT",
            "CAD upload size unsupported",
        ));
    }
    Ok(std::fs::read(dir.join(name))?)
}
fn execute(dir: &Path) -> Result<(), WorkerError> {
    let input = File::open(dir.join("request.json"))?;
    let output = dir.join("result");
    match serde_json::from_reader(BufReader::new(input))? {
        Request::Export(export) => export.write(&output)?,
        Request::CadDxf(export) => {
            let mut writer = BufWriter::new(File::create(output)?);
            crate::cad_dxf::write(
                &mut writer,
                &export.layer_name,
                &export.features,
                crate::cad_dxf::Profile::Cad(export.units),
            )?;
            writer.flush()?;
        }
        Request::SyncDiff(sync) => {
            let result = sync.plan(&dir.join("upload"))?;
            let mut writer = BufWriter::new(File::create(output)?);
            serde_json::to_writer(&mut writer, &result)?;
            writer.flush()?;
        }
        Request::InspectCad(request) => {
            let result = request.run(&read_cad_input(dir, "upload")?)?;
            let mut writer = BufWriter::new(File::create(output)?);
            serde_json::to_writer(&mut writer, &result)?;
            writer.flush()?;
        }
        Request::InspectPlacedCad(request) => {
            let result = request.run(&read_cad_input(dir, "upload")?)?;
            let mut writer = BufWriter::new(File::create(output)?);
            serde_json::to_writer(&mut writer, &result)?;
            writer.flush()?;
        }
        Request::ReferenceCad(request) => {
            let result = request.run(&read_cad_input(dir, "upload")?)?;
            let mut writer = BufWriter::new(File::create(output)?);
            serde_json::to_writer(&mut writer, &result)?;
            writer.flush()?;
        }
        Request::ExportPlacedCad(request) => {
            let (meta, payload) = request.run(&read_cad_input(dir, "upload")?)?;
            std::fs::write(dir.join("draft.dxf"), payload)?;
            let mut writer = BufWriter::new(File::create(output)?);
            serde_json::to_writer(&mut writer, &meta)?;
            writer.flush()?;
        }
        Request::PreviewNativeCad(request) => {
            for name in ["upload", "candidate"] {
                let size = std::fs::metadata(dir.join(name))?.len();
                if size == 0 || size > 25 * 1024 * 1024 {
                    return Err(WorkerError::coded(
                        "CAD_DELTA_UNSUPPORTED",
                        "Native DXF byte limit",
                    ));
                }
            }
            let result = request.run(
                &std::fs::read(dir.join("upload"))?,
                &std::fs::read(dir.join("candidate"))?,
            )?;
            let mut writer = BufWriter::new(File::create(output)?);
            serde_json::to_writer(&mut writer, &result)?;
            writer.flush()?;
        }
    }
    Ok(())
}
/// Called in a single-threaded child before the API connects to database or network services.
pub fn connector_transfer_cli(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    crate::transfers::inspection_file::limits::apply(20, PROCESS_BYTES)?;
    let reply = match execute(dir) {
        Ok(()) => json!({"ok":true}),
        Err(e) => json!({"ok":false,"status":e.status.as_u16(),"code":e.code,"message":e.message}),
    };
    serde_json::to_writer(io::stdout().lock(), &reply)?;
    Ok(())
}
pub(crate) struct WorkDir(pub(crate) PathBuf);
impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
impl WorkDir {
    pub(crate) fn create(prefix: &'static str) -> io::Result<Self> {
        let path = std::env::temp_dir().join(format!("ovg-{prefix}-{}", Uuid::new_v4()));
        let builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut b = builder;
            b.mode(0o700);
            b
        };
        builder.create(&path)?;
        Ok(Self(path))
    }
}

async fn invoke_files(
    request: Value,
    upload: Option<&[u8]>,
    candidate: Option<&[u8]>,
) -> Result<WorkDir, WorkerError> {
    let _permit = SLOTS
        .acquire()
        .await
        .map_err(|_| WorkerError::internal("Connector worker pool closed."))?;
    let work = WorkDir::create("transfer")?;
    if let Some(bytes) = upload {
        tokio::fs::write(work.0.join("upload"), bytes).await?
    }
    if let Some(bytes) = candidate {
        tokio::fs::write(work.0.join("candidate"), bytes).await?;
    }
    let work = tokio::task::spawn_blocking(move || {
        let mut writer = BufWriter::new(File::create(work.0.join("request.json"))?);
        serde_json::to_writer(&mut writer, &request)?;
        writer.flush()?;
        Ok::<_, WorkerError>(work)
    })
    .await
    .map_err(|_| WorkerError::internal("Connector staging failed."))??;
    let exe = crate::field_snapshot::reader_executable()
        .map_err(|_| WorkerError::internal("Connector binary unavailable."))?;
    let mut cmd = tokio::process::Command::new(exe);
    cmd.arg("--connector-transfer")
        .arg(&work.0)
        .env_clear()
        .current_dir(&work.0)
        .env("TMPDIR", &work.0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let child = tokio::time::timeout(Duration::from_secs(20), cmd.output())
        .await
        .map_err(|_| WorkerError {
            status: StatusCode::SERVICE_UNAVAILABLE,
            message: "Connector transfer timed out.".into(),
            code: None,
        })??;
    if !child.status.success() {
        return Err(WorkerError::internal("Connector transfer process failed."));
    }
    let meta: Value = serde_json::from_slice(&child.stdout)?;
    if meta["ok"] != true {
        let msg = meta["message"]
            .as_str()
            .unwrap_or("Connector transfer failed.");
        if meta["status"] == 409 {
            let code = match meta["code"].as_str() {
                Some("STALE_CAD_REVISION") => "STALE_CAD_REVISION",
                Some("STALE_SOURCE_REVISION") => "STALE_SOURCE_REVISION",
                _ => return Err(WorkerError::internal("Unexpected connector conflict.")),
            };
            return Err(WorkerError {
                status: StatusCode::CONFLICT,
                code: Some(code),
                message: msg.into(),
            });
        }
        if meta["status"] != 422 {
            return Err(WorkerError::internal(msg));
        }
        return Err(match meta["code"].as_str() {
            Some("INVALID_GEOPACKAGE") => WorkerError::coded("INVALID_GEOPACKAGE", msg),
            Some("INVALID_GEOMETRY") => WorkerError::coded("INVALID_GEOMETRY", msg),
            Some("UNSUPPORTED_DIMENSIONS") => WorkerError::coded("UNSUPPORTED_DIMENSIONS", msg),
            Some("CAD_FEATURE_LIMIT") => WorkerError::coded("CAD_FEATURE_LIMIT", msg),
            Some("CAD_CURVE_LIMIT") => WorkerError::coded("CAD_CURVE_LIMIT", msg),
            Some("CAD_COORDINATE_LIMIT") => WorkerError::coded("CAD_COORDINATE_LIMIT", msg),
            Some("CAD_GEOMETRY_UNSUPPORTED") => WorkerError::coded("CAD_GEOMETRY_UNSUPPORTED", msg),
            Some(code) if crate::cad_worker::cad_code(code) != "VALIDATION_ERROR" => {
                WorkerError::coded(crate::cad_worker::cad_code(code), msg)
            }
            _ => WorkerError::invalid(msg),
        });
    }
    Ok(work)
}
async fn read_output(work: &WorkDir, name: &str, limit: usize) -> Result<Vec<u8>, WorkerError> {
    let output = work.0.join(name);
    if tokio::fs::metadata(&output).await?.len() > limit as u64 {
        return Err(WorkerError::internal(
            "Connector output exceeds the process budget.",
        ));
    }
    Ok(tokio::fs::read(output).await?)
}
async fn invoke(
    request: Value,
    upload: Option<&[u8]>,
    candidate: Option<&[u8]>,
) -> Result<Vec<u8>, WorkerError> {
    let work = invoke_files(request, upload, candidate).await?;
    read_output(&work, "result", PROCESS_BYTES).await
}

pub(crate) async fn run_cad_draft(
    original: &[u8],
    req: Value,
) -> Result<(Value, Vec<u8>), WorkerError> {
    if original.is_empty() || original.len() > 25 * 1024 * 1024 {
        return Err(WorkerError::coded(
            "CAD_FILE_LIMIT",
            "CAD upload size unsupported",
        ));
    }
    let work = invoke_files(req, Some(original), None).await?;
    let meta: Value = serde_json::from_slice(&read_output(&work, "result", 64 * 1024).await?)?;
    let payload = read_output(&work, "draft.dxf", 25 * 1024 * 1024).await?;
    let digest = hex::encode(Sha256::digest(&payload));
    if meta["ok"] != true
        || !meta["preview"].is_object()
        || payload.is_empty()
        || meta["payload_sha256"].as_str() != Some(digest.as_str())
        || !meta["preview_fingerprint"]
            .as_str()
            .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(WorkerError::internal("Invalid CAD draft artifact report"));
    }
    Ok((meta, payload))
}

pub(crate) struct ExportArtifact {
    pub(crate) bytes: Vec<u8>,
    pub(crate) ext: &'static str,
    pub(crate) media_type: &'static str,
    pub(crate) sha256: String,
}
pub(crate) async fn run_export(req: Value) -> Result<ExportArtifact, WorkerError> {
    let (ext, media_type) = match req["format"].as_str() {
        Some("geopackage") => ("gpkg", "application/geopackage+sqlite3"),
        Some("geojson") => ("geojson", "application/geo+json"),
        Some("postgis_sql") => ("sql", "application/sql; charset=utf-8"),
        Some("dxf") => ("dxf", "application/dxf"),
        Some("flatgeobuf") => ("fgb", "application/flatgeobuf"),
        Some("geoparquet") => ("parquet", "application/vnd.apache.parquet"),
        _ => return Err(WorkerError::invalid("Unsupported connector export format.")),
    };
    let bytes = invoke(req, None, None).await?;
    let (bytes, sha256) = tokio::task::spawn_blocking(move || {
        let digest = hex::encode(Sha256::digest(&bytes));
        (bytes, digest)
    })
    .await
    .map_err(|_| WorkerError::internal("Connector digest failed."))?;
    Ok(ExportArtifact {
        bytes,
        ext,
        media_type,
        sha256,
    })
}
pub(crate) async fn run_report(upload_bytes: &[u8], req: Value) -> Result<Value, WorkerError> {
    let bytes = invoke(req, Some(upload_bytes), None).await?;
    tokio::task::spawn_blocking(move || serde_json::from_slice(&bytes))
        .await
        .map_err(|_| WorkerError::internal("Connector sync report unavailable."))?
        .map_err(WorkerError::from)
}
pub(crate) async fn run_cad_preview(
    original: &[u8],
    candidate: &[u8],
    req: Value,
) -> Result<Value, WorkerError> {
    if [original, candidate]
        .iter()
        .any(|b| b.is_empty() || b.len() > 25 * 1024 * 1024)
    {
        return Err(WorkerError::coded(
            "CAD_DELTA_UNSUPPORTED",
            "Native DXF byte limit",
        ));
    }
    let bytes = invoke(req, Some(original), Some(candidate)).await?;
    tokio::task::spawn_blocking(move || serde_json::from_slice(&bytes))
        .await
        .map_err(|_| WorkerError::internal("CAD preview report unavailable."))?
        .map_err(WorkerError::from)
}
