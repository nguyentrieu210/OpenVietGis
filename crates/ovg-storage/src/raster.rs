//! E09 raster catalog read path over canonical RLS-protected raster tables.

use ovg_core::timestamp::{SecondsFormat, Timestamp};
use ovg_core::AppError;
use serde_json::{Map, Value};
use sqlx::postgres::PgRow;
use sqlx::Row;
use uuid::Uuid;

use crate::catalog::ProjectRead;

fn db_error(error: sqlx::Error) -> AppError {
    tracing::error!(%error, "raster catalog database operation failed");
    AppError::internal("raster catalog database operation failed")
}

fn iso(value: Timestamp) -> String {
    value.to_rfc3339_opts(SecondsFormat::AutoSi, false)
}

fn wire(row: &PgRow) -> Result<Value, AppError> {
    let id = row.try_get::<Uuid, _>("id").map_err(db_error)?;
    let name = row.try_get::<String, _>("name").map_err(db_error)?;
    let metadata = row.try_get::<Value, _>("metadata").map_err(db_error)?;
    let byte_size = row.try_get::<i64, _>("byte_size").map_err(db_error)?;
    let created_at = row
        .try_get::<Timestamp, _>("created_at")
        .map_err(db_error)?;
    merge_wire(id, name, metadata, byte_size, created_at)
}

fn merge_wire(
    id: Uuid,
    name: String,
    metadata: Value,
    byte_size: i64,
    created_at: Timestamp,
) -> Result<Value, AppError> {
    let Value::Object(metadata) = metadata else {
        return Err(AppError::internal("raster metadata must be a JSON object"));
    };
    let mut out = Map::with_capacity(metadata.len() + 4);
    out.insert("id".to_owned(), Value::String(id.to_string()));
    out.insert("name".to_owned(), Value::String(name));
    // Match Python {id, name, **metadata, byte_size, created_at}: metadata may
    // replace id/name, while canonical byte_size/created_at always win.
    out.extend(metadata);
    out.insert("byte_size".to_owned(), Value::from(byte_size));
    out.insert("created_at".to_owned(), Value::String(iso(created_at)));
    Ok(Value::Object(out))
}

pub async fn list_layers(read: &mut ProjectRead<'_>) -> Result<Value, AppError> {
    let rows = sqlx::query(
        "SELECT id, name, metadata, byte_size, created_at
         FROM raster.layers
         WHERE organization_id = $1 AND project_id = $2
         ORDER BY created_at DESC, id",
    )
    .bind(read.organization_id())
    .bind(read.project_id())
    .fetch_all(&mut **read.transaction())
    .await
    .map_err(db_error)?;
    let items = rows.iter().map(wire).collect::<Result<Vec<_>, _>>()?;
    Ok(serde_json::json!({ "items": items }))
}

pub async fn tile(
    read: &mut ProjectRead<'_>,
    layer_id: Uuid,
    z: i32,
    x: i32,
    y: i32,
) -> Result<Option<Vec<u8>>, AppError> {
    sqlx::query_scalar::<_, Vec<u8>>(
        "SELECT png FROM raster.tiles
         WHERE organization_id=$1 AND project_id=$2
           AND layer_id=$3 AND z=$4 AND x=$5 AND y=$6",
    )
    .bind(read.organization_id())
    .bind(read.project_id())
    .bind(layer_id)
    .bind(z)
    .bind(x)
    .bind(y)
    .fetch_optional(&mut **read.transaction())
    .await
    .map_err(db_error)
}

// The bytea readers below see only layers that hold their COG; cloud-backed layers
// (`cog IS NULL`, migration 0080) are read through `cloud_source` instead.
pub async fn file_size(
    read: &mut ProjectRead<'_>,
    layer_id: Uuid,
) -> Result<Option<i64>, AppError> {
    sqlx::query_scalar::<_, i64>(
        "SELECT octet_length(cog)::bigint FROM raster.layers
         WHERE organization_id=$1 AND project_id=$2 AND id=$3 AND cog IS NOT NULL",
    )
    .bind(read.organization_id())
    .bind(read.project_id())
    .bind(layer_id)
    .fetch_optional(&mut **read.transaction())
    .await
    .map_err(db_error)
}

