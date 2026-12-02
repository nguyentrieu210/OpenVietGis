//! Candidate GeoArrow/WKB IPC representation of the canonical authorized viewport.
use std::collections::HashMap;
use std::sync::Arc;

use arrow_array::{
    builder::{BinaryBuilder, StringBuilder},
    RecordBatch,
};
use arrow_ipc::writer::StreamWriter;
use arrow_schema::{DataType, Field, Schema};

use super::{
    is_display_geometry, read_unavailable, AppError, RenderRow, Value, MAX_VIEWPORT_BYTES,
    MAX_VIEWPORT_POSITIONS,
};

/// Build only from the revision-pinned, validated viewport rows. No alternate
/// DB read, access path, persistent state or change to the legacy JSON wire.
pub(super) fn build_viewport_arrow(
    context: &Value,
    features: &[RenderRow],
    limit: i64,
) -> Result<Vec<u8>, AppError> {
    let mut prefix = Vec::with_capacity(features.len());
    let mut previous: Option<&str> = None;
    let mut positions = 0_i64;
    let mut limitation = None;
    for feature in features {
        if previous.is_some_and(|id| feature.feature_id.as_str() <= id) {
            return Err(AppError::internal("viewport order must be strictly stable"));
        }
        previous = Some(feature.feature_id.as_str());
        if prefix.len() as i64 == limit {
            limitation = Some("feature_limit");
            break;
        }
        let count = i64::from(feature.positions);
        if count < 1 || positions + count > MAX_VIEWPORT_POSITIONS {
            limitation = Some("position_limit");
            break;
        }
        let wkb = feature.wkb.as_deref().ok_or_else(|| {
            AppError::internal("bounded geometry marker has inconsistent positions")
        })?;
        // Reuse the same strict CRS/domain/WKB checks as the JSON route.
        if !is_display_geometry(wkb, count) {
            return Err(AppError::internal(
                "geometry cannot be presented in map display domain",
            ));
        }
        if feature.feature_id.is_empty()
            || feature.feature_id.len() > 128
            || !feature
                .feature_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err(AppError::internal("invalid viewport feature identity"));
        }
        prefix.push((feature.feature_id.as_str(), wkb));
        positions += count;
    }

    let context = serde_json::to_string(context).map_err(|_| serialization_failed())?;
    // Under the feature and position limits the ordinary WKB prefix is small.
    // Check the actual IPC envelope, not an estimate. If the byte budget is
    // exceeded, reduce the stable prefix; never return an oversized response.
    let mut bytes = encode(&context, &prefix, limitation)?;
    if bytes.len() <= MAX_VIEWPORT_BYTES {
        return Ok(bytes);
    }
    while !prefix.is_empty() {
        prefix.truncate(prefix.len() / 2);
        bytes = encode(&context, &prefix, Some("byte_limit"))?;
        if bytes.len() <= MAX_VIEWPORT_BYTES {
            return Ok(bytes);
        }
    }
    Err(read_unavailable())
}

fn serialization_failed() -> AppError {
    AppError::internal("viewport Arrow IPC serialization failed")
}

