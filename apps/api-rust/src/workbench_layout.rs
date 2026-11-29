//! Human-only personal layout snapshots. No business state or executable panels.
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use ovg_storage::editing::{Guard, Permission};
use ovg_storage::workbench_layout as store;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::edit_auth::{open, Actor, Failure};
use crate::identity::{require_csrf, HumanSession};
use crate::AppState;

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/organizations/{organization_id}/projects/{project_id}/me/workbench-layout",
            get(read).put(write),
        )
        .layer(DefaultBodyLimit::max(160000))
}

fn error(status: StatusCode, detail: &'static str) -> Response {
    (status, Json(json!({"detail": detail}))).into_response()
}

fn private(value: Value) -> Response {
    ([(header::CACHE_CONTROL, "no-store")], Json(value)).into_response()
}

async fn scope<'a>(
    state: &'a AppState,
    actor: &Actor,
    org: &str,
    project: &str,
) -> Result<ovg_storage::editing::EditScope<'a>, Response> {
    let mut scope = open(state, actor, org, project, Guard::Read)
        .await
        .map_err(IntoResponse::into_response)?
        .ok_or_else(|| error(StatusCode::BAD_REQUEST, "Invalid project scope"))?;
    scope
        .authorize(Permission::Read)
        .await
        .map_err(|e| Failure::Edit(e).into_response())?;
    if scope.is_scoped() {
        return Err(error(StatusCode::FORBIDDEN, "Full project read required"));
    }
    Ok(scope)
}

async fn read(
    State(state): State<AppState>,
    Path((org, project)): Path<(String, String)>,
    session: HumanSession,
) -> Result<Response, Response> {
    let actor = Actor::Human(session);
    let mut scope = scope(&state, &actor, &org, &project).await?;
    let result = store::read(&mut scope).await.map_err(|_| {
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "Layout storage unavailable",
        )
    })?;
    scope
        .commit()
        .await
        .map_err(|e| Failure::Edit(e).into_response())?;
    Ok(private(result))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Write {
    revision: i32,
    layout: Value,
}

async fn write(
    State(state): State<AppState>,
    Path((org, project)): Path<(String, String)>,
    session: HumanSession,
    headers: HeaderMap,
    Json(input): Json<Write>,
) -> Result<Response, Response> {
    require_csrf(&state, &session, &headers).map_err(IntoResponse::into_response)?;
    if !(0..i32::MAX).contains(&input.revision) || !valid_layout(&input.layout) {
        return Err(error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Invalid portable layout",
        ));
    }
    let actor = Actor::Human(session);
    let mut scope = scope(&state, &actor, &org, &project).await?;
    let revision = store::write(&mut scope, input.revision, input.layout)
        .await
        .map_err(|_| {
            error(
                StatusCode::SERVICE_UNAVAILABLE,
                "Layout storage unavailable",
            )
        })?
        .ok_or_else(|| error(StatusCode::CONFLICT, "Layout changed on another device"))?;
    scope
        .commit()
        .await
        .map_err(|e| Failure::Edit(e).into_response())?;
    Ok(private(json!({"revision": revision})))
}

fn keys(value: &Value, allowed: &[&str]) -> bool {
    value
        .as_object()
        .is_some_and(|m| m.keys().all(|k| allowed.contains(&k.as_str())))
}

fn identifier(value: &Value) -> bool {
    value.as_str().is_some_and(|s| {
        !s.is_empty()
            && s.len() <= 96
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
    })
}

fn number(value: &Value) -> bool {
    value
        .as_f64()
        .is_some_and(|n| n.is_finite() && n.abs() <= 100000.0)
}

fn group(value: &Value) -> bool {
    keys(value, &["id", "views", "activeView"])
        && identifier(&value["id"])
        && value["views"]
            .as_array()
            .is_some_and(|a| a.len() <= 64 && a.iter().all(identifier))
        && (value.get("activeView").is_none() || identifier(&value["activeView"]))
}

