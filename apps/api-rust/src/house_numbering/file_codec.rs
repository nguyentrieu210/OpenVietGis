//! Bounded E15 codec/render subprocess. Never pass database credentials or
//! authorize an operation here; only Rust handlers can publish an artifact.

use crate::connectors::transfer_worker::WorkDir;
use ovg_core::AppError;
use serde_json::Value;
use std::path::PathBuf;
use std::process::Stdio;
use std::{fs::File, io, time::Duration};
use tokio::sync::Semaphore;

const LIMIT: usize = 64 * 1024 * 1024;
mod csv;
mod csv_import;
mod dxf_import;
mod export;
mod import;
mod packet_pdf;
pub(super) use packet_pdf::plates::{check_plate_approval, check_plate_numbers};
mod register;
mod shape_import;
mod shapefile_zip;
mod xlsx;
const DRIVER: &str = include_str!("file_codec.py");
static SLOTS: Semaphore = Semaphore::const_new(2);

fn unavailable() -> AppError {
    AppError::service_unavailable(
        "FORMAT_ENGINE_UNAVAILABLE",
        "House-numbering format engine unavailable",
    )
}

type Encoder = fn(&Value, usize) -> Result<Vec<u8>, AppError>;
fn native_encoder(req: &Value) -> Option<Encoder> {
    if req["action"] == "packet" {
        return match req["kind"].as_str()? {
            "register" => Some(register::encode),
            "decision" => Some(packet_pdf::decision),
            "appendix" => Some(packet_pdf::appendix),
            "plates" => Some(packet_pdf::plates::encode),
            _ => None,
        };
    }
    if req["action"] != "export" {
        return None;
    }
    match req["format"].as_str()? {
        "csv" => Some(csv::encode),
        "geojson" => Some(export::geojson),
        "dxf" => Some(export::dxf),
        "shapefile_zip" => Some(shapefile_zip::encode),
        _ => None,
    }
}

/// Single-threaded child, started in a private directory before initializing server state.
pub fn export_cli() -> Result<(), Box<dyn std::error::Error>> {
    codec_cli(false)
}
pub fn import_cli() -> Result<(), Box<dyn std::error::Error>> {
    codec_cli(true)
}

fn codec_cli(importing: bool) -> Result<(), Box<dyn std::error::Error>> {
    let _limits = crate::transfers::inspection_file::limits::apply(25, LIMIT)?;
    let input = File::open("request.json")?;
    if input.metadata()?.len() > LIMIT as u64 {
        return Err("oversized request".into());
    }
    let req: Value = serde_json::from_reader(io::BufReader::new(input))?;
    let (output, result) = if importing {
        if req["action"] != "parse" {
            return Err("unsupported native import".into());
        }
        let data = File::open("input.bin")?;
        if data.metadata()?.len() > super::files::MAX_IMPORT as u64 {
            return Err("oversized import".into());
        }
        let mut bytes = Vec::new();
        io::Read::read_to_end(&mut io::BufReader::new(data), &mut bytes)?;
        let decoded = match req["format"].as_str() {
            Some("geojson") => import::geojson(&bytes, LIMIT),
            Some("csv") => csv_import::decode(&bytes, LIMIT),
            Some("dxf") => dxf_import::decode(&bytes, LIMIT),
            Some("shapefile_zip") => shape_import::decode(&bytes, LIMIT),
            Some("xlsx") => xlsx::decode(&bytes, LIMIT),
            _ => Err(AppError::validation(
                "IMPORT_FORMAT",
                "unsupported import format",
            )),
        };
        ("result.json", decoded)
    } else {
        let encode = native_encoder(&req).ok_or("unsupported native export")?;
        ("output.bin", encode(&req, LIMIT))
    };
    let reply = match result {
        Ok(bytes) => {
            std::fs::write(output, bytes)?;
            serde_json::json!({"ok":true})
        }
        Err(AppError::Validation { code, message, .. }) => {
            serde_json::json!({"ok":false,"code":code,"message":message})
        }
        Err(AppError::Conflict { code, message, .. }) => {
            serde_json::json!({"ok":false,"code":code,"message":message,"conflict":true})
        }
        Err(e) => return Err(e.into()),
    };
    serde_json::to_writer(io::stdout().lock(), &reply)?;
    Ok(())
}

