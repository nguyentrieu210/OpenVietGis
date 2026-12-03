//! SPEC 085 §07 region management. Regions add identity, lifecycle and work
//! assignment to a project; they are never a security boundary by themselves.
//! Access is granted only through `gis_access.rules` (an explicit, audited
//! authority action); a region-derived rule records the region and boundary
//! revision it came from, and a boundary change updates those rules and the
//! permission epoch in the same transaction.

use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;
use uuid::Uuid;

use super::{
    append_gis_audit, bump_project_permission_epoch, db_err, insert_rule_inner, RuleInput,
};
use crate::editing::EditError;
use crate::tenancy::TenantTx;

/// Caller identity for audit attribution.
pub struct Actor<'a> {
    pub id: Uuid,
    pub display: &'a str,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionInput {
    pub code: String,
    pub name: String,
    /// GeoJSON Polygon or MultiPolygon in EPSG:4326 (explicit CRS; no inference).
    pub boundary: Value,
    #[serde(default)]
    pub valid_from: Option<chrono::DateTime<chrono::Utc>>,
    #[serde(default)]
    pub valid_until: Option<chrono::DateTime<chrono::Utc>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionUpdate {
    /// Optimistic concurrency: the boundary revision the caller reviewed.
    pub expected_boundary_revision: i32,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub boundary: Option<Value>,
    /// Only "archived" (needs every grant revoked first) or, from archived, "active".
    #[serde(default)]
    pub status: Option<String>,
    /// Replace the validity window ends. Assignment and validity never grant access.
    #[serde(default)]
    pub valid_from: Option<chrono::DateTime<chrono::Utc>>,
    #[serde(default)]
    pub valid_until: Option<chrono::DateTime<chrono::Utc>>,
    /// Remove an end of the window (an absent value keeps it, so clearing needs a flag).
    #[serde(default)]
    pub clear_valid_from: bool,
    #[serde(default)]
    pub clear_valid_until: bool,
}

type Instant = chrono::DateTime<chrono::Utc>;

