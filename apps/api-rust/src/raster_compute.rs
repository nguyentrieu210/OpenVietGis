//! E09 compute control plane. GDAL/PROJ run through the bounded Rust raster worker,
//! while Rust owns authentication, validation, quota, artifacts and transactions.

use axum::body::to_bytes;
use axum::extract::{Path, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use base64::{engine::general_purpose::STANDARD, Engine};
use ovg_core::AppError;
use ovg_storage::catalog::{ProjectRead, ProjectReadPolicy};
use ovg_storage::raster::{self, NewCloudRaster, NewRaster, RasterTile};
use ovg_storage::transfers::TransferError;
use serde::Deserialize;
use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path as FsPath, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Semaphore, SemaphorePermit};
use uuid::Uuid;

use crate::catalog::{csrf_as, read_as, CatalogError, ReadActor};
use crate::raster_policy::{valid_geotiff_magic, validate_store_intent, RasterMethod, StoreIntent};
use crate::transfers::object_s3::{CommittedObjectReader, TenantKey, MAX_RANGE_BYTES};
use crate::transfers::store::multipart_parts;
use crate::AppState;

const BASE: &str = "/organizations/{organization_id}/projects/{project_id}/raster";
const MIB: usize = 1024 * 1024;
const MAX_INPUT: usize = 64 * MIB;
const MAX_COMBINED: usize = 96 * MIB;
const MAX_OUTPUT: usize = 128 * MIB;
/// Worker tile cap: a 20 million pixel raster needs about 400-600 tiles to its native zoom.
const MAX_TILES: usize = 1024;
/// Point clouds and vector features for interpolate/rasterize travel in `params`.
const MAX_PARAMS: usize = 12 * MIB;
static GATE: Semaphore = Semaphore::const_new(1);
/// Provider reads for one publication (at most 64 MiB, about 0.5 MiB/s minimum).
const STAGE_SECONDS: u64 = 120;
/// Budget of one brokered publication of a larger cloud GeoTIFF (SPEC 103 FR-004): bytes and
/// ranges read for the worker, and the wall time of reads and rendering together.
const BROKER_BYTES: u64 = 256 * MIB as u64;
const BROKER_REQUESTS: u32 = 4096;
const BROKER_SECONDS: u64 = 240;
/// Largest logical object the broker opens (BigTIFF); reads stay within the budget above.
const MAX_BROKERED_OBJECT: u64 = 64 << 30;

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route(&format!("{BASE}/analyze"), post(analyze))
        .route(&format!("{BASE}/georeference"), post(georeference))
        .route(&format!("{BASE}/layers"), post(store))
        .route(
            &format!("{BASE}/layers/from-cloud-upload"),
            post(publish_cloud),
        )
        .route(&format!("{BASE}/reports"), post(report))
        .route(
            &format!("{BASE}/layers/{{layer_id}}/terrain-preview"),
            post(terrain),
        )
}

enum ComputeError {
    Access(CatalogError),
    Domain(AppError),
    Detail(StatusCode, String),
    InvalidRequest,
    /// Cloud object storage (ADR-010), rendered with the transfers `{code, message}` envelope.
    Storage(TransferError),
}

impl From<CatalogError> for ComputeError {
    fn from(error: CatalogError) -> Self {
        Self::Access(error)
    }
}

impl From<AppError> for ComputeError {
    fn from(error: AppError) -> Self {
        Self::Domain(error)
    }
}

impl IntoResponse for ComputeError {
    fn into_response(self) -> Response {
        match self {
            Self::Access(error) => error.into_response(),
            Self::Domain(error) => CatalogError::Application(error).into_response(),
            Self::Detail(status, detail) => {
                (status, Json(json!({"detail": detail}))).into_response()
            }
            Self::InvalidRequest => CatalogError::InvalidRequest.into_response(),
            Self::Storage(error) => crate::transfers::transfer_error_response(error),
        }
    }
}

type Result<T> = std::result::Result<T, ComputeError>;

fn detail(status: StatusCode, message: impl Into<String>) -> ComputeError {
    ComputeError::Detail(status, message.into())
}

fn invalid(message: impl Into<String>) -> ComputeError {
    detail(StatusCode::UNPROCESSABLE_ENTITY, message)
}

fn too_large(message: &str) -> ComputeError {
    detail(StatusCode::PAYLOAD_TOO_LARGE, message)
}

fn gate() -> Result<SemaphorePermit<'static>> {
    GATE.try_acquire().map_err(|_| {
        detail(
            StatusCode::TOO_MANY_REQUESTS,
            "Raster worker busy; retry shortly",
        )
    })
}

struct Scratch(PathBuf);