pub async fn file_slice(
    read: &mut ProjectRead<'_>,
    layer_id: Uuid,
    offset_one_based: i64,
    length: i64,
) -> Result<Option<Vec<u8>>, AppError> {
    sqlx::query_scalar::<_, Vec<u8>>(
        "SELECT substring(cog, $4::integer, $5::integer) FROM raster.layers
         WHERE organization_id=$1 AND project_id=$2 AND id=$3 AND cog IS NOT NULL",
    )
    .bind(read.organization_id())
    .bind(read.project_id())
    .bind(layer_id)
    .bind(offset_one_based)
    .bind(length)
    .fetch_optional(&mut **read.transaction())
    .await
    .map_err(db_error)
}

pub async fn file(read: &mut ProjectRead<'_>, layer_id: Uuid) -> Result<Option<Vec<u8>>, AppError> {
    sqlx::query_scalar::<_, Vec<u8>>(
        "SELECT cog FROM raster.layers
         WHERE organization_id=$1 AND project_id=$2 AND id=$3 AND cog IS NOT NULL",
    )
    .bind(read.organization_id())
    .bind(read.project_id())
    .bind(layer_id)
    .fetch_optional(&mut **read.transaction())
    .await
    .map_err(db_error)
}

/// Return the project quota inside the current authorized transaction.
pub async fn quota(read: &mut ProjectRead<'_>) -> Result<(i64, i64), AppError> {
    sqlx::query_as(
        "SELECT count(*)::bigint, COALESCE(sum(byte_size), 0)::bigint
         FROM raster.layers WHERE organization_id=$1 AND project_id=$2",
    )
    .bind(read.organization_id())
    .bind(read.project_id())
    .fetch_one(&mut **read.transaction())
    .await
    .map_err(db_error)
}

pub async fn metadata(
    read: &mut ProjectRead<'_>,
    id: Uuid,
) -> Result<Option<(String, Value)>, AppError> {
    sqlx::query_as(
        "SELECT name, metadata FROM raster.layers
         WHERE organization_id=$1 AND project_id=$2 AND id=$3",
    )
    .bind(read.organization_id())
    .bind(read.project_id())
    .bind(id)
    .fetch_optional(&mut **read.transaction())
    .await
    .map_err(db_error)
}

pub struct RasterTile {
    pub z: i32,
    pub x: i32,
    pub y: i32,
    pub png: Vec<u8>,
}

pub struct NewRaster {
    pub name: String,
    pub metadata: Value,
    pub cog: Vec<u8>,
    pub tiles: Vec<RasterTile>,
    pub actor_id: Uuid,
    pub actor_display: String,
}

/// Caller holds the unrestricted project write guard. Layer, tile pyramid and
/// audit event commit atomically; no unverified worker output is published.
pub async fn insert_layer(edit: &mut ProjectRead<'_>, input: NewRaster) -> Result<Value, AppError> {
    let id = Uuid::new_v4();
    let byte_size = i64::try_from(
        input.cog.len() + input.tiles.iter().map(|tile| tile.png.len()).sum::<usize>(),
    )
    .map_err(|_| AppError::internal("raster byte size overflow"))?;
    let row = sqlx::query(
        "INSERT INTO raster.layers(organization_id,project_id,id,name,metadata,cog,byte_size)
         VALUES($1,$2,$3,$4,$5,$6,$7)
         RETURNING id,name,metadata,byte_size,created_at",
    )
    .bind(edit.organization_id())
    .bind(edit.project_id())
    .bind(id)
    .bind(&input.name)
    .bind(&input.metadata)
    .bind(input.cog)
    .bind(byte_size)
    .fetch_one(&mut **edit.transaction())
    .await
    .map_err(db_error)?;
    let audit = serde_json::json!({
        "name": input.name,
        "method": input.metadata.get("method").cloned().unwrap_or(Value::Null),
        "tiles": input.tiles.len(),
        "byte_size": byte_size,
    });
    let actor = (input.actor_id, input.actor_display);
    finish_layer(edit, id, input.tiles, "raster.layer.create", audit, actor).await?;
    wire(&row)
}

/// A committed cloud object owned by the current actor in this project (ADR-010).
/// Its size and ETag are the version verified when the upload completed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommittedObject {
    pub upload_id: Uuid,
    pub filename: String,
    pub object_key: String,
    pub bytes: i64,
    pub etag: String,
}

