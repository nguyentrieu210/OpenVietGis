//! E10 CAD/DXF parsing, georeferenced draft export and native delta preview, run in the
//! resource-bounded connector child. Drawings outside the native DXF profile are refused
//! with `CAD_NATIVE_UNSUPPORTED`.

use crate::connectors::transfer_worker::{run_cad_draft, run_cad_preview, run_report, WorkerError};
use ovg_storage::editing::EditError;
use serde_json::Value;

fn native_worker_error(e: WorkerError) -> EditError {
    match e.code {
        Some(code) if e.status.as_u16() == 409 => EditError::conflict(code, e.message),
        Some(code) => EditError::validation(code, e.message),
        None if e.status.as_u16() == 500 => EditError::Internal(e.message),
        None => EditError::detail(e.status.as_u16(), e.message),
    }
}

pub(crate) async fn run_parse_dxf(payload: &[u8], mut req: Value) -> Result<Value, EditError> {
    req["action"] = Value::String(
        if req["georef"].is_null() {
            "inspect_cad"
        } else {
            "inspect_placed_cad"
        }
        .to_owned(),
    );
    let result = run_report(payload, req)
        .await
        .map_err(native_worker_error)?;
    if result["ok"] != true || !result["features"].is_array() || !result["wkts"].is_array() {
        return Err(EditError::Internal(
            "Invalid native CAD inspection report".into(),
        ));
    }
    Ok(result)
}

/// SPEC 102: read-only placed CAD reference (no writes, no conversion record).
pub(crate) async fn run_cad_reference(payload: &[u8], mut req: Value) -> Result<Value, EditError> {
    req["action"] = Value::String("reference_cad".into());
    let result = run_report(payload, req)
        .await
        .map_err(native_worker_error)?;
    if result["ok"] != true || result["crs_code"] != 3857 || !result["features"].is_array() {
        return Err(EditError::Internal(
            "Invalid native CAD reference report".into(),
        ));
    }
    Ok(result)
}

pub(crate) async fn run_export_georef_draft(
    original: &[u8],
    mut req: Value,
) -> Result<(Value, Vec<u8>), EditError> {
    req["action"] = Value::String("export_placed_cad".into());
    run_cad_draft(original, req)
        .await
        .map_err(native_worker_error)
}

pub(crate) async fn run_preview_native_import(
    original: &[u8],
    candidate: &[u8],
    mut req: Value,
) -> Result<Value, EditError> {
    req["action"] = Value::String("preview_native_cad".to_owned());
    let result = run_cad_preview(original, candidate, req)
        .await
        .map_err(native_worker_error)?;
    if result["ok"] != true || !result["operations"].is_array() {
        return Err(EditError::Internal(
            "Invalid native CAD preview report".into(),
        ));
    }
    Ok(result)
}

pub(crate) fn cad_code(code: &str) -> &'static str {
    match code {
        "CAD_FORMAT_UNSUPPORTED" => "CAD_FORMAT_UNSUPPORTED",
        "CAD_NATIVE_UNSUPPORTED" => "CAD_NATIVE_UNSUPPORTED",
        "UNGEOREFERENCED_CAD_REJECTED" => "UNGEOREFERENCED_CAD_REJECTED",
        "CAD_FILE_LIMIT" => "CAD_FILE_LIMIT",
        "CAD_VERSION_UNSUPPORTED" => "CAD_VERSION_UNSUPPORTED",
        "CAD_UNIT_MISMATCH" => "CAD_UNIT_MISMATCH",
        "CAD_ENTITY_LIMIT" => "CAD_ENTITY_LIMIT",
        "CAD_COORDINATE_LIMIT" => "CAD_COORDINATE_LIMIT",
        "CAD_3D_UNSUPPORTED" => "CAD_3D_UNSUPPORTED",
        "CAD_OCS_UNSUPPORTED" => "CAD_OCS_UNSUPPORTED",
        "CAD_CURVE_LIMIT" => "CAD_CURVE_LIMIT",
        "CAD_WIDTH_UNSUPPORTED" => "CAD_WIDTH_UNSUPPORTED",
        "CAD_BULGE_UNSUPPORTED" => "CAD_BULGE_UNSUPPORTED",
        "CAD_NO_GEOMETRY" => "CAD_NO_GEOMETRY",
        "CAD_MIXED_FAMILIES" => "CAD_MIXED_FAMILIES",
        "CAD_GEOMETRY_UNSUPPORTED" => "CAD_GEOMETRY_UNSUPPORTED",
        "CAD_GEOREFERENCE_INVALID" => "CAD_GEOREFERENCE_INVALID",
        "CAD_GEOREFERENCE_CONFIRM_REQUIRED" => "CAD_GEOREFERENCE_CONFIRM_REQUIRED",
        "CAD_DELTA_UNSUPPORTED" => "CAD_DELTA_UNSUPPORTED",
        "STALE_CAD_REVISION" => "STALE_CAD_REVISION",
        "STALE_SOURCE_REVISION" => "STALE_SOURCE_REVISION",
        "INVALID_DXF" => "INVALID_DXF",
        "INVALID_GEOMETRY" => "INVALID_GEOMETRY",
        "CAD_INSPECTION_STALE" => "CAD_INSPECTION_STALE",
        "CAD_LOSS_ACK_REQUIRED" => "CAD_LOSS_ACK_REQUIRED",
        "DWG_ADAPTER_REQUIRED" => "DWG_ADAPTER_REQUIRED",
        "CAD_PROJECTED_CRS_REQUIRED" => "CAD_PROJECTED_CRS_REQUIRED",
        "CAD_FEATURE_LIMIT" => "CAD_FEATURE_LIMIT",
        "CAD_SPLINE_UNSUPPORTED" => "CAD_SPLINE_UNSUPPORTED",
        "CAD_CURVE_UNSUPPORTED" => "CAD_CURVE_UNSUPPORTED",
        "CAD_CURVE_TOLERANCE_REQUIRED" => "CAD_CURVE_TOLERANCE_REQUIRED",
        "EMPTY_CAD_IMPORT" => "EMPTY_CAD_IMPORT",
        "INVALID_CAD_TOLERANCE" => "INVALID_CAD_TOLERANCE",
        _ => "VALIDATION_ERROR",
    }
}