impl Scratch {
    fn create() -> Result<Self> {
        let path = std::env::temp_dir().join(format!("ovg-raster-{}", Uuid::new_v4()));
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(&path)
            .map_err(|_| invalid("Raster workspace unavailable"))?;
        Ok(Self(path))
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    async fn stage(&self, name: &str, data: &[u8], limit: usize) -> Result<PathBuf> {
        if data.len() > limit {
            return Err(too_large(&format!(
                "Each GeoTIFF is limited to {} MiB",
                limit / MIB
            )));
        }
        let magic = data.get(..4).and_then(|v| v.try_into().ok());
        if !magic.is_some_and(valid_geotiff_magic) {
            return Err(invalid("Only local GeoTIFF files are accepted"));
        }
        let path = self.path(name);
        tokio::fs::write(&path, data)
            .await
            .map_err(|_| invalid("Raster workspace unavailable"))?;
        Ok(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn native_worker(scratch: &Scratch, args: &[&OsStr], output_limit: usize) -> Result<Value> {
    native_worker_with_timeout(scratch, args, 28, output_limit).await
}

async fn native_worker_with_timeout(
    scratch: &Scratch,
    args: &[&OsStr],
    seconds: u64,
    output_limit: usize,
) -> Result<Value> {
    run_worker(
        worker_command(scratch, args)?,
        scratch,
        seconds,
        output_limit,
    )
    .await
}

fn worker_command(scratch: &Scratch, args: &[&OsStr]) -> Result<tokio::process::Command> {
    let worker = std::env::current_exe()
        .map_err(|_| invalid("Raster worker unavailable"))?
        .with_file_name(format!("ovg-raster-worker{}", std::env::consts::EXE_SUFFIX));
    let mut cmd = tokio::process::Command::new(worker);
    cmd.args(args)
        .current_dir(&scratch.0)
        .env_clear()
        .env("HOME", &scratch.0)
        .env("LANG", "C.UTF-8")
        .env("OPENBLAS_NUM_THREADS", "1")
        .env("OMP_NUM_THREADS", "1");
    // Deployment-owned paths locate the native GDAL/PROJ resources. No request fields become environment variables.
    for key in ["GDAL_DATA", "PROJ_DATA", "PROJ_LIB"] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    #[cfg(windows)]
    for key in ["PATH", "SystemRoot"] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    Ok(cmd)
}

fn worker_lost() -> ComputeError {
    invalid("Raster worker unavailable or resource limit exceeded")
}

/// Run `--store-brokered`. The worker has no network or credentials: it asks for ranges of
/// the pinned object on stdout, and each is read with `If-Match` and answered on its stdin.
async fn brokered_worker(
    scratch: &Scratch,
    reader: &CommittedObjectReader,
    args: &[&OsStr],
    output_limit: usize,
) -> Result<Value> {
    let mut cmd = worker_command(scratch, args)?;
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|_| worker_lost())?;
    let (Some(mut input), Some(mut output)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(worker_lost());
    };
    let work = async {
        serve_ranges(&mut output, &mut input, reader).await?;
        let mut bytes = Vec::new();
        (&mut output)
            .take(output_limit as u64 + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| worker_lost())?;
        if bytes.len() > output_limit {
            return Err(worker_lost());
        }
        let status = child.wait().await.map_err(|_| worker_lost())?;
        worker_output(status, &bytes, scratch)
    };
    // Dropping the future on timeout drops the child, which kills it.
    tokio::time::timeout(Duration::from_secs(BROKER_SECONDS), work)
        .await
        .map_err(|_| {
            detail(
                StatusCode::GATEWAY_TIMEOUT,
                "Publishing this GeoTIFF exceeded its time budget; retry later",
            )
        })?
}

/// Answer the worker's `R` frames (u64 LE offset, u32 LE length) until its final `J` frame,
/// within the byte and request budget. The reader bounds each range to 1 MiB of the object.
async fn serve_ranges<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(
    worker: &mut R,
    input: &mut W,
    reader: &CommittedObjectReader,
) -> Result<()> {
    let (mut fetched, mut requests) = (0u64, 0u32);
    loop {
        let mut tag = [0u8; 1];
        worker
            .read_exact(&mut tag)
            .await
            .map_err(|_| worker_lost())?;
        match tag[0] {
            b'J' => return Ok(()),
            b'R' => {}
            _ => return Err(invalid("Invalid raster worker request")),
        }
        let mut frame = [0u8; 12];
        worker
            .read_exact(&mut frame)
            .await
            .map_err(|_| worker_lost())?;
        let offset = u64::from_le_bytes(frame[..8].try_into().expect("eight bytes"));
        let length = u32::from_le_bytes(frame[8..].try_into().expect("four bytes"));
        requests += 1;
        fetched += u64::from(length);
        if requests > BROKER_REQUESTS || fetched > BROKER_BYTES {
            return Err(too_large(
                "Publishing this GeoTIFF would read more than its budget; use a COG with internal overviews",
            ));
        }
        let chunk = reader
            .read(offset, length)
            .await
            .map_err(ComputeError::Storage)?;
        input
            .write_all(&length.to_le_bytes())
            .await
            .map_err(|_| worker_lost())?;
        input.write_all(&chunk).await.map_err(|_| worker_lost())?;
        input.flush().await.map_err(|_| worker_lost())?;
    }
}

async fn run_worker(
    mut cmd: tokio::process::Command,
    scratch: &Scratch,
    seconds: u64,
    output_limit: usize,
) -> Result<Value> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = cmd
        .spawn()
        .map_err(|_| invalid("Raster worker unavailable or resource limit exceeded"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| invalid("Raster worker unavailable"))?;
    let (status, bytes) = tokio::time::timeout(Duration::from_secs(seconds), async {
        let mut bytes = Vec::new();
        stdout
            .take(output_limit as u64 + 1)
            .read_to_end(&mut bytes)
            .await?;
        if bytes.len() > output_limit {
            let _ = child.kill().await;
            return Err(std::io::Error::other("raster output limit"));
        }
        Ok::<_, std::io::Error>((child.wait().await?, bytes))
    })
    .await
    .map_err(|_| invalid("Raster worker unavailable or resource limit exceeded"))?
    .map_err(|_| invalid("Raster worker unavailable or resource limit exceeded"))?;
    worker_output(status, &bytes, scratch)
}

fn worker_output(
    status: std::process::ExitStatus,
    bytes: &[u8],
    scratch: &Scratch,
) -> Result<Value> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|_| invalid("Unable to process this GeoTIFF"))?;
    if !status.success() || value.get("error").is_some() {
        let message = value
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("Raster processing failed")
            .replace(scratch.0.to_string_lossy().as_ref(), "<raster>");
        return Err(invalid(message.chars().take(300).collect::<String>()));
    }
    if !value.is_object() {
        return Err(invalid("Invalid raster output"));
    }
    Ok(value)
}

async fn read_output(path: &FsPath, limit: usize) -> Result<Vec<u8>> {
    let info = tokio::fs::symlink_metadata(path)
        .await
        .map_err(|_| invalid("Invalid raster output"))?;
    if !info.is_file() || info.len() == 0 || info.len() > limit as u64 {
        return Err(invalid("Invalid raster output size"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if info.nlink() != 1 {
            return Err(invalid("Invalid raster output"));
        }
    }
    let file = tokio::fs::File::open(path)
        .await
        .map_err(|_| invalid("Invalid raster output"))?;
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| invalid("Invalid raster output"))?;
    if bytes.is_empty() || bytes.len() > limit {
        return Err(invalid("Invalid raster output size"));
    }
    Ok(bytes)
}

struct Form<'a>(HashMap<String, (bool, Cow<'a, [u8]>)>);

impl<'a> Form<'a> {
    fn parse(content_type: &str, bytes: &'a [u8]) -> Result<Self> {
        let mut result = HashMap::new();
        if content_type.split(';').next().is_some_and(|kind| {
            kind.trim()
                .eq_ignore_ascii_case("application/x-www-form-urlencoded")
        }) {
            for (name, value) in url::form_urlencoded::parse(bytes) {
                if result
                    .insert(
                        name.into_owned(),
                        (false, Cow::Owned(value.into_owned().into_bytes())),
                    )
                    .is_some()
                {
                    return Err(ComputeError::InvalidRequest);
                }
            }
        } else {
            for (name, filename, content) in
                multipart_parts(content_type, bytes).ok_or(ComputeError::InvalidRequest)?
            {
                if result
                    .insert(name, (filename.is_some(), Cow::Borrowed(content)))
                    .is_some()
                {
                    return Err(ComputeError::InvalidRequest);
                }
            }
        }
        if result.len() > 24 {
            return Err(ComputeError::InvalidRequest);
        }
        Ok(Self(result))
    }

    fn file(&self, name: &str) -> Result<Option<&[u8]>> {
        match self.0.get(name) {
            Some((true, data)) => Ok(Some(data.as_ref())),
            Some((false, _)) => Err(ComputeError::InvalidRequest),
            None => Ok(None),
        }
    }

    fn text(&self, name: &str) -> Result<Option<&str>> {
        match self.0.get(name) {
            Some((false, data)) => std::str::from_utf8(data)
                .map(Some)
                .map_err(|_| ComputeError::InvalidRequest),
            Some((true, _)) => Err(ComputeError::InvalidRequest),
            None => Ok(None),
        }
    }

    fn required(&self, name: &str) -> Result<&str> {
        self.text(name)?.ok_or(ComputeError::InvalidRequest)
    }

    fn band(&self, name: &str, default: u8) -> Result<u8> {
        let value = match self.text(name)? {
            Some(s) => s.parse::<u8>().map_err(|_| ComputeError::InvalidRequest)?,
            None => default,
        };
        if !(1..=16).contains(&value) {
            return Err(ComputeError::InvalidRequest);
        }
        Ok(value)
    }

    /// Optional `params` JSON object, at most `limit` bytes; the worker validates its values.
    fn params(&self, limit: usize) -> Result<Option<Value>> {
        self.text("params")?
            .map(|s| {
                if s.len() > limit {
                    return Err(too_large("Raster parameters too large"));
                }
                serde_json::from_str::<Value>(s)
                    .ok()
                    .filter(Value::is_object)
                    .ok_or_else(|| invalid("Invalid raster parameters"))
            })
            .transpose()
    }

    fn id(&self, name: &str) -> Result<Option<Uuid>> {
        self.text(name)?
            .map(|s| Uuid::parse_str(s).map_err(|_| ComputeError::InvalidRequest))
            .transpose()
    }
}

async fn body(req: Request, limit: usize) -> Result<(String, axum::body::Bytes)> {
    let content_type = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .ok_or(ComputeError::InvalidRequest)?
        .to_owned();
    let data = to_bytes(req.into_body(), limit)
        .await
        .map_err(|_| too_large("Raster request exceeds input limit"))?;
    Ok((content_type, data))
}

fn parse_method(method: &str) -> Result<RasterMethod> {
    Ok(match method {
        "band" => RasterMethod::Band,
        "ndvi" => RasterMethod::Ndvi,
        "ndwi" => RasterMethod::Ndwi,
        "ndbi" => RasterMethod::Ndbi,
        "hillshade" => RasterMethod::Hillshade,
        "calculator" => RasterMethod::Calculator,
        "rgb" => RasterMethod::Rgb,
        "clip" => RasterMethod::Clip,
        "change" => RasterMethod::Change,
        "slope" => RasterMethod::Slope,
        "aspect" => RasterMethod::Aspect,
        "mosaic" => RasterMethod::Mosaic,
        "resample" => RasterMethod::Resample,
        "curvature" => RasterMethod::Curvature,
        "reproject" => RasterMethod::Reproject,
        "viewshed" => RasterMethod::Viewshed,
        "flow_direction" => RasterMethod::FlowDirection,
        "flow_accumulation" => RasterMethod::FlowAccumulation,
        "watershed" => RasterMethod::Watershed,
        "cut_fill" => RasterMethod::CutFill,
        "interpolate" => RasterMethod::Interpolate,
        "rasterize" => RasterMethod::Rasterize,
        "reclassify" => RasterMethod::Reclassify,
        _ => return Err(ComputeError::InvalidRequest),
    })
}