fn encode(
    context: &str,
    prefix: &[(&str, &[u8])],
    limitation: Option<&str>,
) -> Result<Vec<u8>, AppError> {
    // GeoArrow standard WKB extension; coordinates are longitude, latitude.
    // The unchanged OVG context additionally carries the source and transform.
    let geometry_metadata = HashMap::from([
        ("ARROW:extension:name".into(), "geoarrow.wkb".into()),
        (
            "ARROW:extension:metadata".into(),
            r#"{"crs":"OGC:CRS84"}"#.into(),
        ),
    ]);
    let metadata = HashMap::from([
        ("ovg.viewport.version".into(), "1".into()),
        ("ovg.viewport.context".into(), context.to_owned()),
        (
            "ovg.viewport.complete".into(),
            limitation.is_none().to_string(),
        ),
        (
            "ovg.viewport.limitation".into(),
            serde_json::to_string(&limitation).map_err(|_| serialization_failed())?,
        ),
    ]);
    let schema = Arc::new(Schema::new_with_metadata(
        vec![
            Field::new("feature_id", DataType::Utf8, false),
            Field::new("geometry", DataType::Binary, false).with_metadata(geometry_metadata),
        ],
        metadata,
    ));
    let id_bytes: usize = prefix.iter().map(|(id, _)| id.len()).sum();
    let wkb_bytes: usize = prefix.iter().map(|(_, wkb)| wkb.len()).sum();
    let mut ids = StringBuilder::with_capacity(prefix.len(), id_bytes);
    let mut geometries = BinaryBuilder::with_capacity(prefix.len(), wkb_bytes);
    for (id, wkb) in prefix {
        ids.append_value(id);
        geometries.append_value(wkb);
    }
    let batch = RecordBatch::try_new(
        schema.clone(),
        vec![Arc::new(ids.finish()), Arc::new(geometries.finish())],
    )
    .map_err(|_| serialization_failed())?;
    // Data, two i32 offset columns, the context metadata and IPC framing.
    let mut bytes =
        Vec::with_capacity(id_bytes + wkb_bytes + 8 * prefix.len() + context.len() + 2048);
    {
        let mut writer = StreamWriter::try_new(&mut bytes, schema.as_ref())
            .map_err(|_| serialization_failed())?;
        writer.write(&batch).map_err(|_| serialization_failed())?;
        writer.finish().map_err(|_| serialization_failed())?;
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::build_viewport_json_bytes;
    use arrow_array::{BinaryArray, StringArray};
    use arrow_ipc::reader::StreamReader;
    use serde_json::json;
    use std::io::Cursor;

    fn point(id: &str, x: f64, y: f64) -> RenderRow {
        let mut wkb = vec![1, 1, 0, 0, 0];
        wkb.extend(x.to_le_bytes());
        wkb.extend(y.to_le_bytes());
        RenderRow {
            feature_id: id.into(),
            positions: 1,
            wkb: Some(wkb),
        }
    }

    fn context() -> Value {
        json!({"response_crs": ovg_core::crs::reference_coordinate_wire(4326),
               "content_revision":"fixture-content","schema_revision":"fixture-schema"})
    }

    #[test]
    fn round_trip_preserves_ids_wkb_context_and_partial_status() {
        let rows = [point("a", 105.5, 21.), point("b", 106., 22.)];
        let bytes = build_viewport_arrow(&context(), &rows, 1).unwrap();
        let mut reader = StreamReader::try_new(Cursor::new(bytes), None).unwrap();
        let schema = reader.schema();
        assert_eq!(schema.metadata()["ovg.viewport.version"], "1");
        assert_eq!(schema.metadata()["ovg.viewport.complete"], "false");
        assert_eq!(
            schema.metadata()["ovg.viewport.limitation"],
            "\"feature_limit\""
        );
        assert_eq!(
            serde_json::from_str::<Value>(&schema.metadata()["ovg.viewport.context"]).unwrap(),
            context()
        );
        assert_eq!(
            schema.field(1).metadata()["ARROW:extension:name"],
            "geoarrow.wkb"
        );
        let batch = reader.next().unwrap().unwrap();
        assert_eq!(batch.num_rows(), 1);
        assert_eq!(
            batch
                .column(0)
                .as_any()
                .downcast_ref::<StringArray>()
                .unwrap()
                .value(0),
            "a"
        );
        assert_eq!(
            batch
                .column(1)
                .as_any()
                .downcast_ref::<BinaryArray>()
                .unwrap()
                .value(0),
            rows[0].wkb.as_deref().unwrap()
        );
        assert!(reader.next().is_none());
    }

    #[test]
    fn empty_and_position_limit_have_explicit_completion() {
        let empty = build_viewport_arrow(&context(), &[], 10).unwrap();
        let mut reader = StreamReader::try_new(Cursor::new(empty), None).unwrap();
        assert_eq!(reader.schema().metadata()["ovg.viewport.complete"], "true");
        assert_eq!(
            reader.schema().metadata()["ovg.viewport.limitation"],
            "null"
        );
        assert_eq!(reader.next().unwrap().unwrap().num_rows(), 0);
        let rows = [
            point("a", 105., 20.),
            RenderRow {
                feature_id: "b".into(),
                positions: 20_000,
                wkb: None,
            },
        ];
        let bytes = build_viewport_arrow(&context(), &rows, 10).unwrap();
        let reader = StreamReader::try_new(Cursor::new(bytes), None).unwrap();
        assert_eq!(
            reader.schema().metadata()["ovg.viewport.limitation"],
            "\"position_limit\""
        );
    }

    #[test]
    fn rejects_bad_geometry_and_unstable_order() {
        assert!(build_viewport_arrow(&context(), &[point("a", 105., 86.)], 10).is_err());
        assert!(build_viewport_arrow(
            &context(),
            &[point("b", 105., 20.), point("a", 105., 20.)],
            10
        )
        .is_err());
        let mut bad = point("a", 105., 20.);
        bad.wkb.as_mut().unwrap().push(0);
        assert!(build_viewport_arrow(&context(), &[bad], 10).is_err());
    }

    #[test]
    fn binary_payload_smaller_for_same_dense_point_fixture() {
        let rows: Vec<_> = (0..1000)
            .map(|i| {
                point(
                    &format!("f{i:04}"),
                    105.123456 + f64::from(i) / 10000.,
                    20.654321,
                )
            })
            .collect();
        let ctx = context();
        let arrow = build_viewport_arrow(&ctx, &rows, 1000).unwrap();
        let json = build_viewport_json_bytes(&ctx, &rows, 1000).unwrap();
        assert!(arrow.len() <= MAX_VIEWPORT_BYTES);
        assert!(
            arrow.len() < json.len(),
            "Arrow {} vs JSON {}",
            arrow.len(),
            json.len()
        );
        eprintln!(
            "same 1000-point fixture: Arrow={} B, JSON={} B",
            arrow.len(),
            json.len()
        );
    }
}