/// One end of a validity window after an update: keep, replace or clear, never both.
fn window_end(
    current: Option<Instant>,
    set: Option<Instant>,
    clear: bool,
) -> Result<Option<Instant>, EditError> {
    match (set, clear) {
        (Some(_), true) => Err(invalid("a window end cannot be both set and cleared")),
        (_, true) => Ok(None),
        (set, false) => Ok(set.or(current)),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssignmentInput {
    #[serde(default)]
    pub user_id: Option<Uuid>,
    #[serde(default)]
    pub group_id: Option<Uuid>,
    #[serde(default)]
    pub valid_from: Option<chrono::DateTime<chrono::Utc>>,
    #[serde(default)]
    pub valid_until: Option<chrono::DateTime<chrono::Utc>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionGrantInput {
    #[serde(default)]
    pub user_id: Option<Uuid>,
    #[serde(default)]
    pub group_id: Option<Uuid>,
    pub layer_id: Uuid,
    pub actions: Vec<String>,
}

fn invalid(msg: &'static str) -> EditError {
    EditError::detail(422, msg)
}

fn valid_text(value: &str, max: usize) -> bool {
    let t = value.trim();
    !t.is_empty() && t.chars().count() <= max && !t.chars().any(char::is_control)
}

/// Polygon/MultiPolygon GeoJSON with no CRS member (EPSG:4326 is the
/// documented contract; a `crs` override is rejected, never interpreted).
fn boundary_json(boundary: &Value) -> Result<String, EditError> {
    let ty = boundary.get("type").and_then(Value::as_str);
    if !matches!(ty, Some("Polygon" | "MultiPolygon"))
        || boundary.get("crs").is_some()
        || !boundary.get("coordinates").is_some_and(Value::is_array)
    {
        return Err(invalid(
            "region boundary must be a GeoJSON Polygon or MultiPolygon in EPSG:4326",
        ));
    }
    let text = serde_json::to_string(boundary).map_err(|_| invalid("invalid region boundary"))?;
    if text.len() > 2 * 1024 * 1024 {
        return Err(invalid("region boundary exceeds 2 MiB"));
    }
    Ok(text)
}

async fn check_boundary(t: &mut TenantTx, text: &str) -> Result<(), EditError> {
    let ok: Option<bool> = sqlx::query_scalar(
        "SELECT ST_IsValid(g) AND NOT ST_IsEmpty(g)
                AND ST_CoveredBy(g, ST_MakeEnvelope(-180, -90, 180, 90, 4326))
         FROM (SELECT ST_SetSRID(ST_GeomFromGeoJSON($1), 4326) AS g) v",
    )
    .bind(text)
    .fetch_optional(&mut **t.tx_mut())
    .await
    .map_err(|_| invalid("invalid region boundary"))?;
    if ok != Some(true) {
        return Err(invalid("invalid region boundary"));
    }
    Ok(())
}

pub async fn list(t: &mut TenantTx, org: Uuid, project: Uuid) -> Result<Value, EditError> {
    let rows = sqlx::query(
        "SELECT r.id, r.code, r.name, r.boundary_revision, r.status, r.valid_from, r.valid_until,
                CAST(ST_AsGeoJSON(r.boundary) AS jsonb) AS boundary,
                COALESCE((SELECT jsonb_agg(jsonb_build_object(
                    'id', a.id, 'user_id', a.user_id, 'group_id', a.group_id,
                    'valid_from', a.valid_from, 'valid_until', a.valid_until) ORDER BY a.created_at)
                  FROM gis_access.region_assignments a
                  WHERE a.organization_id=r.organization_id AND a.project_id=r.project_id
                    AND a.region_id=r.id AND a.revoked_at IS NULL), '[]'::jsonb) AS assignments,
                COALESCE((SELECT jsonb_agg(g.id ORDER BY g.created_at) FROM gis_access.rules g
                  WHERE g.organization_id=r.organization_id AND g.project_id=r.project_id
                    AND g.region_id=r.id AND g.revoked_at IS NULL), '[]'::jsonb) AS rule_ids
         FROM gis_access.regions r
         WHERE r.organization_id=$1 AND r.project_id=$2
         ORDER BY r.code LIMIT 1000",
    )
    .bind(org)
    .bind(project)
    .fetch_all(&mut **t.tx_mut())
    .await
    .map_err(db_err)?;
    let items: Vec<Value> = rows
        .iter()
        .map(|r| {
            Ok::<_, sqlx::Error>(json!({
                "id": r.try_get::<Uuid, _>("id")?,
                "code": r.try_get::<String, _>("code")?,
                "name": r.try_get::<String, _>("name")?,
                "crs_code": 4326,
                "boundary": r.try_get::<Value, _>("boundary")?,
                "boundary_revision": r.try_get::<i32, _>("boundary_revision")?,
                "status": r.try_get::<String, _>("status")?,
                "valid_from": r.try_get::<Option<chrono::DateTime<chrono::Utc>>, _>("valid_from")?,
                "valid_until": r.try_get::<Option<chrono::DateTime<chrono::Utc>>, _>("valid_until")?,
                "assignments": r.try_get::<Value, _>("assignments")?,
                "grant_rule_ids": r.try_get::<Value, _>("rule_ids")?,
            }))
        })
        .collect::<Result<_, _>>()
        .map_err(db_err)?;
    Ok(json!({ "items": items }))
}

pub async fn create(
    t: &mut TenantTx,
    org: Uuid,
    project: Uuid,
    actor: &Actor<'_>,
    input: &RegionInput,
) -> Result<Uuid, EditError> {
    if !valid_text(&input.code, 64) || !valid_text(&input.name, 160) {
        return Err(invalid("region code and name are required"));
    }
    if matches!((input.valid_from, input.valid_until), (Some(a), Some(b)) if b <= a) {
        return Err(invalid("region validity window is empty"));
    }
    let text = boundary_json(&input.boundary)?;
    check_boundary(t, &text).await?;
    let id = Uuid::new_v4();
    let inserted = sqlx::query(
        "INSERT INTO gis_access.regions(organization_id, project_id, id, code, name, boundary,
             valid_from, valid_until, created_by)
         VALUES ($1, $2, $3, $4, $5, ST_Multi(ST_SetSRID(ST_GeomFromGeoJSON($6), 4326)),
                 $7, $8, $9)
         ON CONFLICT (organization_id, project_id, code) DO NOTHING",
    )
    .bind(org)
    .bind(project)
    .bind(id)
    .bind(input.code.trim())
    .bind(input.name.trim())
    .bind(&text)
    .bind(input.valid_from)
    .bind(input.valid_until)
    .bind(actor.id)
    .execute(&mut **t.tx_mut())
    .await
    .map_err(db_err)?;
    if inserted.rows_affected() != 1 {
        return Err(EditError::detail(409, "region code already exists"));
    }
    append_gis_audit(
        t.tx_mut(),
        org,
        actor.id,
        actor.display,
        project,
        "region_created",
        id,
        json!({ "code": input.code.trim(), "boundary_revision": 1 }),
    )
    .await
    .map_err(db_err)?;
    Ok(id)
}

/// Rename, re-draw or archive a region. A boundary change increments the
/// revision and, atomically, moves every active region-derived rule to the
/// new boundary and bumps the permission epoch (offline packages revalidate).
pub async fn update(
    t: &mut TenantTx,
    org: Uuid,
    project: Uuid,
    region: Uuid,
    actor: &Actor<'_>,
    input: &RegionUpdate,
) -> Result<i32, EditError> {
    let current: Option<(i32, String, String)> = sqlx::query_as(
        "SELECT boundary_revision, status, name FROM gis_access.regions
         WHERE organization_id=$1 AND project_id=$2 AND id=$3 FOR UPDATE",
    )
    .bind(org)
    .bind(project)
    .bind(region)
    .fetch_optional(&mut **t.tx_mut())
    .await
    .map_err(db_err)?;
    let Some((revision, status, old_name)) = current else {
        return Err(EditError::detail(404, "region not found"));
    };
    type Window = (
        Option<chrono::DateTime<chrono::Utc>>,
        Option<chrono::DateTime<chrono::Utc>>,
    );
    let (valid_from, valid_until): Window = sqlx::query_as(
        "SELECT valid_from, valid_until FROM gis_access.regions
         WHERE organization_id=$1 AND project_id=$2 AND id=$3",
    )
    .bind(org)
    .bind(project)
    .bind(region)
    .fetch_one(&mut **t.tx_mut())
    .await
    .map_err(db_err)?;
    let window = (
        window_end(valid_from, input.valid_from, input.clear_valid_from)?,
        window_end(valid_until, input.valid_until, input.clear_valid_until)?,
    );
    if matches!(window, (Some(a), Some(b)) if b <= a) {
        return Err(invalid("region validity window is empty"));
    }
    if revision != input.expected_boundary_revision {
        return Err(EditError::detail(
            409,
            "region changed since review; reload it",
        ));
    }
    if let Some(name) = &input.name {
        if !valid_text(name, 160) {
            return Err(invalid("invalid region name"));
        }
    }
    let (archive, restore) = match input.status.as_deref() {
        None => (false, false),
        Some(s) if s == status => (false, false),
        Some("archived") => (true, false),
        Some("active") if status == "archived" => (false, true),
        Some(_) => return Err(invalid("a region can only be archived or restored")),
    };
    if restore && input.boundary.is_some() {
        return Err(EditError::detail(
            409,
            "restore the region first, then change its boundary",
        ));
    }
    let linked: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM gis_access.rules WHERE organization_id=$1 AND project_id=$2
           AND region_id=$3 AND revoked_at IS NULL",
    )
    .bind(org)
    .bind(project)
    .bind(region)
    .fetch_one(&mut **t.tx_mut())
    .await
    .map_err(db_err)?;
    if archive && linked > 0 {
        return Err(EditError::detail(
            409,
            "revoke the region's access grants before archiving it",
        ));
    }
    let boundary = input.boundary.as_ref().map(boundary_json).transpose()?;
    if let Some(text) = &boundary {
        if status == "archived" {
            return Err(EditError::detail(409, "archived region boundary is frozen"));
        }
        check_boundary(t, text).await?;
    }
    let new_revision = revision + i32::from(boundary.is_some());
    // Snapshot the row as it is before EVERY update (same transaction, row locked above).
    let change_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO gis_access.region_revisions(organization_id, project_id, region_id, change_id,
             boundary_revision, name, boundary, valid_from, valid_until, status, replaced_by)
         SELECT organization_id, project_id, id, $4, boundary_revision, name, boundary,
                valid_from, valid_until, status, $5
         FROM gis_access.regions WHERE organization_id=$1 AND project_id=$2 AND id=$3",
    )
    .bind(org)
    .bind(project)
    .bind(region)
    .bind(change_id)
    .bind(actor.id)
    .execute(&mut **t.tx_mut())
    .await
    .map_err(db_err)?;
    let new_name = input
        .name
        .as_deref()
        .map_or(old_name.clone(), |n| n.trim().to_owned());
    let new_status = if archive {
        "archived"
    } else if restore {
        "active"
    } else {
        status.as_str()
    };
    sqlx::query(
        "UPDATE gis_access.regions SET
           name = COALESCE($4, name),
           boundary = CASE WHEN $5::text IS NULL THEN boundary
                      ELSE ST_Multi(ST_SetSRID(ST_GeomFromGeoJSON($5), 4326)) END,
           boundary_revision = $6,
           status = CASE WHEN $7 THEN 'archived' WHEN $8 THEN 'active' ELSE status END,
           valid_from = $9, valid_until = $10,
           updated_at = now()
         WHERE organization_id=$1 AND project_id=$2 AND id=$3",
    )
    .bind(org)
    .bind(project)
    .bind(region)
    .bind(input.name.as_deref().map(str::trim))
    .bind(&boundary)
    .bind(new_revision)
    .bind(archive)
    .bind(restore)
    .bind(window.0)
    .bind(window.1)
    .execute(&mut **t.tx_mut())
    .await
    .map_err(db_err)?;
    let mut moved = 0u64;
    if boundary.is_some() && linked > 0 {
        moved = sqlx::query(
            "UPDATE gis_access.rules g SET region = r.boundary, region_revision = r.boundary_revision
             FROM gis_access.regions r
             WHERE g.organization_id=$1 AND g.project_id=$2 AND g.region_id=$3
               AND g.revoked_at IS NULL
               AND r.organization_id=g.organization_id AND r.project_id=g.project_id
               AND r.id=g.region_id",
        )
        .bind(org)
        .bind(project)
        .bind(region)
        .execute(&mut **t.tx_mut())
        .await
        .map_err(db_err)?
        .rows_affected();
        bump_project_permission_epoch(t.tx_mut(), org, project)
            .await
            .map_err(db_err)?;
    }
    append_gis_audit(
        t.tx_mut(),
        org,
        actor.id,
        actor.display,
        project,
        "region_updated",
        region,
        json!({
            "from_revision": revision, "boundary_revision": new_revision,
            "renamed": input.name.is_some(), "archived": archive, "restored": restore,
            "window_changed": input.valid_from.is_some() || input.valid_until.is_some()
                || input.clear_valid_from || input.clear_valid_until,
            "rules_moved": moved,
            // Old and new values; the replaced boundary itself is the history snapshot.
            "history_change_id": change_id,
            "name": {"from": old_name, "to": new_name},
            "status": {"from": status, "to": new_status},
            "valid_from": {"from": valid_from, "to": window.0},
            "valid_until": {"from": valid_until, "to": window.1},
        }),
    )
    .await
    .map_err(db_err)?;
    Ok(new_revision)
}