async fn authorize<'a>(
    state: &'a AppState,
    auth: &ReadActor,
    ids: (Uuid, Uuid),
    write: bool,
) -> Result<ProjectRead<'a>> {
    let policy = if write {
        ProjectReadPolicy::UnrestrictedEdit
    } else {
        ProjectReadPolicy::Unrestricted
    };
    Ok(read_as(state, auth, ids.0, ids.1, policy).await?)
}

/// FastAPI `terrain_preview`: the project scope is authorized first, then machine principals
/// are refused with 403.
async fn human_only(
    state: &AppState,
    auth: &ReadActor,
    ids: (Uuid, Uuid),
    message: &str,
) -> Result<()> {
    if auth.is_human() {
        return Ok(());
    }
    authorize(state, auth, ids, false).await?.commit().await?;
    Err(detail(StatusCode::FORBIDDEN, message))
}

async fn analyze(
    State(state): State<AppState>,
    auth: ReadActor,
    Path(ids): Path<(Uuid, Uuid)>,
    req: Request,
) -> Result<Json<Value>> {
    csrf_as(&state, &auth, req.headers())?;
    authorize(&state, &auth, ids, false).await?.commit().await?;
    let _permit = gate()?;
    let (kind, data) = body(req, 65 * MIB).await?;
    let form = Form::parse(&kind, &data)?;
    let method = form.required("method")?;
    if !matches!(method, "band" | "ndvi" | "ndwi" | "ndbi" | "hillshade") {
        return Err(ComputeError::InvalidRequest);
    }
    let a = form.band("band_a", 1)?;
    let b = form.band("band_b", 2)?;
    let source = form.file("file")?.ok_or(ComputeError::InvalidRequest)?;
    let other = form.file("second")?;
    if other.is_some() && !matches!(method, "ndvi" | "ndwi" | "ndbi") {
        return Err(invalid(
            "Second file is supported for index calculations only",
        ));
    }
    let scratch = Scratch::create()?;
    let src = scratch.stage("source.tif", source, 32 * MIB).await?;
    let second = match other {
        Some(bytes) => scratch.stage("second.tif", bytes, 32 * MIB).await?,
        None => PathBuf::from("-"),
    };
    let output = scratch.path("result.tif");
    let a = a.to_string();
    let b = b.to_string();
    let mut value = native_worker(
        &scratch,
        &[
            OsStr::new("--analyze"),
            src.as_os_str(),
            second.as_os_str(),
            OsStr::new(method),
            OsStr::new(&a),
            OsStr::new(&b),
            output.as_os_str(),
        ],
        4 * MIB,
    )
    .await?;
    let result = read_output(&output, 16 * MIB).await?;
    authorize(&state, &auth, ids, false).await?.commit().await?;
    value["method"] = json!(method);
    value["tiff"] = json!(STANDARD.encode(result));
    value["persisted"] = json!(false);
    Ok(Json(value))
}

async fn georeference(
    State(state): State<AppState>,
    auth: ReadActor,
    Path(ids): Path<(Uuid, Uuid)>,
    req: Request,
) -> Result<Json<Value>> {
    use sha2::{Digest, Sha256};
    csrf_as(&state, &auth, req.headers())?;
    // Rust-only route (no FastAPI counterpart): machine principals are not granted it.
    human_only(
        &state,
        &auth,
        ids,
        "Georeferencing requires human project access",
    )
    .await?;
    authorize(&state, &auth, ids, false).await?.commit().await?;
    let _permit = gate()?;
    let (kind, data) = body(req, 33 * MIB).await?;
    let form = Form::parse(&kind, &data)?;
    let mode = form.required("mode")?;
    if !matches!(mode, "inspect" | "solve") {
        return Err(ComputeError::InvalidRequest);
    }
    let source = form.file("file")?.ok_or(ComputeError::InvalidRequest)?;
    let digest = hex::encode(Sha256::digest(source));
    let config = if mode == "solve" {
        let points = form.required("points")?;
        if points.len() > 16384 || form.required("source_sha256")? != digest {
            return Err(invalid("Source or GCP preview mismatch"));
        }
        let points: Value =
            serde_json::from_str(points).map_err(|_| invalid("Invalid GCP list"))?;
        let epsg: i32 = form
            .required("epsg")?
            .parse()
            .map_err(|_| ComputeError::InvalidRequest)?;
        // The worker checks that the EPSG code is a projected or geographic CRS.
        if epsg <= 0
            || !points
                .as_array()
                .is_some_and(|p| (3..=32).contains(&p.len()))
        {
            return Err(invalid("Unsupported GCP profile"));
        }
        let warp = form.text("warp")?.unwrap_or("none");
        if !matches!(warp, "none" | "nearest" | "bilinear") {
            return Err(invalid("Unsupported georeference resampling"));
        }
        let model = form.text("model")?.unwrap_or("affine");
        if !matches!(model, "affine" | "poly2" | "poly3" | "tps") {
            return Err(invalid("Unsupported georeference model"));
        }
        json!({"mode":mode,"source_sha256":digest,"points":points,"epsg":epsg,"warp":warp,"model":model})
    } else {
        json!({"mode":mode})
    };
    let scratch = Scratch::create()?;
    let src = scratch.stage("source.tif", source, 32 * MIB).await?;
    let output = scratch.path("result.tif");
    let mut result = if mode == "inspect" {
        native_worker(
            &scratch,
            &[OsStr::new("--inspect"), src.as_os_str()],
            4 * MIB,
        )
        .await?
    } else {
        let cfg = scratch.path("georef.json");
        tokio::fs::write(&cfg, config.to_string())
            .await
            .map_err(|_| invalid("Raster workspace unavailable"))?;
        native_worker(
            &scratch,
            &[
                OsStr::new("--solve"),
                src.as_os_str(),
                cfg.as_os_str(),
                output.as_os_str(),
            ],
            4 * MIB,
        )
        .await?
    };
    if result["source_sha256"].as_str() != Some(digest.as_str()) {
        return Err(invalid("Raster source digest mismatch"));
    }
    if mode == "solve" {
        let file = read_output(&output, 16 * MIB).await?;
        if !file
            .get(..4)
            .and_then(|v| v.try_into().ok())
            .is_some_and(valid_geotiff_magic)
        {
            return Err(invalid("Invalid GeoTIFF output"));
        }
        result["sha256"] = json!(hex::encode(Sha256::digest(&file)));
        result["byte_size"] = json!(file.len());
        result["tiff"] = json!(STANDARD.encode(file));
    }
    authorize(&state, &auth, ids, false).await?.commit().await?;
    result["mode"] = json!(mode);
    Ok(Json(result))
}

async fn existing(read: &mut ProjectRead<'_>, id: Uuid, missing: &str) -> Result<Vec<u8>> {
    let Some(length) = raster::file_size(read, id).await? else {
        if raster::cloud_source(read, id).await?.is_some() {
            return Err(detail(
                StatusCode::CONFLICT,
                "Cloud-backed rasters cannot be used as analysis input yet",
            ));
        }
        return Err(detail(StatusCode::NOT_FOUND, missing));
    };
    if length > MAX_INPUT as i64 {
        return Err(too_large("Input raster exceeds 64 MiB"));
    }
    raster::file(read, id)
        .await?
        .ok_or_else(|| detail(StatusCode::NOT_FOUND, missing))
}

async fn stage_input(
    scratch: &Scratch,
    read: &mut ProjectRead<'_>,
    name: &str,
    file: Option<&[u8]>,
    id: Option<Uuid>,
    total: &mut usize,
) -> Result<String> {
    let stored;
    let input = if let Some(file) = file {
        file
    } else if let Some(id) = id {
        stored = existing(read, id, "Input raster not found in this project").await?;
        &stored
    } else {
        return Ok("-".to_owned());
    };
    *total += input.len();
    if *total > MAX_COMBINED {
        return Err(too_large("Combined rasters limited to 96 MiB"));
    }
    Ok(scratch
        .stage(name, input, MAX_INPUT)
        .await?
        .to_string_lossy()
        .into_owned())
}