fn node(value: &Value, depth: u8, budget: &mut usize) -> bool {
    if depth > 16 || *budget == 0 || !keys(value, &["type", "size", "data"]) {
        return false;
    }
    *budget -= 1;
    if value.get("size").is_some() && !number(&value["size"]) {
        return false;
    }
    match value["type"].as_str() {
        Some("leaf") => group(&value["data"]),
        Some("branch") => value["data"]
            .as_array()
            .is_some_and(|a| a.iter().all(|n| node(n, depth + 1, budget))),
        _ => false,
    }
}

fn valid_layout(value: &Value) -> bool {
    if !keys(value, &["version", "layout"])
        || value["version"] != 1
        || value.to_string().len() > 128000
    {
        return false;
    }
    let l = &value["layout"];
    let g = &l["grid"];
    let mut budget = 128;
    if !keys(l, &["grid", "panels", "activeGroup", "floatingGroups"])
        || !keys(g, &["root", "width", "height", "orientation"])
        || !number(&g["width"])
        || !number(&g["height"])
        || !matches!(g["orientation"].as_str(), Some("HORIZONTAL" | "VERTICAL"))
            && !matches!(g["orientation"].as_i64(), Some(0 | 1))
        || !node(&g["root"], 0, &mut budget)
    {
        return false;
    }
    let Some(panels) = l["panels"].as_object() else {
        return false;
    };
    // Initial server sync intentionally supports built-in panels only.
    let allowed = [
        ("map", "Bản đồ"),
        ("layers", "Lớp"),
        ("inspector", "Thông tin"),
        ("attributes", "Thuộc tính"),
        ("comparison", "Bản đồ so sánh"),
        ("comparison2", "Bản đồ so sánh 2"),
        ("comparison3", "Bản đồ so sánh 3"),
        ("temporal", "Bản đồ thời gian"),
        ("processing", "Hộp công cụ xử lý"),
        ("modeler", "Processing Modeler"),
        ("ai", "AI Copilot"),
        ("scene", "Các lớp 3D"),
        ("overview", "Tổng quan không gian"),
    ];
    if !panels.contains_key("map") || panels.len() > allowed.len() {
        return false;
    }
    if !panels.iter().all(|(id, p)| {
        keys(
            p,
            &[
                "id",
                "contentComponent",
                "title",
                "renderer",
                "tabComponent",
            ],
        ) && p["id"].as_str() == Some(id.as_str())
            && p["contentComponent"].as_str() == Some(id.as_str())
            && allowed
                .iter()
                .any(|(k, t)| *k == id.as_str() && p["title"].as_str() == Some(*t))
            && p["renderer"] == "always"
            && (p.get("tabComponent").is_none() || p["tabComponent"] == "props.defaultTabComponent")
    }) {
        return false;
    }
    if l.get("activeGroup").is_some() && !identifier(&l["activeGroup"]) {
        return false;
    }
    if let Some(f) = l.get("floatingGroups") {
        return f.as_array().is_some_and(|a| {
            a.len() <= 32
                && a.iter().all(|v| {
                    keys(v, &["data", "position"])
                        && group(&v["data"])
                        && keys(
                            &v["position"],
                            &["width", "height", "left", "right", "top", "bottom"],
                        )
                        && v["position"]
                            .as_object()
                            .is_some_and(|m| m.values().all(number))
                })
        });
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_untrusted_layout_content() {
        let mut value = json!({
            "version":1,
            "layout":{
                "grid":{"width":800,"height":600,"orientation":"HORIZONTAL",
                    "root":{"type":"leaf","data":{"id":"g1","views":["map"]}}},
                "panels":{"map":{"id":"map","contentComponent":"map",
                    "title":"Bản đồ","renderer":"always"}}
            }
        });
        assert!(valid_layout(&value));
        value["layout"]["panels"]["map"]["params"] = json!({"token":"x"});
        assert!(!valid_layout(&value));
        value["layout"]["panels"]["map"]
            .as_object_mut()
            .unwrap()
            .remove("params");
        value["layout"]["popoutGroups"] = json!([]);
        assert!(!valid_layout(&value));
    }
}