fn error_code(code: &str) -> &'static str {
    match code {
        "IMPORT_FORMAT" => "IMPORT_FORMAT",
        "IMPORT_HEADER" => "IMPORT_HEADER",
        "IMPORT_CSV" => "IMPORT_CSV",
        "IMPORT_ENCODING" => "IMPORT_ENCODING",
        "IMPORT_XLSX" => "IMPORT_XLSX",
        "IMPORT_GEOJSON" => "IMPORT_GEOJSON",
        "IMPORT_DXF" => "IMPORT_DXF",
        "IMPORT_SHP" => "IMPORT_SHP",
        "IMPORT_ARCHIVE" => "IMPORT_ARCHIVE",
        "IMPORT_ROW_LIMIT" => "IMPORT_ROW_LIMIT",
        "REPORT_SIZE_EXCEEDED" => "REPORT_SIZE_EXCEEDED",
        "EXPORT_CRS" => "EXPORT_CRS",
        "EXPORT_DBF_FIELDS" => "EXPORT_DBF_FIELDS",
        "APPROVAL_REQUIRED" => "APPROVAL_REQUIRED",
        "STALE_APPROVAL" => "STALE_APPROVAL",
        "INVALID_FEATURE_ID" => "INVALID_FEATURE_ID",
        "INVALID_PLATE_BATCH" => "INVALID_PLATE_BATCH",
        "EMPTY_PLATE_BATCH" => "EMPTY_PLATE_BATCH",
        "INVALID_PACKET_KIND" => "INVALID_PACKET_KIND",
        _ => "FORMAT_ENGINE_FAILED",
    }
}

pub(super) async fn run(
    req: &Value,
    input: Option<&[u8]>,
    result_json: bool,
) -> Result<Vec<u8>, AppError> {
    let native_mode = if native_encoder(req).is_some() {
        Some("--house-numbering-export")
    } else if req["action"] == "parse" {
        Some("--house-numbering-import")
    } else if req["action"] == "document" {
        None
    } else if req["action"] == "packet" {
        return Err(AppError::validation(
            "INVALID_PACKET_KIND",
            "Unsupported output",
        ));
    } else {
        return Err(AppError::validation(
            "FORMAT_ENGINE_FAILED",
            "Unsupported export format",
        ));
    };
    if native_mode.is_none() && !crate::raster_compute::worker_nonroot() {
        return Err(unavailable());
    }
    let _slot = SLOTS.try_acquire().map_err(|_| unavailable())?;
    if input.is_some_and(|v| v.len() > LIMIT) {
        return Err(AppError::validation(
            "REPORT_SIZE_EXCEEDED",
            "Format payload exceeds byte limit",
        ));
    }
    let mut request = export::Output::new(LIMIT);
    serde_json::to_writer(&mut request, req).map_err(|_| {
        AppError::validation("REPORT_SIZE_EXCEEDED", "Format payload exceeds byte limit")
    })?;
    let scratch = WorkDir::create("hn").map_err(|_| unavailable())?;
    tokio::fs::write(scratch.0.join("request.json"), request.bytes)
        .await
        .map_err(|_| unavailable())?;
    if let Some(input) = input {
        tokio::fs::write(scratch.0.join("input.bin"), input)
            .await
            .map_err(|_| unavailable())?;
    }
    let mut command = if let Some(mode) = native_mode {
        let mut cmd = tokio::process::Command::new(
            crate::field_snapshot::reader_executable().map_err(|_| unavailable())?,
        );
        cmd.arg(mode);
        cmd
    } else {
        tokio::fs::write(scratch.0.join("driver.py"), DRIVER)
            .await
            .map_err(|_| unavailable())?;
        let python = std::env::var_os("OPENVIETGIS_CAD_PYTHON")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("VIRTUAL_ENV").map(|p| PathBuf::from(p).join("bin/python3"))
            })
            .unwrap_or_else(|| PathBuf::from("/usr/bin/python3"));
        let mut cmd = tokio::process::Command::new(python);
        cmd.args(["-I", "-B", "driver.py"]);
        cmd
    };
    let out = tokio::time::timeout(
        Duration::from_secs(35),
        command
            .current_dir(&scratch.0)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "C.UTF-8")
            .env("HOME", &scratch.0)
            .env("TMPDIR", &scratch.0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| unavailable())?
    .map_err(|_| unavailable())?;
    if !out.status.success() || out.stdout.len() > 8192 {
        return Err(unavailable());
    }
    let reply: Value = serde_json::from_slice(&out.stdout).map_err(|_| unavailable())?;
    if reply["ok"].as_bool() != Some(true) {
        let code = error_code(reply["code"].as_str().unwrap_or_default());
        let message = reply["message"]
            .as_str()
            .unwrap_or("Format processing failed");
        if reply["conflict"].as_bool() == Some(true) {
            return Err(AppError::conflict(code, message));
        }
        return Err(AppError::validation(code, message));
    }
    let output = scratch.0.join(if result_json {
        "result.json"
    } else {
        "output.bin"
    });
    let meta = tokio::fs::metadata(&output)
        .await
        .map_err(|_| unavailable())?;
    if meta.len() == 0 || meta.len() > LIMIT as u64 {
        return Err(unavailable());
    }
    tokio::fs::read(output).await.map_err(|_| unavailable())
}