/// The caller's own active assignments (direct or through a group they belong to): no
/// boundary, no grants, no other assignees. Assignment is not authorization, so this only
/// tells an assignee what work is theirs and whether its window has run out.
pub async fn mine(
    t: &mut TenantTx,
    org: Uuid,
    project: Uuid,
    user: Uuid,
) -> Result<Value, EditError> {
    let rows = sqlx::query(
        "SELECT a.id AS assignment_id, r.id AS region_id, r.code, r.name,
                a.valid_from, a.valid_until,
                COALESCE(a.valid_until <= now() OR r.valid_until <= now(), false) AS expired
         FROM gis_access.region_assignments a
         JOIN gis_access.regions r
           ON r.organization_id=a.organization_id AND r.project_id=a.project_id
          AND r.id=a.region_id
         WHERE a.organization_id=$1 AND a.project_id=$2 AND a.revoked_at IS NULL
           AND r.status='active'
           AND (a.user_id=$3 OR a.group_id IN (
                SELECT group_id FROM gis_access.group_members
                WHERE organization_id=$1 AND project_id=$2 AND user_id=$3))
         ORDER BY r.code, a.created_at LIMIT 500",
    )
    .bind(org)
    .bind(project)
    .bind(user)
    .fetch_all(&mut **t.tx_mut())
    .await
    .map_err(db_err)?;
    let items: Vec<Value> = rows
        .iter()
        .map(|r| {
            Ok::<_, sqlx::Error>(json!({
                "id": r.try_get::<Uuid, _>("region_id")?,
                "assignment_id": r.try_get::<Uuid, _>("assignment_id")?,
                "code": r.try_get::<String, _>("code")?,
                "name": r.try_get::<String, _>("name")?,
                "valid_from": r.try_get::<Option<Instant>, _>("valid_from")?,
                "valid_until": r.try_get::<Option<Instant>, _>("valid_until")?,
                "expired": r.try_get::<bool, _>("expired")?,
            }))
        })
        .collect::<Result<_, _>>()
        .map_err(db_err)?;
    Ok(json!({ "items": items }))
}