/// The caller's own committed upload in this project, or `None` (also for other actors,
/// other projects, unfinished sessions and sessions without a verified ETag).
pub async fn committed_cloud_object(
    read: &mut ProjectRead<'_>,
    upload_id: Uuid,
) -> Result<Option<CommittedObject>, AppError> {
    let row: Option<(String, String, i64, String)> = sqlx::query_as(
        "SELECT filename, object_key, total_bytes, committed_etag
         FROM transfers.cloud_upload_sessions
         WHERE organization_id=$1 AND project_id=$2 AND id=$3
           AND actor_type=$4 AND actor_id=$5
           AND state='committed' AND committed_etag IS NOT NULL",
    )
    .bind(read.organization_id())
    .bind(read.project_id())
    .bind(upload_id)
    .bind(read.actor_type())
    .bind(read.actor_id())
    .fetch_optional(&mut **read.transaction())
    .await
    .map_err(db_error)?;
    Ok(
        row.map(|(filename, object_key, bytes, etag)| CommittedObject {
            upload_id,
            filename,
            object_key,
            bytes,
            etag,
        }),
    )
}

/// The layer already published from this upload in this project, if any.
pub async fn cloud_layer_for_upload(
    read: &mut ProjectRead<'_>,
    upload_id: Uuid,
) -> Result<Option<Value>, AppError> {
    let row = sqlx::query(
        "SELECT id, name, metadata, byte_size, created_at FROM raster.layers
         WHERE organization_id=$1 AND project_id=$2 AND source_upload_id=$3",
    )
    .bind(read.organization_id())
    .bind(read.project_id())
    .bind(upload_id)
    .fetch_optional(&mut **read.transaction())
    .await
    .map_err(db_error)?;
    row.as_ref().map(wire).transpose()
}

/// Where a cloud-backed layer's bytes live: object key, verified size and ETag.
/// `None` for layers that hold their COG (and for unknown layers).
pub async fn cloud_source(
    read: &mut ProjectRead<'_>,
    layer_id: Uuid,
) -> Result<Option<(String, i64, String)>, AppError> {
    sqlx::query_as(
        "SELECT s.object_key, l.source_object_bytes, l.source_object_etag
         FROM raster.layers l
         JOIN transfers.cloud_upload_sessions s
           ON s.organization_id=l.organization_id AND s.project_id=l.project_id
          AND s.id=l.source_upload_id
         WHERE l.organization_id=$1 AND l.project_id=$2 AND l.id=$3",
    )
    .bind(read.organization_id())
    .bind(read.project_id())
    .bind(layer_id)
    .fetch_optional(&mut **read.transaction())
    .await
    .map_err(db_error)
}

/// The pinned derived WebP archive of a cloud-backed layer (SPEC 103 FR-006, migration 0081):
/// its verified size and ETag, or `None`.
pub async fn derived_pmtiles(
    read: &mut ProjectRead<'_>,
    layer_id: Uuid,
) -> Result<Option<(i64, String)>, AppError> {
    sqlx::query_as(
        "SELECT derived_pmtiles_bytes, derived_pmtiles_etag FROM raster.layers
         WHERE organization_id=$1 AND project_id=$2 AND id=$3
           AND derived_pmtiles_etag IS NOT NULL",
    )
    .bind(read.organization_id())
    .bind(read.project_id())
    .bind(layer_id)
    .fetch_optional(&mut **read.transaction())
    .await
    .map_err(db_error)
}

/// Read the current layer and compare its archive pin in one scoped database snapshot.
/// This is a receipt lookup, not authority to mutate or delete a still-existing object.
/// No provider identifier or ETag is returned in the public layer representation.
pub async fn derived_pmtiles_receipt(
    read: &mut ProjectRead<'_>,
    layer_id: Uuid,
    (bytes, etag): (i64, &str),
) -> Result<Option<(Value, bool)>, AppError> {
    let row = sqlx::query(
        "SELECT id,name,metadata,byte_size,created_at,
                (derived_pmtiles_bytes=$4 AND derived_pmtiles_etag=$5) IS TRUE AS pin_matches
         FROM raster.layers
         WHERE organization_id=$1 AND project_id=$2 AND id=$3
           AND source_upload_id IS NOT NULL",
    )
    .bind(read.organization_id())
    .bind(read.project_id())
    .bind(layer_id)
    .bind(bytes)
    .bind(etag)
    .fetch_optional(&mut **read.transaction())
    .await
    .map_err(db_error)?;
    row.as_ref()
        .map(|row| Ok((wire(row)?, row.try_get("pin_matches").map_err(db_error)?)))
        .transpose()
}

