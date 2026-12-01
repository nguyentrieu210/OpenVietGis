use super::export::Output;
use crate::transfers::codec::decode_text;
use ovg_core::AppError;
use serde_json::{Map, Value};

use std::borrow::Cow;

pub(super) fn text_input(data: &[u8]) -> Result<(Cow<'_, str>, &'static str), AppError> {
    // Python tries utf-8-sig first, even when the input has no BOM. On failure
    // it retries cp1258 on the original bytes. The encoding is stored in the batch.
    Ok(
        match std::str::from_utf8(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data)) {
            Ok(s) => (Cow::Borrowed(s), "utf-8-sig"),
            Err(_) => (
                Cow::Owned(decode_text(data, "windows-1258").ok_or_else(|| {
                    AppError::validation("IMPORT_ENCODING", "unsupported text encoding")
                })?),
                "cp1258",
            ),
        },
    )
}

pub(super) fn geojson(data: &[u8], limit: usize) -> Result<Vec<u8>, AppError> {
    let (text, encoding) = text_input(data)?;
    let invalid = |message| AppError::validation("IMPORT_GEOJSON", message);
    let mut collection: Value =
        serde_json::from_str(&text).map_err(|_| invalid("invalid GeoJSON"))?;
    if collection["type"] != "FeatureCollection" {
        return Err(invalid("GeoJSON FeatureCollection required"));
    }
    let features = collection["features"]
        .as_array_mut()
        .ok_or_else(|| invalid("GeoJSON FeatureCollection required"))?;
    if features.len() > 50_000 {
        return Err(AppError::validation(
            "IMPORT_ROW_LIMIT",
            "too many import rows",
        ));
    }

    let mut output = Output::new(limit);
    output.append(br#"{"rows":["#)?;
    for (i, feature) in features.iter_mut().enumerate() {
        let feature = feature
            .as_object_mut()
            .ok_or_else(|| invalid("GeoJSON feature object required"))?;
        let mut properties = match feature.remove("properties") {
            Some(Value::Object(map)) => map,
            None | Some(Value::Null) => Map::new(),
            _ => return Err(invalid("GeoJSON feature properties must be an object")),
        };
        let geometry = feature.remove("geometry").unwrap_or(Value::Null);
        if geometry["type"] == "Point" {
            if let Some(coords) = geometry["coordinates"].as_array().filter(|v| v.len() >= 2) {
                properties.insert("_x".to_owned(), coords[0].clone());
                properties.insert("_y".to_owned(), coords[1].clone());
            }
        }
        properties.insert("_geometry".to_owned(), geometry);
        if i != 0 {
            output.append(b",")?;
        }
        output.json(properties)?;
    }
    output.append(br#"],"encoding":"#)?;
    output.json(encoding)?;
    output.append(b"}")?;
    Ok(output.bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn row_limit_includes_fifty_thousand_features() {
        let mut input = String::from(r#"{"type":"FeatureCollection","features":["#);
        input.push_str(&"{},".repeat(49_999));
        input.push_str("{}]}");
        let bytes = geojson(input.as_bytes(), 4 * 1024 * 1024).unwrap();
        let result: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(result["rows"].as_array().unwrap().len(), 50_000);
        input.insert_str(input.len() - 2, ",{}");
        assert!(matches!(
            geojson(input.as_bytes(), 4 * 1024 * 1024),
            Err(AppError::Validation {
                code: "IMPORT_ROW_LIMIT",
                ..
            })
        ));
    }
    #[test]
    fn point_overwrites_derived_keys_and_keeps_altitude_and_nested_properties() {
        let data = br#"{"type":"FeatureCollection","features":[{"properties":{"_x":8,"detail":[1,null]},"geometry":{"type":"Point","coordinates":[0,-1,90]}},{"properties":null}]}"#;
        let result: Value = serde_json::from_slice(&geojson(data, 4096).unwrap()).unwrap();
        assert_eq!(
            result["rows"],
            json!([{"_x":0,"_y":-1,"detail":[1,null],"_geometry":{"type":"Point","coordinates":[0,-1,90]}},{"_geometry":null}])
        );
        assert!(geojson(data, 16).is_err());
        assert!(matches!(
            geojson(b"\x81", 4096),
            Err(AppError::Validation {
                code: "IMPORT_ENCODING",
                ..
            })
        ));
    }
}