/// Region history: the current state first, then the snapshot taken before each update,
/// newest first (several snapshots can share a boundary revision).
pub async fn history(
    t: &mut TenantTx,
    org: Uuid,
    project: Uuid,
    region: Uuid,
) -> Result<Value, EditError> {
    let current = sqlx::query(
        "SELECT name, boundary_revision, valid_from, valid_until, status, updated_at,
                CAST(ST_AsGeoJSON(boundary) AS jsonb) AS boundary
         FROM gis_access.regions WHERE organization_id=$1 AND project_id=$2 AND id=$3",
    )
    .bind(org)
    .bind(project)
    .bind(region)
    .fetch_optional(&mut **t.tx_mut())
    .await
    .map_err(db_err)?
    .ok_or_else(|| EditError::detail(404, "region not found"))?;
    let rows = sqlx::query(
        "SELECT name, boundary_revision, valid_from, valid_until, status, replaced_by, replaced_at,
                CAST(ST_AsGeoJSON(boundary) AS jsonb) AS boundary
         FROM gis_access.region_revisions
         WHERE organization_id=$1 AND project_id=$2 AND region_id=$3
         ORDER BY replaced_at DESC, change_id DESC LIMIT 200",
    )
    .bind(org)
    .bind(project)
    .bind(region)
    .fetch_all(&mut **t.tx_mut())
    .await
    .map_err(db_err)?;
    let mut items = vec![json!({
        "boundary_revision": current.try_get::<i32, _>("boundary_revision").map_err(db_err)?,
        "current": true,
        "status": current.try_get::<String, _>("status").map_err(db_err)?,
        "name": current.try_get::<String, _>("name").map_err(db_err)?,
        "boundary": current.try_get::<Value, _>("boundary").map_err(db_err)?,
        "valid_from": current.try_get::<Option<chrono::DateTime<chrono::Utc>>, _>("valid_from").map_err(db_err)?,
        "valid_until": current.try_get::<Option<chrono::DateTime<chrono::Utc>>, _>("valid_until").map_err(db_err)?,
        "replaced_by": Value::Null,
        "replaced_at": Value::Null,
    })];
    for r in &rows {
        items.push(json!({
            "boundary_revision": r.try_get::<i32, _>("boundary_revision").map_err(db_err)?,
            "current": false,
            "status": r.try_get::<String, _>("status").map_err(db_err)?,
            "name": r.try_get::<String, _>("name").map_err(db_err)?,
            "boundary": r.try_get::<Value, _>("boundary").map_err(db_err)?,
            "valid_from": r.try_get::<Option<chrono::DateTime<chrono::Utc>>, _>("valid_from").map_err(db_err)?,
            "valid_until": r.try_get::<Option<chrono::DateTime<chrono::Utc>>, _>("valid_until").map_err(db_err)?,
            "replaced_by": r.try_get::<Uuid, _>("replaced_by").map_err(db_err)?,
            "replaced_at": r.try_get::<chrono::DateTime<chrono::Utc>, _>("replaced_at").map_err(db_err)?,
        }));
    }
    Ok(json!({ "items": items }))
}