/// Pin a stored derived archive to its cloud-backed layer once: size and ETag stay in
/// server-only columns, `webp` (format, zooms, tile count) joins the client metadata, the
/// bytes count towards the layer's size, and an audit event records it. `None` when the layer
/// is gone, not cloud-backed or already pinned.
pub async fn pin_derived_pmtiles(
    edit: &mut ProjectRead<'_>,
    layer_id: Uuid,
    (bytes, etag): (i64, &str),
    webp: Value,
    actor: (Uuid, String),
) -> Result<Option<Value>, AppError> {
    let row = sqlx::query(
        "UPDATE raster.layers
         SET derived_pmtiles_bytes=$4, derived_pmtiles_etag=$5, byte_size=byte_size+$4,
             metadata = metadata || jsonb_build_object('webp', $6::jsonb)
         WHERE organization_id=$1 AND project_id=$2 AND id=$3
           AND source_upload_id IS NOT NULL AND derived_pmtiles_etag IS NULL
         RETURNING id,name,metadata,byte_size,created_at",
    )
    .bind(edit.organization_id())
    .bind(edit.project_id())
    .bind(layer_id)
    .bind(bytes)
    .bind(etag)
    .bind(&webp)
    .fetch_optional(&mut **edit.transaction())
    .await
    .map_err(db_error)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let audit = serde_json::json!({"derived": "tiles.pmtiles", "bytes": bytes, "webp": webp});
    finish_layer(
        edit,
        layer_id,
        Vec::new(),
        "raster.layer.derive",
        audit,
        actor,
    )
    .await?;
    wire(&row).map(Some)
}

pub struct NewCloudRaster {
    pub name: String,
    pub metadata: Value,
    pub tiles: Vec<RasterTile>,
    pub object: CommittedObject,
    pub actor_id: Uuid,
    pub actor_display: String,
}

/// Publish a committed cloud object as a layer that references it (no COG bytes stored):
/// the pyramid rendered from that exact version, the reference and an audit event commit
/// atomically. Idempotent per upload: `(layer, false)` when it was already published.
pub async fn insert_cloud_layer(
    edit: &mut ProjectRead<'_>,
    input: NewCloudRaster,
) -> Result<(Value, bool), AppError> {
    let id = Uuid::new_v4();
    let byte_size = i64::try_from(input.tiles.iter().map(|tile| tile.png.len()).sum::<usize>())
        .map_err(|_| AppError::internal("raster byte size overflow"))?;
    let row = sqlx::query(
        "INSERT INTO raster.layers(organization_id,project_id,id,name,metadata,cog,byte_size,
                                   source_upload_id,source_object_bytes,source_object_etag)
         VALUES($1,$2,$3,$4,$5,NULL,$6,$7,$8,$9)
         ON CONFLICT (organization_id,project_id,source_upload_id)
           WHERE source_upload_id IS NOT NULL DO NOTHING
         RETURNING id,name,metadata,byte_size,created_at",
    )
    .bind(edit.organization_id())
    .bind(edit.project_id())
    .bind(id)
    .bind(&input.name)
    .bind(&input.metadata)
    .bind(byte_size)
    .bind(input.object.upload_id)
    .bind(input.object.bytes)
    .bind(&input.object.etag)
    .fetch_optional(&mut **edit.transaction())
    .await
    .map_err(db_error)?;
    let Some(row) = row else {
        let existing = cloud_layer_for_upload(edit, input.object.upload_id)
            .await?
            .ok_or_else(|| AppError::internal("published cloud layer vanished"))?;
        return Ok((existing, false));
    };
    let audit = serde_json::json!({
        "name": input.name,
        "method": input.metadata.get("method").cloned().unwrap_or(Value::Null),
        "tiles": input.tiles.len(),
        "byte_size": byte_size,
        "source_upload_id": input.object.upload_id,
        "source_object_bytes": input.object.bytes,
        "source_sha256": input.metadata.pointer("/source/sha256").cloned().unwrap_or(Value::Null),
    });
    let actor = (input.actor_id, input.actor_display);
    finish_layer(edit, id, input.tiles, "raster.layer.publish", audit, actor).await?;
    Ok((wire(&row)?, true))
}