async fn check_quota(read: &mut ProjectRead<'_>, extra: usize) -> Result<()> {
    let (count, size) = raster::quota(read).await?;
    if count >= 32 || size.saturating_add(extra as i64) > 512 * MIB as i64 {
        return Err(too_large("Project raster quota: 32 layers and 512 MiB"));
    }
    Ok(())
}

fn sentinel_valid(scene: &str, baseline: &str) -> bool {
    let scene_ok = scene.len() <= 100
        && ["S2A_MSIL2A_", "S2B_MSIL2A_", "S2C_MSIL2A_", "S2D_MSIL2A_"]
            .iter()
            .any(|prefix| {
                scene.strip_prefix(*prefix).is_some_and(|suffix| {
                    !suffix.is_empty()
                        && suffix
                            .bytes()
                            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_')
                })
            });
    let bytes = baseline.as_bytes();
    scene_ok
        && bytes.len() == 5
        && bytes[2] == b'.'
        && bytes
            .iter()
            .enumerate()
            .all(|(i, c)| i == 2 || c.is_ascii_digit())
}

fn parse_store_intent(form: &Form<'_>) -> Result<()> {
    let method = parse_method(form.required("method")?)?;
    let name = form.required("name")?;
    let factor = form
        .text("factor")?
        .map(|s| s.parse::<f64>().map_err(|_| ComputeError::InvalidRequest))
        .transpose()?;
    let resampling = form.text("resampling")?;
    if resampling.is_some_and(|s| !matches!(s, "near" | "bilinear")) {
        return Err(ComputeError::InvalidRequest);
    }
    let formula = form.text("formula")?;
    let clip = form.text("clip_geojson")?;
    if formula.is_some_and(|s| s.chars().count() > 200)
        || clip.is_some_and(|s| s.chars().count() > 150_000)
    {
        return Err(ComputeError::InvalidRequest);
    }
    let scene = form.text("sentinel_scene")?;
    let baseline = form.text("sentinel_baseline")?;
    if let (Some(scene), Some(baseline)) = (scene, baseline) {
        if !sentinel_valid(scene, baseline) {
            return Err(ComputeError::InvalidRequest);
        }
    }
    validate_store_intent(StoreIntent {
        method,
        name,
        primary_file: form.file("file")?.is_some(),
        primary_id: form.id("source_id")?.is_some(),
        second_file: form.file("second")?.is_some(),
        second_id: form.id("second_id")?.is_some(),
        third_file: form.file("third")?.is_some(),
        third_id: form.id("third_id")?.is_some(),
        formula: formula.is_some(),
        clip_geojson: clip.is_some(),
        params: form.params(MAX_PARAMS)?.is_some(),
        factor,
        resampling: resampling.is_some(),
        sentinel_scene: scene.is_some(),
        sentinel_baseline: baseline.is_some(),
        band_a: form.band("band_a", 1)?,
        band_b: form.band("band_b", 2)?,
    })
    .map_err(|e| invalid(e.to_string()))?;
    Ok(())
}

async fn read_tiles(scratch: &Scratch, manifest: Value, cog_len: usize) -> Result<Vec<RasterTile>> {
    let entries = manifest
        .as_array()
        .filter(|v| (1..=MAX_TILES).contains(&v.len()))
        .ok_or_else(|| invalid("Invalid raster tile manifest"))?;
    let mut seen = HashSet::new();
    let mut tiles = Vec::with_capacity(entries.len());
    let mut size = cog_len;
    for entry in entries {
        let coords = entry
            .as_array()
            .filter(|v| v.len() == 3)
            .ok_or_else(|| invalid("Invalid raster tile"))?;
        let mut values = [0_i32; 3];
        for (i, coord) in coords.iter().enumerate() {
            values[i] = coord
                .as_i64()
                .and_then(|v| i32::try_from(v).ok())
                .ok_or_else(|| invalid("Invalid raster tile"))?;
        }
        let [z, x, y] = values;
        if !(0..=20).contains(&z)
            || !(0..(1_i32 << z)).contains(&x)
            || !(0..(1_i32 << z)).contains(&y)
            || !seen.insert((z, x, y))
        {
            return Err(invalid("Invalid raster tile"));
        }
        let png = read_output(&scratch.path(&format!("{z}-{x}-{y}.png")), 400_000).await?;
        if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(invalid("Invalid raster PNG"));
        }
        size += png.len();
        if size > MAX_OUTPUT {
            return Err(too_large("Raster and tiles exceed 128 MiB"));
        }
        tiles.push(RasterTile { z, x, y, png });
    }
    Ok(tiles)
}

async fn store(
    State(state): State<AppState>,
    auth: ReadActor,
    Path(ids): Path<(Uuid, Uuid)>,
    req: Request,
) -> Result<(StatusCode, Json<Value>)> {
    csrf_as(&state, &auth, req.headers())?;
    let mut edit = authorize(&state, &auth, ids, true).await?;
    check_quota(&mut edit, 0).await?;
    edit.commit().await?;
    let _permit = gate()?;
    let (kind, data) = body(req, MAX_COMBINED + MIB).await?;
    let form = Form::parse(&kind, &data)?;
    parse_store_intent(&form)?;
    let method = form.required("method")?;
    let name = form.required("name")?.trim().to_owned();
    let a = form.band("band_a", 1)?;
    let b = form.band("band_b", 2)?;
    let c = form.band("band_c", 3)?;
    let source_ids = [
        form.id("source_id")?,
        form.id("second_id")?,
        form.id("third_id")?,
    ];
    let files = [
        form.file("file")?,
        form.file("second")?,
        form.file("third")?,
    ];
    let mut read = authorize(&state, &auth, ids, true).await?;
    let scratch = Scratch::create()?;
    let mut total = 0;
    let mut staged = Vec::new();
    for (i, file_name) in ["source.tif", "second.tif", "third.tif"].iter().enumerate() {
        staged.push(
            stage_input(
                &scratch,
                &mut read,
                file_name,
                files[i],
                source_ids[i],
                &mut total,
            )
            .await?,
        );
    }
    read.commit().await?;
    let clip = form
        .text("clip_geojson")?
        .map(|s| serde_json::from_str::<Value>(s).map_err(|_| invalid("Invalid clip GeoJSON")))
        .transpose()?;
    let factor = form
        .text("factor")?
        .map(|s| s.parse::<f64>().map_err(|_| ComputeError::InvalidRequest))
        .transpose()?;
    let formula = form.text("formula")?;
    let resampling = form.text("resampling")?;
    let scene = form.text("sentinel_scene")?;
    let baseline = form.text("sentinel_baseline")?;
    let params = form.params(MAX_PARAMS)?;
    let config = scratch.path("config.json");
    tokio::fs::write(
        &config,
        json!({
            "formula": formula, "clip": clip, "third": staged[2], "band_c": c,
            "factor": factor, "resampling": resampling, "sentinel_baseline": baseline,
            "params": params,
        })
        .to_string(),
    )
    .await
    .map_err(|_| invalid("Raster workspace unavailable"))?;
    let mut metadata = native_worker_with_timeout(
        &scratch,
        &[
            OsStr::new("--store"),
            OsStr::new(&staged[0]),
            OsStr::new(&staged[1]),
            OsStr::new(method),
            OsStr::new(&a.to_string()),
            OsStr::new(&b.to_string()),
            scratch.0.as_os_str(),
            config.as_os_str(),
        ],
        // Covers the worker's 55-60 s CPU limit; past 192 tiles it stops tiling at 50 s to fit.
        65,
        4 * MIB,
    )
    .await?;
    let manifest = metadata
        .as_object_mut()
        .and_then(|m| m.remove("tiles"))
        .ok_or_else(|| invalid("Invalid raster tile manifest"))?;
    let cog = read_output(&scratch.path("result.tif"), MAX_INPUT).await?;
    let magic = cog.get(..4).and_then(|v| v.try_into().ok());
    if !magic.is_some_and(valid_geotiff_magic) {
        return Err(invalid("Invalid GeoTIFF result"));
    }
    let tiles = read_tiles(&scratch, manifest, cog.len()).await?;
    let size = cog.len() + tiles.iter().map(|t| t.png.len()).sum::<usize>();
    metadata["tile_count"] = json!(tiles.len());
    metadata["inputs"] = json!({
        "a": source_ids[0], "b": source_ids[1], "c": source_ids[2],
        "band_a": a, "band_b": b, "band_c": c,
    });
    if let Some(scene) = scene {
        metadata["sentinel"] = json!({
            "scene": scene, "baseline": baseline, "mask": "SCL 4,5,6",
            "provider": "Microsoft Planetary Computer", "input": "client crop",
        });
    }
    if let Some(factor) = factor {
        metadata["factor"] = json!(factor);
        metadata["resampling"] = json!(resampling);
    }
    if let Some(formula) = formula {
        metadata["formula"] = json!(formula);
    }
    if let Some(clip) = clip {
        metadata["clip_geojson"] = clip;
    }
    let mut edit = authorize(&state, &auth, ids, true).await?;
    check_quota(&mut edit, size).await?;
    for id in source_ids.into_iter().flatten() {
        if raster::file_size(&mut edit, id).await?.is_none() {
            return Err(detail(
                StatusCode::CONFLICT,
                "Input raster was removed during processing",
            ));
        }
    }
    let actor_id = edit.actor_id();
    let value = raster::insert_layer(
        &mut edit,
        NewRaster {
            name,
            metadata,
            cog,
            tiles,
            actor_id,
            actor_display: auth.display_name().to_owned(),
        },
    )
    .await?;
    edit.commit().await?;
    Ok((StatusCode::CREATED, Json(value)))
}

