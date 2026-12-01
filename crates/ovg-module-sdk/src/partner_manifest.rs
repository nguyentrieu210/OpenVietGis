//! Shared identity and sandboxed panel contract for v1 partner manifests.
use ovg_core::AppError;
use serde_json::Value;
use std::collections::HashSet;

#[must_use]
pub fn valid_extension_key(value: &str) -> bool {
    let bytes = value.as_bytes();
    (2..=100).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes
            .iter()
            .all(|byte| matches!(*byte, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
}

#[must_use]
pub fn semver(value: &str) -> Option<(u64, u64, u64)> {
    if value.len() > 32 {
        return None;
    }
    let mut parts = value.split('.');
    let parse = |part: &str| {
        (!part.is_empty()
            && part.bytes().all(|byte| byte.is_ascii_digit())
            && (part.len() == 1 || !part.starts_with('0')))
        .then(|| part.parse::<u64>().ok())
        .flatten()
    };
    let major = parse(parts.next()?)?;
    let minor = parse(parts.next()?)?;
    let patch = parse(parts.next()?)?;
    parts.next().is_none().then_some((major, minor, patch))
}

#[must_use]
pub fn valid_partner_url(url: &str) -> bool {
    if url.len() > 2048
        || url
            .bytes()
            .any(|byte| byte <= 0x20 || byte >= 0x7f || byte == 0x5c)
        || url.contains('?')
        || url.contains('#')
    {
        return false;
    }
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let Some((host, path)) = rest.split_once('/') else {
        return false;
    };
    if host.is_empty()
        || host.contains(':')
        || host.contains('@')
        || host == "openvietgis.cloud"
        || host.ends_with(".openvietgis.cloud")
        || host.ends_with(".local")
        || host.ends_with(".localhost")
        || host.ends_with(".internal")
        || host.ends_with(".test")
        || !path.is_empty() && !url.contains('/')
    {
        return false;
    }
    let labels = host.split('.').collect::<Vec<_>>();
    labels.len() >= 2
        && labels.last().is_some_and(|label| {
            (2..=63).contains(&label.len()) && label.bytes().all(|byte| byte.is_ascii_lowercase())
        })
        && labels.iter().all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        })
}

fn validate_partner(
    extension_key: &str,
    permissions: &Value,
    commands: &Value,
    capabilities: &Value,
    entity_schemas: &Value,
    ui_contributions: &Value,
) -> bool {
    const CAPS: [&str; 7] = [
        "host_context",
        "host_notice",
        "map_view",
        "map_navigate",
        "map_selection",
        "map_overlay",
        "tool_register",
    ];
    let permissions = permissions.as_array();
    let commands = commands.as_array();
    let schemas = entity_schemas.as_object();
    let capabilities = capabilities
        .as_array()
        .and_then(|items| items.iter().map(Value::as_str).collect::<Option<Vec<_>>>());
    let ui = ui_contributions.as_array();
    let Some(capabilities) = capabilities else {
        return false;
    };
    let unique: HashSet<_> = capabilities.iter().copied().collect();
    if !extension_key.starts_with("partner_")
        || extension_key.len() <= "partner_".len()
        || permissions.is_none_or(|values| !values.is_empty())
        || commands.is_none_or(|values| !values.is_empty())
        || schemas.is_none_or(|values| !values.is_empty())
        || capabilities.is_empty()
        || unique.len() != capabilities.len()
        || capabilities.iter().any(|cap| !CAPS.contains(cap))
        || ui.is_none_or(|values| values.len() != 1)
    {
        return false;
    }
    let Some(object) = ui.and_then(|values| values[0].as_object()) else {
        return false;
    };
    let expected = [
        "id",
        "slot",
        "label",
        "route_suffix",
        "runtime",
        "url",
        "sdk_version",
    ];
    if object.len() != expected.len() || expected.iter().any(|key| !object.contains_key(*key)) {
        return false;
    }
    let label_ok = object
        .get("label")
        .and_then(Value::as_str)
        .is_some_and(|label| !label.trim().is_empty() && label.chars().count() <= 200);
    let fixed = object.get("id").and_then(Value::as_str) == Some("partner_panel")
        && object.get("slot").and_then(Value::as_str) == Some("project_panel")
        && object.get("runtime").and_then(Value::as_str) == Some("sandboxed_iframe")
        && object.get("sdk_version").and_then(Value::as_str) == Some("1.0")
        && object.get("route_suffix").and_then(Value::as_str) == Some("/partner");
    fixed
        && label_ok
        && object
            .get("url")
            .and_then(Value::as_str)
            .is_some_and(valid_partner_url)
}

pub fn validate_identity(
    extension_key: &str,
    version: &str,
    api_compatibility: &str,
) -> Result<(), AppError> {
    if !valid_extension_key(extension_key) {
        return Err(AppError::validation(
            "INVALID_EXTENSION_KEY",
            "extension_key must match ^[a-z][a-z0-9_-]{1,99}$",
        ));
    }
    if semver(version).is_none() {
        return Err(AppError::validation(
            "INVALID_VERSION",
            "version must be semver X.Y.Z",
        ));
    }
    if api_compatibility != "1.x" {
        return Err(AppError::validation(
            "INCOMPATIBLE_EXTENSION_API",
            format!("unsupported api_compatibility '{api_compatibility}'; expected '1.x'"),
        ));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn validate_partner_fields(
    extension_key: &str,
    version: &str,
    api_compatibility: &str,
    permissions: &Value,
    commands: &Value,
    capabilities: &Value,
    entity_schemas: &Value,
    ui_contributions: &Value,
) -> Result<(), AppError> {
    validate_identity(extension_key, version, api_compatibility)?;
    if !validate_partner(
        extension_key,
        permissions,
        commands,
        capabilities,
        entity_schemas,
        ui_contributions,
    ) {
        return Err(AppError::validation(
            "VALIDATION_ERROR",
            "invalid isolated partner plugin manifest",
        ));
    }
    Ok(())
}