async fn finish_layer(
    edit: &mut ProjectRead<'_>,
    id: Uuid,
    tiles: Vec<RasterTile>,
    action: &str,
    audit: Value,
    (actor_id, actor_display): (Uuid, String),
) -> Result<(), AppError> {
    let organization_id = edit.organization_id();
    let project_id = edit.project_id();
    for tile in tiles {
        sqlx::query(
            "INSERT INTO raster.tiles(organization_id,project_id,layer_id,z,x,y,png)
             VALUES($1,$2,$3,$4,$5,$6,$7)",
        )
        .bind(organization_id)
        .bind(project_id)
        .bind(id)
        .bind(tile.z)
        .bind(tile.x)
        .bind(tile.y)
        .bind(tile.png)
        .execute(&mut **edit.transaction())
        .await
        .map_err(db_error)?;
    }
    let display = edit.display_or(&actor_display).to_owned();
    sqlx::query(
        "INSERT INTO audit.audit_events (
            id,organization_id,actor_type,actor_id,actor_display_snapshot,
            action,resource_type,resource_id,outcome,metadata,created_at)
         VALUES ($1,$2,$8,$3,$4,$9,
                 'raster_layer',$5,'success',$6,$7)",
    )
    .bind(Uuid::new_v4())
    .bind(organization_id)
    .bind(actor_id)
    .bind(display)
    .bind(id)
    .bind(audit)
    .bind(Timestamp::now())
    .bind(edit.actor_type())
    .bind(action)
    .execute(&mut **edit.transaction())
    .await
    .map_err(db_error)?;
    Ok(())
}

pub async fn delete_layer(
    edit: &mut ProjectRead<'_>,
    actor_id: Uuid,
    actor_display: &str,
    layer_id: Uuid,
) -> Result<Option<String>, AppError> {
    let name = sqlx::query_scalar::<_, String>(
        "DELETE FROM raster.layers
         WHERE organization_id=$1 AND project_id=$2 AND id=$3
         RETURNING name",
    )
    .bind(edit.organization_id())
    .bind(edit.project_id())
    .bind(layer_id)
    .fetch_optional(&mut **edit.transaction())
    .await
    .map_err(db_error)?;
    let Some(name) = name else {
        return Ok(None);
    };
    let display = edit.display_or(actor_display).to_owned();
    sqlx::query(
        "INSERT INTO audit.audit_events (
            id,organization_id,actor_type,actor_id,actor_display_snapshot,
            action,resource_type,resource_id,outcome,metadata,created_at
         ) VALUES ($1,$2,$8,$3,$4,'raster.layer.delete',
                   'raster_layer',$5,'success',$6,$7)",
    )
    .bind(Uuid::new_v4())
    .bind(edit.organization_id())
    .bind(actor_id)
    .bind(display)
    .bind(layer_id)
    .bind(serde_json::json!({"name": name}))
    .bind(Timestamp::now())
    .bind(edit.actor_type())
    .execute(&mut **edit.transaction())
    .await
    .map_err(db_error)?;
    Ok(Some(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn metadata_merge_matches_python_dict_unpack_order() {
        let id = Uuid::new_v4();
        let created = Timestamp::parse_rfc3339("2026-11-26T03:04:05.123456+00:00").unwrap();
        let value = merge_wire(
            id,
            "DB name".to_owned(),
            json!({
                "id": "metadata-id",
                "name": "metadata-name",
                "byte_size": 7,
                "created_at": "metadata-created",
                "crs": 4326
            }),
            99,
            created,
        )
        .unwrap();
        assert_eq!(value["id"], "metadata-id");
        assert_eq!(value["name"], "metadata-name");
        assert_eq!(value["byte_size"], 99);
        assert_eq!(value["created_at"], "2026-11-26T03:04:05.123456+00:00");
        assert_eq!(value["crs"], 4326);
    }
}