/// ADR-010 publication: a committed cloud upload becomes a project raster layer.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PublishCloud {
    upload_id: Uuid,
    name: String,
    /// `rgb`: bands 1-3 as colour (orthophoto); `band`: one band with a ramp (DSM/DTM).
    render: String,
    #[serde(default)]
    band: Option<u8>,
}

/// Worker method and bands (a, b, c) for the existing `--store` renderer.
fn publish_plan(input: &PublishCloud) -> Result<(&'static str, u8, u8, u8)> {
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > 160 {
        return Err(invalid("Raster name is required"));
    }
    match (input.render.as_str(), input.band) {
        ("rgb", None) => Ok(("rgb", 1, 2, 3)),
        ("band", band) => {
            let band = band.unwrap_or(1);
            if !(1..=16).contains(&band) {
                return Err(invalid("Band index outside raster"));
            }
            Ok(("band", band, 2, 3))
        }
        _ => Err(invalid("Render must be rgb (without band) or band")),
    }
}

/// Copy the pinned object into the worker scratch with bounded, ETag-pinned range reads
/// (one MiB in memory at a time) and hash exactly the bytes the worker will render.
async fn stage_cloud_object(
    scratch: &Scratch,
    reader: &CommittedObjectReader,
) -> Result<(PathBuf, String)> {
    use sha2::{Digest, Sha256};
    let path = scratch.path("source.tif");
    let unavailable = |_| invalid("Raster workspace unavailable");
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .await
        .map_err(unavailable)?;
    let mut hasher = Sha256::new();
    let mut offset = 0;
    while offset < reader.size() {
        let length = (reader.size() - offset).min(u64::from(MAX_RANGE_BYTES));
        let chunk = reader
            .read(offset, length as u32)
            .await
            .map_err(ComputeError::Storage)?;
        if offset == 0 {
            let magic = chunk.get(..4).and_then(|v| v.try_into().ok());
            if !magic.is_some_and(valid_geotiff_magic) {
                return Err(invalid("Only GeoTIFF objects can be published as rasters"));
            }
        }
        hasher.update(&chunk);
        file.write_all(&chunk).await.map_err(unavailable)?;
        offset += length;
    }
    file.flush().await.map_err(unavailable)?;
    Ok((path, hex::encode(hasher.finalize())))
}

/// Idempotent per upload: the second request returns the existing layer (200). Only the
/// caller's own committed upload in this project can be published, by a project editor.
/// The original object stays in cloud storage; the layer keeps its pyramid and a reference
/// pinned to the verified size and ETag, never a copy of the object.
async fn publish_cloud(
    State(state): State<AppState>,
    _: crate::transfers::CloudFlags,
    auth: ReadActor,
    Path(ids): Path<(Uuid, Uuid)>,
    req: Request,
) -> Result<(StatusCode, Json<Value>)> {
    if !crate::transfers::publication_enabled(&state.config) {
        return Err(detail(StatusCode::NOT_FOUND, "Not Found"));
    }
    // Rust-only route: machine principals are not granted it.
    if !auth.is_human() {
        return Err(detail(
            StatusCode::FORBIDDEN,
            "Human project access required",
        ));
    }
    csrf_as(&state, &auth, req.headers())?;
    let (_, data) = body(req, 16 * 1024).await?;
    let input: PublishCloud =
        serde_json::from_slice(&data).map_err(|_| ComputeError::InvalidRequest)?;
    let (method, a, b, c) = publish_plan(&input)?;
    let name = input.name.trim().to_owned();

    let mut edit = authorize(&state, &auth, ids, true).await?;
    // Ownership first, also for repeats: another member's upload is not found.
    let object = raster::committed_cloud_object(&mut edit, input.upload_id)
        .await?
        .ok_or_else(|| detail(StatusCode::NOT_FOUND, "Committed cloud upload not found"))?;
    if let Some(layer) = raster::cloud_layer_for_upload(&mut edit, input.upload_id).await? {
        edit.commit().await?;
        return Ok((StatusCode::OK, Json(layer)));
    }
    let bytes = u64::try_from(object.bytes)
        .map_err(|_| ComputeError::Domain(AppError::internal("invalid cloud object size")))?;
    if bytes > MAX_BROKERED_OBJECT {
        return Err(too_large(
            "Cloud GeoTIFFs up to 64 GiB can be published as raster layers",
        ));
    }
    check_quota(&mut edit, 0).await?;
    edit.commit().await?;

    // No database transaction is open during provider reads or rendering.
    let permit = gate()?;
    let key = TenantKey::stored(ids.0, ids.1, &object.object_key).map_err(ComputeError::Storage)?;
    let client = crate::transfers::object_client().map_err(ComputeError::Storage)?;
    let scratch = Scratch::create()?;
    let stalled = |_| {
        detail(
            StatusCode::GATEWAY_TIMEOUT,
            "Cloud storage did not return the object in time; retry later",
        )
    };
    let config = scratch.path("config.json");
    tokio::fs::write(
        &config,
        json!({
            "formula": null, "clip": null, "third": "-", "band_c": c, "factor": null,
            "resampling": null, "sentinel_baseline": null, "params": null,
            "pmtiles": true,
        })
        .to_string(),
    )
    .await
    .map_err(|_| invalid("Raster workspace unavailable"))?;
    let (a, b) = (a.to_string(), b.to_string());
    let (mut metadata, sha256) = if bytes <= MAX_INPUT as u64 {
        // One overall limit, so a slow provider cannot hold the single raster gate for long.
        let (source, sha256) = tokio::time::timeout(Duration::from_secs(STAGE_SECONDS), async {
            let reader = CommittedObjectReader::open(client, key, bytes, &object.etag)
                .await
                .map_err(ComputeError::Storage)?;
            stage_cloud_object(&scratch, &reader).await
        })
        .await
        .map_err(stalled)??;
        let args = [
            OsStr::new("--store"),
            source.as_os_str(),
            OsStr::new("-"),
            OsStr::new(method),
            OsStr::new(&a),
            OsStr::new(&b),
            scratch.0.as_os_str(),
            config.as_os_str(),
        ];
        let metadata = native_worker_with_timeout(&scratch, &args, 65, 4 * MIB).await?;
        (metadata, Some(sha256))
    } else {
        // Larger objects are never copied: the worker reads its finest overview level within
        // the pixel limit through bounded, pinned ranges (SPEC 103 FR-004).
        let reader = tokio::time::timeout(
            Duration::from_secs(STAGE_SECONDS),
            CommittedObjectReader::open(client, key, bytes, &object.etag),
        )
        .await
        .map_err(stalled)?
        .map_err(ComputeError::Storage)?;
        let magic = reader.read(0, 4).await.map_err(ComputeError::Storage)?;
        let magic = magic.get(..4).and_then(|v| v.try_into().ok());
        if !magic.is_some_and(valid_geotiff_magic) {
            return Err(invalid("Only GeoTIFF objects can be published as rasters"));
        }
        let size = bytes.to_string();
        let args = [
            OsStr::new("--store-brokered"),
            OsStr::new(&size),
            OsStr::new("-"),
            OsStr::new(method),
            OsStr::new(&a),
            OsStr::new(&b),
            scratch.0.as_os_str(),
            config.as_os_str(),
        ];
        let metadata = brokered_worker(&scratch, &reader, &args, 4 * MIB).await?;
        (metadata, None)
    };
    let manifest = metadata
        .as_object_mut()
        .and_then(|m| m.remove("tiles"))
        .ok_or_else(|| invalid("Invalid raster tile manifest"))?;
    let report = metadata.as_object_mut().and_then(|m| m.remove("pmtiles"));
    // The pyramid and the WebP archive are kept; the worker's re-encoded COG is discarded
    // with the scratch.
    let tiles = read_tiles(&scratch, manifest, 0).await?;
    let archive = verified_archive(&scratch, report, &tiles).await?;
    let size = tiles.iter().map(|t| t.png.len()).sum::<usize>();
    let derived = archive.as_ref().map_or(0, |(_, bytes, _)| *bytes as usize);
    metadata["tile_count"] = json!(tiles.len());
    metadata["source"] = json!({
        "kind": "cloud_object",
        "upload_id": object.upload_id,
        "filename": object.filename,
        "bytes": object.bytes,
        "sha256": sha256,
    });

    let mut edit = authorize(&state, &auth, ids, true).await?;
    // Still this actor's committed upload at the same verified version.
    if raster::committed_cloud_object(&mut edit, object.upload_id)
        .await?
        .as_ref()
        != Some(&object)
    {
        return Err(detail(
            StatusCode::CONFLICT,
            "The cloud upload changed during publication",
        ));
    }
    // A concurrent request may have published it meanwhile: answer it, not a quota refusal.
    if let Some(layer) = raster::cloud_layer_for_upload(&mut edit, object.upload_id).await? {
        edit.commit().await?;
        return Ok((StatusCode::OK, Json(layer)));
    }
    check_quota(&mut edit, size + derived).await?;
    let actor_id = edit.actor_id();
    let (layer, created) = raster::insert_cloud_layer(
        &mut edit,
        NewCloudRaster {
            name,
            metadata,
            tiles,
            object,
            actor_id,
            actor_display: auth.display_name().to_owned(),
        },
    )
    .await?;
    edit.commit().await?;
    let layer = match archive {
        Some(archive) if created => {
            // Its own task holds the gate and scratch through storage and pin reconciliation.
            // A lost response or a task failure must not be reported as a confirmed outcome.
            tokio::spawn(async move {
                let _held = (permit, scratch);
                store_archive(&state, &auth, ids, layer, archive).await
            })
            .await
            .map_err(|_| archive_outcome_unknown())??
        }
        _ => layer,
    };
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(layer)))
}