async fn active_region(
    t: &mut TenantTx,
    org: Uuid,
    project: Uuid,
    region: Uuid,
) -> Result<(), EditError> {
    let status: Option<String> = sqlx::query_scalar(
        "SELECT status FROM gis_access.regions
         WHERE organization_id=$1 AND project_id=$2 AND id=$3 FOR SHARE",
    )
    .bind(org)
    .bind(project)
    .bind(region)
    .fetch_optional(&mut **t.tx_mut())
    .await
    .map_err(db_err)?;
    match status.as_deref() {
        None => Err(EditError::detail(404, "region not found")),
        Some("active") => Ok(()),
        Some(_) => Err(EditError::detail(409, "region is archived")),
    }
}

/// Work assignment only: no ACL row is written and no access changes.
pub async fn assign(
    t: &mut TenantTx,
    org: Uuid,
    project: Uuid,
    region: Uuid,
    actor: &Actor<'_>,
    input: &AssignmentInput,
) -> Result<Uuid, EditError> {
    if input.user_id.is_some() == input.group_id.is_some() {
        return Err(invalid("assign exactly one user or group"));
    }
    if matches!((input.valid_from, input.valid_until), (Some(a), Some(b)) if b <= a) {
        return Err(invalid("assignment window is empty"));
    }
    active_region(t, org, project, region).await?;
    if let Some(user) = input.user_id {
        let member: Option<i32> = sqlx::query_scalar(
            "SELECT 1 FROM org.organization_memberships
             WHERE organization_id=$1 AND user_id=$2 AND status='active'",
        )
        .bind(org)
        .bind(user)
        .fetch_optional(&mut **t.tx_mut())
        .await
        .map_err(db_err)?;
        if member.is_none() {
            return Err(EditError::detail(404, "member not found"));
        }
    }
    if let Some(group) = input.group_id {
        let found: Option<i32> = sqlx::query_scalar(
            "SELECT 1 FROM gis_access.groups WHERE organization_id=$1 AND project_id=$2 AND id=$3",
        )
        .bind(org)
        .bind(project)
        .bind(group)
        .fetch_optional(&mut **t.tx_mut())
        .await
        .map_err(db_err)?;
        if found.is_none() {
            return Err(EditError::detail(404, "group not found"));
        }
    }
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO gis_access.region_assignments(organization_id, project_id, id, region_id,
             user_id, group_id, valid_from, valid_until, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(org)
    .bind(project)
    .bind(id)
    .bind(region)
    .bind(input.user_id)
    .bind(input.group_id)
    .bind(input.valid_from)
    .bind(input.valid_until)
    .bind(actor.id)
    .execute(&mut **t.tx_mut())
    .await
    .map_err(db_err)?;
    append_gis_audit(
        t.tx_mut(),
        org,
        actor.id,
        actor.display,
        project,
        "region_assigned",
        id,
        json!({ "region_id": region, "user_id": input.user_id, "group_id": input.group_id,
                "grants_access": false }),
    )
    .await
    .map_err(db_err)?;
    Ok(id)
}

pub async fn unassign(
    t: &mut TenantTx,
    org: Uuid,
    project: Uuid,
    region: Uuid,
    assignment: Uuid,
    actor: &Actor<'_>,
) -> Result<(), EditError> {
    let done = sqlx::query(
        "UPDATE gis_access.region_assignments SET revoked_at=now(), revoked_by=$5
         WHERE organization_id=$1 AND project_id=$2 AND region_id=$3 AND id=$4
           AND revoked_at IS NULL",
    )
    .bind(org)
    .bind(project)
    .bind(region)
    .bind(assignment)
    .bind(actor.id)
    .execute(&mut **t.tx_mut())
    .await
    .map_err(db_err)?;
    if done.rows_affected() != 1 {
        return Err(EditError::detail(404, "assignment not found"));
    }
    append_gis_audit(
        t.tx_mut(),
        org,
        actor.id,
        actor.display,
        project,
        "region_unassigned",
        assignment,
        json!({ "region_id": region }),
    )
    .await
    .map_err(db_err)?;
    Ok(())
}

/// Explicit authority action: an ordinary `gis_access.rules` grant whose
/// spatial condition is the region boundary (canonical ST_CoveredBy
/// predicate), linked to the region revision. Same validation, member
/// restriction and audit as any rule; bumps the permission epoch.
pub async fn grant(
    t: &mut TenantTx,
    org: Uuid,
    project: Uuid,
    region: Uuid,
    actor: &Actor<'_>,
    input: &RegionGrantInput,
) -> Result<Uuid, EditError> {
    if input.user_id.is_some() == input.group_id.is_some() {
        return Err(invalid("grant exactly one user or group"));
    }
    active_region(t, org, project, region).await?;
    let (boundary, revision): (Value, i32) = sqlx::query_as(
        "SELECT CAST(ST_AsGeoJSON(boundary) AS jsonb), boundary_revision FROM gis_access.regions
         WHERE organization_id=$1 AND project_id=$2 AND id=$3",
    )
    .bind(org)
    .bind(project)
    .bind(region)
    .fetch_one(&mut **t.tx_mut())
    .await
    .map_err(db_err)?;
    let rule = RuleInput {
        user_id: input.user_id,
        group_id: input.group_id,
        layer_id: input.layer_id,
        actions: input.actions.clone(),
        feature_ids: None,
        attribute_filter: None,
        region: Some(boundary),
    };
    let (rule_id, _) = insert_rule_inner(
        t.tx_mut(),
        org,
        project,
        actor.id,
        actor.display,
        &rule,
        false,
    )
    .await?;
    sqlx::query(
        "UPDATE gis_access.rules SET region_id=$4, region_revision=$5
         WHERE organization_id=$1 AND project_id=$2 AND id=$3",
    )
    .bind(org)
    .bind(project)
    .bind(rule_id)
    .bind(region)
    .bind(revision)
    .execute(&mut **t.tx_mut())
    .await
    .map_err(db_err)?;
    bump_project_permission_epoch(t.tx_mut(), org, project)
        .await
        .map_err(db_err)?;
    Ok(rule_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boundary_contract_is_explicit_polygonal_4326() {
        let square =
            json!({"type":"Polygon","coordinates":[[[105,20],[106,20],[106,21],[105,20]]]});
        assert!(boundary_json(&square).is_ok());
        let multi = json!({"type":"MultiPolygon","coordinates":[]});
        assert!(boundary_json(&multi).is_ok());
        for bad in [
            json!({"type":"Point","coordinates":[105,20]}),
            json!({"type":"Polygon"}),
            json!({"type":"Polygon","coordinates":[],"crs":{"type":"name"}}),
            json!("Polygon"),
        ] {
            assert!(boundary_json(&bad).is_err(), "{bad}");
        }
        assert!(valid_text(" Phường 1 ", 160));
        assert!(!valid_text("   ", 160));
        assert!(!valid_text("a\u{0}", 160));
        assert!(!valid_text(&"x".repeat(65), 64));
    }

    #[test]
    fn boundary_json_keeps_holes_and_parts_exactly_and_bounds_size() {
        let holed = json!({"type":"Polygon","coordinates":[
            [[0,0],[10,0],[10,10],[0,10],[0,0]], [[2,2],[2,4],[4,4],[4,2],[2,2]]]});
        let text = boundary_json(&holed).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&text).unwrap(),
            holed,
            "serialised unchanged"
        );
        let multi = json!({"type":"MultiPolygon","coordinates":[
            [[[0,0],[1,0],[1,1],[0,0]]], [[[5,5],[6,5],[6,6],[5,5]]]]});
        assert!(boundary_json(&multi).is_ok());
        // Case matters, coordinates must be an array, and any CRS member is refused.
        for bad in [
            json!({"type":"polygon","coordinates":[]}),
            json!({"type":"Polygon","coordinates":"x"}),
            json!({"type":"MultiPolygon","coordinates":[],"crs":null}),
            json!(null),
        ] {
            assert!(boundary_json(&bad).is_err(), "{bad}");
        }
        // More than 2 MiB of coordinates is refused before any database work.
        let ring: Vec<Value> = (0..300_000)
            .map(|_| json!([105.1234567, 20.1234567]))
            .collect();
        let huge = json!({"type":"Polygon","coordinates":[ring]});
        assert!(boundary_json(&huge).is_err());
    }

    #[test]
    fn window_end_keeps_replaces_and_clears() {
        let a = chrono::DateTime::from_timestamp(1_700_000_000, 0);
        let b = chrono::DateTime::from_timestamp(1_800_000_000, 0);
        assert_eq!(window_end(a, None, false).unwrap(), a, "absent keeps");
        assert_eq!(window_end(a, b, false).unwrap(), b, "value replaces");
        assert_eq!(window_end(a, None, true).unwrap(), None, "flag clears");
        assert_eq!(window_end(None, None, true).unwrap(), None);
        assert!(
            window_end(a, b, true).is_err(),
            "set and clear together is ambiguous"
        );
        let update: RegionUpdate =
            serde_json::from_str(r#"{"expected_boundary_revision":1,"clear_valid_until":true}"#)
                .unwrap();
        assert!(update.clear_valid_until && !update.clear_valid_from);
    }
}