/// The worker's WebP archive (SPEC 103 FR-006), checked before it leaves the scratch: a
/// PMTiles v3 file of the reported size whose root directory addresses exactly the PNG
/// pyramid's tiles, each within one range read. `None` when the worker made none.
async fn verified_archive(
    scratch: &Scratch,
    report: Option<Value>,
    tiles: &[RasterTile],
) -> Result<Option<(PathBuf, u64, Value)>> {
    let Some(report) = report.filter(|report| !report.is_null()) else {
        return Ok(None);
    };
    let bad = || invalid("Invalid WebP tile archive");
    let path = scratch.path(crate::raster_policy::DERIVED_PMTILES);
    let meta = tokio::fs::symlink_metadata(&path)
        .await
        .map_err(|_| bad())?;
    let bytes = meta.len();
    if !meta.is_file()
        || report["bytes"].as_u64() != Some(bytes)
        || bytes > (MAX_OUTPUT + MIB) as u64
    {
        return Err(bad());
    }
    let mut first = vec![0; (bytes as usize).min(ovg_pmtiles::ROOT_LIMIT)];
    tokio::fs::File::open(&path)
        .await
        .map_err(|_| bad())?
        .read_exact(&mut first)
        .await
        .map_err(|_| bad())?;
    let header = ovg_pmtiles::Header::decode(&first, bytes).map_err(|_| bad())?;
    let (offset, len) = (header.root.0 as usize, header.root.1 as usize);
    let entries = ovg_pmtiles::decode_directory(&first[offset..offset + len]).map_err(|_| bad())?;
    let expected = tiles
        .iter()
        .map(|t| ovg_pmtiles::tile_id(t.z as u8, t.x as u32, t.y as u32))
        .collect::<std::result::Result<HashSet<_>, _>>()
        .map_err(|_| bad())?;
    let addressed = entries.len() == expected.len()
        && entries.iter().all(|e| {
            expected.contains(&e.id)
                && e.run == 1
                && e.len <= u64::from(MAX_RANGE_BYTES)
                && e.offset.saturating_add(e.len) <= header.tiles.1
        });
    if header.tile_type != ovg_pmtiles::WEBP || !addressed {
        return Err(bad());
    }
    let webp = json!({"format": "pmtiles", "tile_format": "webp", "tiles": entries.len(),
        "minzoom": header.min_zoom, "maxzoom": header.max_zoom});
    Ok(Some((path, bytes, webp)))
}

fn archive_outcome_unknown() -> ComputeError {
    ComputeError::Storage(TransferError::coded(
        503,
        "RASTER_ARCHIVE_OUTCOME_UNKNOWN",
        "WebP publication is not confirmed; refresh the raster catalog before retrying",
    ))
}

fn confirmed_archive_receipt(receipt: Option<(Value, bool)>) -> Result<Value> {
    match receipt {
        Some((layer, true)) => Ok(layer),
        Some((_, false)) => Err(archive_outcome_unknown()),
        None => Err(detail(StatusCode::NOT_FOUND, "Raster layer not found")),
    }
}

/// Store and pin the verified archive (SPEC 103 FR-006).
/// A failed or lost database response is not proof of an unreferenced object.
/// Reauthorize and compare the authoritative receipt before deciding the outcome.
async fn store_archive(
    state: &AppState,
    auth: &ReadActor,
    ids: (Uuid, Uuid),
    layer: Value,
    (path, bytes, webp): (PathBuf, u64, Value),
) -> Result<Value> {
    let id = layer["id"]
        .as_str()
        .and_then(|v| v.parse::<Uuid>().ok())
        .ok_or_else(archive_outcome_unknown)?;
    let stored = async {
        let key = crate::raster_policy::derived_key(ids, id)?;
        let client = crate::transfers::object_client()?;
        let head = client.put_file(&key, &path).await?;
        Ok::<_, TransferError>((client, key, head))
    }
    .await;
    let (client, key, head) = match stored {
        Ok(stored) => stored,
        Err(error) => {
            tracing::warn!(layer = %id, "WebP archive storage was not confirmed");
            return Err(ComputeError::Storage(error));
        }
    };
    let pin = i64::try_from(head.size)
        .ok()
        .filter(|size| head.size == bytes && *size > 0)
        .zip(head.etag.clone().filter(|etag| !etag.is_empty()))
        .ok_or_else(archive_outcome_unknown)?;
    let pinned = async {
        let mut edit = authorize(state, auth, ids, true).await?;
        let actor = (edit.actor_id(), auth.display_name().to_owned());
        let pinned =
            raster::pin_derived_pmtiles(&mut edit, id, (pin.0, &pin.1), webp, actor).await?;
        edit.commit().await?;
        Ok::<_, ComputeError>(pinned)
    }
    .await;
    if let Ok(Some(pinned)) = pinned {
        return Ok(pinned);
    }

    // COMMIT may have succeeded even if its acknowledgement was lost. A fresh
    // scoped read either confirms that exact pin or leaves its outcome unknown.
    // On denied access, query failure, or a nonmatching pin, retain the object.
    let mut read = authorize(state, auth, ids, true).await?;
    let receipt = raster::derived_pmtiles_receipt(&mut read, id, (pin.0, &pin.1)).await?;
    read.commit().await?;
    if receipt.is_none() {
        // A successfully authorized lookup confirms the layer was deleted.
        // The derived key is unique to this never-reused server-generated layer ID.
        if client.delete_object(&key).await.is_err() {
            tracing::warn!(layer = %id, "archive of deleted layer could not be removed");
        }
    } else if matches!(&receipt, Some((_, false))) {
        tracing::warn!(layer = %id, "WebP pin unconfirmed; retaining archive for reconciliation");
    }
    confirmed_archive_receipt(receipt)
}

async fn report(
    State(state): State<AppState>,
    auth: ReadActor,
    Path(ids): Path<(Uuid, Uuid)>,
    req: Request,
) -> Result<Json<Value>> {
    csrf_as(&state, &auth, req.headers())?;
    let mut read = authorize(&state, &auth, ids, false).await?;
    let _permit = gate()?;
    let (kind, bytes) = body(req, MIB).await?;
    let form = Form::parse(&kind, &bytes)?;
    let method = form.required("method")?;
    let id = form.id("source_id")?.ok_or(ComputeError::InvalidRequest)?;
    let band = form.band("band", 1)?;
    let zones = form.text("zones_json")?;
    let interval = form.text("interval")?;
    // Profile, streams and polygonize take an optional JSON `params` object.
    let params = form.params(MIB)?;
    let flag = match method {
        "zonal" => "--zonal",
        "contour" => "--contour",
        "profile" => "--profile",
        "streams" => "--streams",
        "polygonize" => "--polygonize",
        _ => return Err(invalid("Unsupported raster report")),
    };
    if zones.is_some() != (method == "zonal")
        || interval.is_some() != (method == "contour")
        || (params.is_some() && matches!(method, "zonal" | "contour"))
        || (params.is_none() && method == "profile")
    {
        return Err(invalid(
            "Provide zones, contour interval or report parameters",
        ));
    }
    let zones = zones
        .map(|s| {
            if s.chars().count() > 750_000 {
                return Err(invalid("Invalid report parameters"));
            }
            let value: Value =
                serde_json::from_str(s).map_err(|_| invalid("Invalid report parameters"))?;
            if !value
                .as_array()
                .is_some_and(|v| (1..=100).contains(&v.len()) && v.iter().all(Value::is_object))
            {
                return Err(invalid("Invalid report parameters"));
            }
            Ok(value)
        })
        .transpose()?;
    let interval = interval
        .map(|s| {
            s.parse::<f64>()
                .ok()
                .filter(|x| x.is_finite() && *x > 0.0)
                .ok_or_else(|| invalid("Invalid report parameters"))
        })
        .transpose()?;
    let data = existing(&mut read, id, "Input raster not found in this project").await?;
    read.commit().await?;
    let scratch = Scratch::create()?;
    let source = scratch.stage("source.tif", &data, MAX_INPUT).await?;
    let result = if let Some(interval) = interval {
        // E09 contour uses the existing bounded native GDAL worker; never
        // fall back to the interpreter if the native operation fails.
        native_worker_with_timeout(
            &scratch,
            &[
                OsStr::new("--contour"),
                source.as_os_str(),
                OsStr::new(&band.to_string()),
                OsStr::new(&interval.to_string()),
            ],
            65,
            4_000_000,
        )
        .await?
    } else {
        let config = scratch.path("config.json");
        tokio::fs::write(
            &config,
            json!({"zones": zones, "interval": null, "params": params}).to_string(),
        )
        .await
        .map_err(|_| invalid("Raster workspace unavailable"))?;
        native_worker_with_timeout(
            &scratch,
            &[
                OsStr::new(flag),
                source.as_os_str(),
                OsStr::new(&band.to_string()),
                config.as_os_str(),
            ],
            65,
            4_000_000,
        )
        .await?
    };
    let mut read = authorize(&state, &auth, ids, false).await?;
    if raster::file_size(&mut read, id).await?.is_none() {
        return Err(detail(
            StatusCode::CONFLICT,
            "Input raster removed during processing",
        ));
    }
    read.commit().await?;
    Ok(Json(result))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TerrainProfile {
    elevation_unit: String,
    vertical_reference: String,
    reference_label: String,
    acknowledge_dem: bool,
}

async fn terrain(
    State(state): State<AppState>,
    auth: ReadActor,
    headers: HeaderMap,
    Path((org, project, layer)): Path<(Uuid, Uuid, Uuid)>,
    input: std::result::Result<Json<TerrainProfile>, axum::extract::rejection::JsonRejection>,
) -> Result<Response> {
    csrf_as(&state, &auth, &headers)?;
    human_only(
        &state,
        &auth,
        (org, project),
        "Terrain preview requires human project access",
    )
    .await?;
    let Json(input) = input.map_err(|_| ComputeError::InvalidRequest)?;
    if input.elevation_unit != "metre"
        || !input.acknowledge_dem
        || !matches!(
            input.vertical_reference.as_str(),
            "local" | "orthometric" | "ellipsoidal"
        )
        || !(1..=120).contains(&input.reference_label.chars().count())
    {
        return Err(ComputeError::InvalidRequest);
    }
    let label = input.reference_label.trim();
    if label.is_empty() {
        return Err(invalid("Declare the vertical reference"));
    }
    let _permit = gate()?;
    let mut read = authorize(&state, &auth, (org, project), false).await?;
    let (name, metadata) = raster::metadata(&mut read, layer)
        .await?
        .ok_or_else(|| detail(StatusCode::NOT_FOUND, "DEM layer not found"))?;
    if metadata["method"] != "band"
        || metadata.get("output_bands").unwrap_or(&json!(1)) != &json!(1)
    {
        return Err(invalid(
            "Select an imported single elevation band, not an index",
        ));
    }
    let data = existing(&mut read, layer, "DEM layer not found").await?;
    read.commit().await?;
    let scratch = Scratch::create()?;
    let source = scratch.stage("source.tif", &data, MAX_INPUT).await?;
    let mut result = native_worker(&scratch, &[source.as_os_str()], 1_000_000).await?;
    let mut read = authorize(&state, &auth, (org, project), false).await?;
    if raster::file_size(&mut read, layer).await?.is_none() {
        return Err(detail(
            StatusCode::CONFLICT,
            "DEM was deleted during sampling",
        ));
    }
    read.commit().await?;
    result["source_id"] = json!(layer);
    result["name"] = json!(name);
    result["elevation_unit"] = json!("metre");
    result["vertical_reference"] = json!(input.vertical_reference);
    result["reference_label"] = json!(label);
    result["render_origin_m"] = result["min_m"].clone();
    result["declared_by_user"] = json!(true);
    let mut response = Json(result).into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    response.headers_mut().insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_receipt_requires_exact_committed_pin() {
        let current = json!({"id": "layer", "webp": {"format": "pmtiles"}});
        let confirmed = confirmed_archive_receipt(Some((current.clone(), true)))
            .ok()
            .expect("matching receipt");
        assert_eq!(confirmed, current);
        let unknown = confirmed_archive_receipt(Some((json!({"id": "layer"}), false)));
        assert!(matches!(
            unknown,
            Err(ComputeError::Storage(TransferError::Coded {
                status: 503,
                code: "RASTER_ARCHIVE_OUTCOME_UNKNOWN",
                ..
            }))
        ));
        assert!(matches!(
            confirmed_archive_receipt(None),
            Err(ComputeError::Detail(StatusCode::NOT_FOUND, _))
        ));
    }

    fn publish(body: &str) -> std::result::Result<PublishCloud, serde_json::Error> {
        serde_json::from_str(body)
    }

    #[tokio::test]
    async fn cloud_objects_stage_in_pinned_chunks_hashed_and_geotiff_only() {
        use crate::transfers::object_s3::tests::{fixture, key, Scripted};
        use sha2::{Digest, Sha256};
        fn answers(chunks: &[String]) -> Vec<Scripted> {
            let size: usize = chunks.iter().map(String::len).sum();
            let tag = |extra: (&'static str, String)| vec![("etag", "\"v1\"".to_owned()), extra];
            let mut out = vec![Some((
                200,
                tag(("content-length", size.to_string())),
                String::new(),
            ))];
            let mut start = 0;
            for chunk in chunks {
                let end = start + chunk.len() - 1;
                let range = format!("bytes {start}-{end}/{size}");
                out.push(Some((206, tag(("content-range", range)), chunk.clone())));
                start = end + 1;
            }
            out
        }
        let mib = MAX_RANGE_BYTES as usize;
        let chunks = [format!("II*\u{0}{}", "a".repeat(mib - 4)), "xyz".to_owned()];
        let object: String = chunks.concat();
        let (client, seen) = fixture(answers(&chunks)).await;
        let size = object.len() as u64;
        let Ok(reader) = CommittedObjectReader::open(client, key(), size, "\"v1\"").await else {
            panic!("the verified version opens");
        };
        let scratch = Scratch::create().ok().unwrap();
        let Ok((path, sha256)) = stage_cloud_object(&scratch, &reader).await else {
            panic!("a GeoTIFF object stages");
        };
        assert_eq!(std::fs::read(&path).unwrap(), object.as_bytes());
        assert_eq!(sha256, hex::encode(Sha256::digest(object.as_bytes())));
        {
            let seen = seen.lock().unwrap();
            let ranges: Vec<_> = seen[1..].iter().map(|s| s.header("range")).collect();
            assert_eq!(
                ranges,
                [
                    Some(format!("bytes=0-{}", mib - 1).as_str()),
                    Some(format!("bytes={mib}-{}", mib + 2).as_str())
                ]
            );
            assert!(seen[1..]
                .iter()
                .all(|s| s.header("if-match") == Some("\"v1\"")));
        }

        // Anything that is not a TIFF is refused after the first chunk.
        let zip = ["PK\u{3}\u{4}not a raster".to_owned()];
        let (client, _) = fixture(answers(&zip)).await;
        let Ok(reader) =
            CommittedObjectReader::open(client, key(), zip[0].len() as u64, "\"v1\"").await
        else {
            panic!("the verified version opens");
        };
        let scratch = Scratch::create().ok().unwrap();
        assert!(stage_cloud_object(&scratch, &reader).await.is_err());
    }

    #[tokio::test]
    async fn brokered_worker_ranges_are_pinned_exact_and_budgeted() {
        use crate::transfers::object_s3::tests::{fixture, key, Scripted};
        let object = "II*\u{0}0123456789";
        let size = object.len();
        let pinned = |extra: (&'static str, String)| vec![("etag", "\"v1\"".to_owned()), extra];
        let head = || -> Scripted {
            Some((
                200,
                pinned(("content-length", size.to_string())),
                String::new(),
            ))
        };
        let range = |start: usize, end: usize| -> Scripted {
            let answer = format!("bytes {start}-{end}/{size}");
            Some((
                206,
                pinned(("content-range", answer)),
                object[start..=end].to_owned(),
            ))
        };
        let frame = |offset: u64, length: u32| {
            let mut frame = vec![b'R'];
            frame.extend(offset.to_le_bytes());
            frame.extend(length.to_le_bytes());
            frame
        };
        // The worker's frames go in one end of a pipe; the API answers on the other.
        async fn serve(
            reader: &CommittedObjectReader,
            frames: Vec<u8>,
        ) -> (Result<()>, tokio::io::DuplexStream) {
            let (mut worker, api) = tokio::io::duplex(1 << 16);
            worker.write_all(&frames).await.unwrap();
            let (mut from_worker, mut to_worker) = tokio::io::split(api);
            let served = serve_ranges(&mut from_worker, &mut to_worker, reader).await;
            (served, worker)
        }
        let open = |client| CommittedObjectReader::open(client, key(), size as u64, "\"v1\"");

        let (client, seen) = fixture(vec![head(), range(0, 3), range(10, 13)]).await;
        let Ok(reader) = open(client).await else {
            panic!("the verified version opens");
        };
        let frames = [frame(0, 4), frame(10, 4), b"J{}".to_vec()].concat();
        let (served, mut worker) = serve(&reader, frames).await;
        assert!(served.is_ok());
        let mut answers = [0u8; 16];
        worker.read_exact(&mut answers).await.unwrap();
        let four = 4u32.to_le_bytes();
        assert_eq!(
            answers.as_slice(),
            [&four[..], b"II*\0", &four, b"6789"].concat()
        );
        {
            let seen = seen.lock().unwrap();
            let ranges: Vec<_> = seen[1..].iter().map(|s| s.header("range")).collect();
            assert_eq!(ranges, [Some("bytes=0-3"), Some("bytes=10-13")]);
            assert!(seen[1..]
                .iter()
                .all(|s| s.header("if-match") == Some("\"v1\"")));
        }

        // Over the byte budget, past the object or not a frame: refused before any read.
        for frames in [
            frame(0, (BROKER_BYTES + 1) as u32),
            frame(size as u64 - 2, 4),
            b"X".to_vec(),
        ] {
            let (client, seen) = fixture(vec![head()]).await;
            let Ok(reader) = open(client).await else {
                panic!("the verified version opens");
            };
            let (served, _) = serve(&reader, frames).await;
            assert!(served.is_err());
            assert_eq!(seen.lock().unwrap().len(), 1, "only the version check");
        }
    }

    #[test]
    fn cloud_publication_requests_are_strict() {
        let id = "\"upload_id\":\"6f1c2e8a-0000-4000-8000-000000000001\"";
        let plan = |body: String| publish_plan(&publish(&body).unwrap()).ok();
        assert_eq!(
            plan(format!(r#"{{{id},"name":"Ortho","render":"rgb"}}"#)),
            Some(("rgb", 1, 2, 3))
        );
        assert_eq!(
            plan(format!(r#"{{{id},"name":"DSM","render":"band"}}"#)),
            Some(("band", 1, 2, 3))
        );
        assert_eq!(
            plan(format!(r#"{{{id},"name":"DSM","render":"band","band":4}}"#)),
            Some(("band", 4, 2, 3))
        );
        for refused in [
            format!(r#"{{{id},"name":"  ","render":"rgb"}}"#),
            format!(r#"{{{id},"name":"{}","render":"rgb"}}"#, "x".repeat(161)),
            format!(r#"{{{id},"name":"O","render":"rgb","band":1}}"#),
            format!(r#"{{{id},"name":"O","render":"band","band":0}}"#),
            format!(r#"{{{id},"name":"O","render":"band","band":17}}"#),
            format!(r#"{{{id},"name":"O","render":"ndvi"}}"#),
        ] {
            assert_eq!(plan(refused.clone()), None, "{refused}");
        }
        // No client-chosen keys, URLs or paths are accepted.
        assert!(publish(&format!(r#"{{{id},"name":"O","render":"rgb","key":"x"}}"#)).is_err());
        assert!(publish(r#"{"name":"O","render":"rgb"}"#).is_err());
        assert!(publish(r#"{"upload_id":"not-a-uuid","name":"O","render":"rgb"}"#).is_err());
    }

    #[test]
    fn sentinel_profile_is_bounded() {
        assert!(sentinel_valid("S2A_MSIL2A_20260101", "05.09"));
        assert!(!sentinel_valid("S2A_MSIL2A_../", "05.09"));
        assert!(!sentinel_valid("S2A_MSIL2A_20260101", "5.9"));
    }

    #[test]
    fn params_must_be_a_bounded_json_object() {
        let parse = |body: &'static str| match Form::parse(
            "application/x-www-form-urlencoded",
            body.as_bytes(),
        ) {
            Ok(form) => form.params(16).map_err(|_| ()),
            Err(_) => Err(()),
        };
        assert_eq!(parse("method=band").unwrap(), None);
        assert_eq!(
            parse("params=%7B%22epsg%22%3A3405%7D").unwrap(),
            Some(json!({"epsg": 3405}))
        );
        assert!(parse("params=%5B1%5D").is_err());
        assert!(parse("params=not-json").is_err());
        assert!(parse("params=%7B%22level%22%3A%2212345678901%22%7D").is_err());
    }
}
