//! SPEC 085 §04A project publish (staged), clone and lineage. UNVERIFIED.
//!
//! Publish is a staged lifecycle: the project row is created `staged`, which every
//! normal read and write path treats as absent; only the publisher's open
//! publication may stage layers and features into it (see
//! [`require_staged_publisher`]). Commit verifies the staged inventory against the
//! manifest and flips the project to `active` in one transaction, so a crash,
//! lost ACK or timeout can never leave something that looks published.
//! Clone is one atomic transaction. Lineage rows are immutable provenance and never
//! grant access to the origin.
use super::*;
use ovg_core::timestamp::Duration;
use serde::Deserialize;
use sqlx::postgres::PgRow;
use std::collections::{BTreeMap, BTreeSet};

pub const STAGED: &str = "staged";
const PUBLICATION_TTL_HOURS: i64 = 24;
const MAX_OPEN_PUBLICATIONS: i64 = 5;
const MAX_LAYERS: usize = 200;
const MAX_PUBLISH_FEATURES: i64 = 10_000_000;
/// shortcut: the clone copies rows through a temp table in one transaction, so it is
/// bounded; raise only together with a chunked copy.
pub const CLONE_MAX_FEATURES: i64 = 250_000;
const CLONE_MAX_SOURCES: i64 = 500;
const CLONE_MAX_LAYERS: i64 = 2_000;
/// Admission limits, enforced inside the transaction after the lock is held.
/// shortcut: counts come from existing rows (publications, lineage) so no table is added;
/// move to a token bucket if limits must differ per plan.
const MAX_ORG_OPEN_PUBLICATIONS: i64 = 20;
const MAX_CLONES_PER_MINUTE: i64 = 3;
/// Transaction-local timeouts. A waiter that cannot get a lock fails fast and retryably
/// instead of queueing behind a long publish or clone.
const LOCK_TIMEOUT_MS: u32 = 5_000;
const SHORT_STATEMENT_TIMEOUT_MS: u32 = 30_000;
const LONG_STATEMENT_TIMEOUT_MS: u32 = 120_000;
static CLONE_KINDS: [&str; 3] = ["manual", "reference_fixture", "derived_processing"];
static NOT_COPIED: [&str; 6] = [
    "history",
    "access_rules",
    "map_configuration",
    "imported_file_sources",
    "rasters",
    "attachments",
];
const PUBLICATION_COLUMNS: &str = "id, project_id, operation_id, requested_by, origin_ref, \
     manifest, manifest_sha256, status, layer_map, expires_at, created_at, committed_at, aborted_at";

fn invalid(code: &'static str, message: &str) -> AppError {
    AppError::validation(code, message.to_owned())
}

/// A manifest stored before `stored_crs` existed: refused clearly at commit rather than as an
/// internal error. Such a publication only has to be aborted and staged again.
fn manifest_lacks_crs(manifest: &Value) -> bool {
    manifest
        .get("layers")
        .and_then(Value::as_array)
        .is_some_and(|layers| layers.iter().any(|layer| layer.get("stored_crs").is_none()))
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_token(value: &str, max: usize) -> bool {
    (1..=max).contains(&value.chars().count())
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':'))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestLayer {
    pub local_layer_id: String,
    pub name: String,
    pub feature_count: i64,
    /// CRS the layer's coordinates are stored in; commit refuses a staged source that differs.
    pub stored_crs: i32,
    /// SHA-256 (lower hex) of the byte-sorted feature IDs joined by `\n`.
    pub ids_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublishManifest {
    pub layers: Vec<ManifestLayer>,
    /// Non-empty is refused: asset transfer is not part of this lifecycle yet.
    #[serde(default)]
    pub assets: Vec<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublishInput {
    pub operation_id: Uuid,
    #[serde(default)]
    pub workspace_id: Option<Uuid>,
    pub name: String,
    pub slug: String,
    /// Opaque identity of the local project (never a credential or a filesystem path).
    pub origin_ref: String,
    #[serde(default)]
    pub origin_revision: Option<String>,
    pub manifest: PublishManifest,
}

impl PublishInput {
    /// Trust-boundary validation; the handler has already cleaned `name` and `slug`.
    pub fn validate(&self) -> Result<(), AppError> {
        if !self.manifest.assets.is_empty() {
            return Err(invalid(
                "PUBLISH_ASSETS_UNSUPPORTED",
                "assets cannot be published yet; the local project is unchanged",
            ));
        }
        let origin = self.origin_ref.as_str();
        if !(1..=200).contains(&origin.chars().count()) || origin.chars().any(char::is_control) {
            return Err(invalid("INVALID_ORIGIN_REF", "invalid origin_ref"));
        }
        if self
            .origin_revision
            .as_deref()
            .is_some_and(|revision| !is_token(revision, 64))
        {
            return Err(invalid(
                "INVALID_ORIGIN_REVISION",
                "invalid origin_revision",
            ));
        }
        let layers = &self.manifest.layers;
        if layers.is_empty() || layers.len() > MAX_LAYERS {
            return Err(invalid("INVALID_MANIFEST", "manifest needs 1..=200 layers"));
        }
        let mut seen = BTreeSet::new();
        for layer in layers {
            let name = layer.name.trim();
            if !is_token(&layer.local_layer_id, 128)
                || !seen.insert(layer.local_layer_id.as_str())
                || name.is_empty()
                || name.chars().count() > 200
                || !(0..=MAX_PUBLISH_FEATURES).contains(&layer.feature_count)
                || layer.stored_crs <= 0
                || !is_sha256(&layer.ids_sha256)
            {
                return Err(invalid("INVALID_MANIFEST", "invalid manifest layer"));
            }
        }
        if layers.iter().map(|layer| layer.feature_count).sum::<i64>() > MAX_PUBLISH_FEATURES {
            return Err(invalid(
                "INVALID_MANIFEST",
                "manifest exceeds the publish feature limit",
            ));
        }
        Ok(())
    }

    /// Operation-independent digest: a retry must repeat exactly the same request.
    fn fingerprint(&self) -> Result<String, AppError> {
        let mut value = serde_json::to_value(self)
            .map_err(|error| AppError::internal(format!("publication fingerprint: {error}")))?;
        if let Value::Object(map) = &mut value {
            map.remove("operation_id");
        }
        Ok(crate::editing::domain::sha256_py_json(&value))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayerBinding {
    pub local_layer_id: String,
    pub layer_id: Uuid,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CloneInput {
    pub operation_id: Uuid,
    /// `clone` is an independent copy; `fork` is the same copy recorded as a linked fork of
    /// its origin. Neither changes access: a scoped (GIS-restricted) member is refused for both.
    #[serde(default)]
    pub relation: CloneRelation,
    #[serde(default)]
    pub workspace_id: Option<Uuid>,
    pub name: String,
    pub slug: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CloneRelation {
    #[default]
    Clone,
    Fork,
}

impl CloneRelation {
    fn as_str(self) -> &'static str {
        match self {
            Self::Clone => "clone",
            Self::Fork => "fork",
        }
    }
}

fn publication_wire(row: &PgRow) -> Result<Value, AppError> {
    let text = |key: &str| row.try_get::<String, _>(key).map_err(db_error);
    let stamp = |key: &str| {
        row.try_get::<Option<Timestamp>, _>(key)
            .map(|value| value.map(python_timestamp))
            .map_err(db_error)
    };
    Ok(json!({
        "id": row.try_get::<Uuid, _>("id").map_err(db_error)?,
        "project_id": row.try_get::<Uuid, _>("project_id").map_err(db_error)?,
        "operation_id": row.try_get::<Uuid, _>("operation_id").map_err(db_error)?,
        "origin_ref": text("origin_ref")?,
        "status": text("status")?,
        "manifest": row.try_get::<Value, _>("manifest").map_err(db_error)?,
        "layer_map": row.try_get::<Option<Value>, _>("layer_map").map_err(db_error)?,
        "expires_at": stamp("expires_at")?,
        "created_at": stamp("created_at")?,
        "committed_at": stamp("committed_at")?,
        "aborted_at": stamp("aborted_at")?,
    }))
}

fn binding_pairs(layer_map: Option<&Value>) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = layer_map
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    Some((
                        item.get("local_layer_id")?.as_str()?.to_owned(),
                        item.get("layer_id")?.as_str()?.to_owned(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    pairs.sort();
    pairs
}

/// Only the publisher of an open, unexpired publication may touch a staged
/// project through the catalog and editing paths; everyone else sees no project.
pub async fn require_staged_publisher(
    conn: &mut sqlx::PgConnection,
    organization_id: Uuid,
    project_id: Uuid,
    actor_id: Uuid,
) -> Result<(), AppError> {
    let open: bool = sqlx::query_scalar(
        "SELECT EXISTS (
             SELECT 1 FROM workspace.project_publications
             WHERE organization_id = $1 AND project_id = $2 AND requested_by = $3
               AND status = 'staged' AND expires_at > clock_timestamp()
         )",
    )
    .bind(organization_id)
    .bind(project_id)
    .bind(actor_id)
    .fetch_one(conn)
    .await
    .map_err(db_error)?;
    if open {
        Ok(())
    } else {
        Err(AppError::not_found("project not found"))
    }
}

/// The partial unique slug index is the backstop for two requests racing for one slug.
fn slug_conflict(error: sqlx::Error) -> AppError {
    if error.as_database_error().and_then(|e| e.code()).as_deref() == Some("23505") {
        AppError::conflict(
            "PROJECT_SLUG_EXISTS",
            "a project with this slug already exists",
        )
    } else {
        db_error(error)
    }
}

impl TenantTx {
    /// Transaction-local lock and statement timeouts; call before the first lock.
    async fn limit_waits(&mut self, statement_ms: u32) -> Result<(), AppError> {
        sqlx::query(
            "SELECT set_config('lock_timeout', $1, true), set_config('statement_timeout', $2, true)",
        )
        .bind(format!("{LOCK_TIMEOUT_MS}ms"))
        .bind(format!("{statement_ms}ms"))
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        Ok(())
    }

    /// Share-lock the organization row to the end of the transaction and require it active.
    /// A suspension or erasure (any update of the row) then waits behind this long copy or
    /// fails its own lock_timeout, and one that already committed is seen here, so a project
    /// can never be created in an organization that was suspended while the copy ran.
    /// Shared, so concurrent clones and publications do not block each other.
    async fn hold_organization_active(&mut self, organization_id: Uuid) -> Result<(), AppError> {
        let status: Option<String> =
            sqlx::query_scalar("SELECT status FROM org.organizations WHERE id = $1 FOR SHARE")
                .bind(organization_id)
                .fetch_optional(&mut *self.tx)
                .await
                .map_err(db_error)?;
        match status.as_deref() {
            Some("active") => Ok(()),
            Some(_) => Err(AppError::forbidden("organization is not active")),
            None => Err(AppError::not_found("organization not found")),
        }
    }

    /// Advisory lock on a stable key (org plus project, publication or operation), held to
    /// the end of the transaction. Unlike a row lock on the organization it blocks only
    /// requests for the same key, and `lock_timeout` turns contention into a retryable error.
    async fn advisory(&mut self, key: &str) -> Result<(), AppError> {
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(key)
            .execute(&mut *self.tx)
            .await
            .map_err(db_error)?;
        Ok(())
    }

    async fn bind_project(&mut self, project_id: Uuid) -> Result<(), AppError> {
        sqlx::query("SELECT set_config('openvietgis.project_id', $1, true)")
            .bind(project_id.to_string())
            .execute(&mut *self.tx)
            .await
            .map_err(db_error)?;
        Ok(())
    }

    async fn slug_taken(&mut self, organization_id: Uuid, slug: &str) -> Result<bool, AppError> {
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM workspace.projects
                            WHERE organization_id = $1 AND slug = $2 AND status <> 'staged')",
        )
        .bind(organization_id)
        .bind(slug)
        .fetch_one(&mut *self.tx)
        .await
        .map_err(db_error)
    }

    /// Workspace and permission checks shared with project creation.
    async fn authorize_new_project(
        &mut self,
        organization_id: Uuid,
        workspace_id: Option<Uuid>,
    ) -> Result<(), AppError> {
        let workspace = match workspace_id {
            Some(id) => Some(
                self.workspace(organization_id, id)
                    .await?
                    .ok_or_else(|| AppError::not_found("workspace not found"))?,
            ),
            None => None,
        };
        self.require(organization_id, workspace_id, None, PROJECT_MANAGE)
            .await?;
        if workspace.is_some_and(|workspace| workspace.status == "deleted") {
            return Err(AppError::bad_request(
                "deleted workspace cannot receive projects",
            ));
        }
        Ok(())
    }

    async fn project_is_gis_scoped(
        &mut self,
        organization_id: Uuid,
        project_id: Uuid,
    ) -> Result<bool, AppError> {
        sqlx::query_scalar("SELECT gis_access.scoped($1, $2)")
            .bind(organization_id)
            .bind(project_id)
            .fetch_one(&mut *self.tx)
            .await
            .map_err(db_error)
    }

    async fn insert_project(
        &mut self,
        organization_id: Uuid,
        workspace_id: Option<Uuid>,
        name: &str,
        slug: &str,
        status: &'static str,
    ) -> Result<Uuid, AppError> {
        let id = Uuid::new_v4();
        let now = Timestamp::now();
        sqlx::query(
            "INSERT INTO workspace.projects (
                 id, organization_id, workspace_id, name, slug, status, created_by_actor_type,
                 created_by_actor_id, created_at, updated_at, archived_at, deleted_at
             ) VALUES ($1, $2, $3, $4, $5, $6, 'human', $7, $8, $8, NULL, NULL)",
        )
        .bind(id)
        .bind(organization_id)
        .bind(workspace_id)
        .bind(name)
        .bind(slug)
        .bind(status)
        .bind(self.actor_id)
        .bind(now)
        .execute(&mut *self.tx)
        .await
        .map_err(slug_conflict)?;
        Ok(id)
    }

    async fn lock_publication(
        &mut self,
        organization_id: Uuid,
        publication_id: Uuid,
    ) -> Result<PgRow, AppError> {
        sqlx::query(&format!(
            "SELECT {PUBLICATION_COLUMNS} FROM workspace.project_publications
             WHERE organization_id = $1 AND id = $2 AND requested_by = $3 FOR UPDATE"
        ))
        .bind(organization_id)
        .bind(publication_id)
        .bind(self.actor_id)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_error)?
        .ok_or_else(|| AppError::not_found("publication not found"))
    }

    async fn publication_row(
        &mut self,
        organization_id: Uuid,
        publication_id: Uuid,
    ) -> Result<PgRow, AppError> {
        sqlx::query(&format!(
            "SELECT {PUBLICATION_COLUMNS} FROM workspace.project_publications
             WHERE organization_id = $1 AND id = $2"
        ))
        .bind(organization_id)
        .bind(publication_id)
        .fetch_one(&mut *self.tx)
        .await
        .map_err(db_error)
    }

    /// Stage a publication: reserve the project (hidden, `staged`) and record the
    /// manifest. A retry with the same operation ID returns the same publication;
    /// reusing the ID for a different request is refused. The bool is "created".
    pub async fn stage_publication(
        &mut self,
        organization_id: Uuid,
        input: &PublishInput,
    ) -> Result<(Value, bool), AppError> {
        input.validate()?;
        let fingerprint = input.fingerprint()?;
        self.limit_waits(SHORT_STATEMENT_TIMEOUT_MS).await?;
        self.member(organization_id, false, false).await?;
        self.advisory(&format!(
            "publish-op:{organization_id}:{}:{}",
            self.actor_id, input.operation_id
        ))
        .await?;
        // Authority first: a replay must not outlive a revoked membership or permission.
        self.authorize_new_project(organization_id, input.workspace_id)
            .await?;
        let replay = sqlx::query(&format!(
            "SELECT {PUBLICATION_COLUMNS} FROM workspace.project_publications
             WHERE organization_id = $1 AND requested_by = $2 AND operation_id = $3 FOR UPDATE"
        ))
        .bind(organization_id)
        .bind(self.actor_id)
        .bind(input.operation_id)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_error)?;
        if let Some(row) = replay {
            let stored: String = row.try_get("manifest_sha256").map_err(db_error)?;
            if stored != fingerprint {
                return Err(AppError::conflict(
                    "OPERATION_ID_REUSED",
                    "operation id was already used for a different publication",
                ));
            }
            return Ok((publication_wire(&row)?, false));
        }
        // The only exclusive organization lock, and only for this brief transaction: it
        // serializes the admission counts and the slug check below, which must be exact.
        self.member(organization_id, true, false).await?;
        self.abort_expired(organization_id).await?;
        let (mine, org_open): (i64, i64) = sqlx::query_as(
            "SELECT count(*) FILTER (WHERE requested_by = $2), count(*)
             FROM workspace.project_publications
             WHERE organization_id = $1 AND status = 'staged' AND expires_at > clock_timestamp()",
        )
        .bind(organization_id)
        .bind(self.actor_id)
        .fetch_one(&mut *self.tx)
        .await
        .map_err(db_error)?;
        if mine >= MAX_OPEN_PUBLICATIONS || org_open >= MAX_ORG_OPEN_PUBLICATIONS {
            return Err(AppError::conflict(
                "TOO_MANY_OPEN_PUBLICATIONS",
                "commit or abort an open publication first",
            ));
        }
        if self.slug_taken(organization_id, &input.slug).await? {
            return Err(AppError::conflict(
                "PROJECT_SLUG_EXISTS",
                "a project with this slug already exists",
            ));
        }
        let project_id = self
            .insert_project(
                organization_id,
                input.workspace_id,
                &input.name,
                &input.slug,
                STAGED,
            )
            .await?;
        let publication_id = Uuid::new_v4();
        let now = Timestamp::now();
        let mut manifest = serde_json::to_value(&input.manifest)
            .map_err(|error| AppError::internal(format!("publication manifest: {error}")))?;
        // Kept beside the layers so commit can copy it into lineage.
        if let (Some(revision), Value::Object(map)) = (&input.origin_revision, &mut manifest) {
            map.insert("origin_revision".to_owned(), json!(revision));
        }
        sqlx::query(
            "INSERT INTO workspace.project_publications (
                 organization_id, id, project_id, operation_id, requested_by, origin_ref,
                 manifest, manifest_sha256, status, expires_at, created_at, updated_at
             ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'staged', $9, $10, $10)",
        )
        .bind(organization_id)
        .bind(publication_id)
        .bind(project_id)
        .bind(input.operation_id)
        .bind(self.actor_id)
        .bind(&input.origin_ref)
        .bind(manifest)
        .bind(&fingerprint)
        .bind(now + Duration::hours(PUBLICATION_TTL_HOURS))
        .bind(now)
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        self.audit(
            organization_id,
            "project.publish.stage",
            "project",
            Some(project_id),
            "success",
            json!({
                "publication_id": publication_id,
                "operation_id": input.operation_id,
                "layers": input.manifest.layers.len(),
            }),
        )
        .await?;
        let row = self
            .publication_row(organization_id, publication_id)
            .await?;
        Ok((publication_wire(&row)?, true))
    }

    /// The caller's own publications, newest first (recovery after a crash or lost ACK).
    pub async fn list_publications(
        &mut self,
        organization_id: Uuid,
        status: Option<&str>,
    ) -> Result<Vec<Value>, AppError> {
        self.member(organization_id, false, false).await?;
        let rows = sqlx::query(&format!(
            "SELECT {PUBLICATION_COLUMNS} FROM workspace.project_publications
             WHERE organization_id = $1 AND requested_by = $2
               AND ($3::text IS NULL OR status = $3)
             ORDER BY created_at DESC, id LIMIT 100"
        ))
        .bind(organization_id)
        .bind(self.actor_id)
        .bind(status)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_error)?;
        rows.iter().map(publication_wire).collect()
    }

    pub async fn get_publication(
        &mut self,
        organization_id: Uuid,
        publication_id: Uuid,
    ) -> Result<Value, AppError> {
        self.member(organization_id, false, false).await?;
        let row = sqlx::query(&format!(
            "SELECT {PUBLICATION_COLUMNS} FROM workspace.project_publications
             WHERE organization_id = $1 AND id = $2 AND requested_by = $3"
        ))
        .bind(organization_id)
        .bind(publication_id)
        .bind(self.actor_id)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_error)?
        .ok_or_else(|| AppError::not_found("publication not found"))?;
        publication_wire(&row)
    }

    /// Verify the staged inventory against the manifest and publish atomically.
    /// Committing an already committed publication with the same bindings is a replay.
    pub async fn commit_publication(
        &mut self,
        organization_id: Uuid,
        publication_id: Uuid,
        mut bindings: Vec<LayerBinding>,
    ) -> Result<(Value, bool), AppError> {
        self.limit_waits(LONG_STATEMENT_TIMEOUT_MS).await?;
        self.member(organization_id, false, false).await?;
        self.hold_organization_active(organization_id).await?;
        bindings.sort_by(|a, b| a.local_layer_id.cmp(&b.local_layer_id));
        // Serializes this publication only; every bound below is checked after this lock.
        self.advisory(&format!("publication:{organization_id}:{publication_id}"))
            .await?;
        let row = self
            .lock_publication(organization_id, publication_id)
            .await?;
        let status: String = row.try_get("status").map_err(db_error)?;
        let project_id: Uuid = row.try_get("project_id").map_err(db_error)?;
        // Authority is checked on every path, a replay included, before anything recorded
        // is returned: a revoked or demoted publisher gets the normal refusal.
        let recorded_workspace: Option<Uuid> = sqlx::query_scalar(
            "SELECT workspace_id FROM workspace.projects WHERE organization_id = $1 AND id = $2",
        )
        .bind(organization_id)
        .bind(project_id)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_error)?
        .ok_or_else(|| AppError::not_found("publication not found"))?;
        self.require(
            organization_id,
            recorded_workspace,
            Some(project_id),
            PROJECT_MANAGE,
        )
        .await?;
        match status.as_str() {
            "committed" => {
                let stored = binding_pairs(
                    row.try_get::<Option<Value>, _>("layer_map")
                        .map_err(db_error)?
                        .as_ref(),
                );
                let wanted: Vec<(String, String)> = bindings
                    .iter()
                    .map(|b| (b.local_layer_id.clone(), b.layer_id.to_string()))
                    .collect();
                if stored != wanted {
                    return Err(AppError::conflict(
                        "PUBLICATION_ALREADY_COMMITTED",
                        "publication was committed with different layer bindings",
                    ));
                }
                return Ok((publication_wire(&row)?, false));
            }
            "aborted" => {
                return Err(AppError::conflict(
                    "PUBLICATION_ABORTED",
                    "publication was aborted",
                ))
            }
            _ => {}
        }
        let expires_at: Timestamp = row.try_get("expires_at").map_err(db_error)?;
        if expires_at <= Timestamp::now() {
            return Err(AppError::conflict(
                "PUBLICATION_EXPIRED",
                "publication expired; abort it and publish again",
            ));
        }
        let (project_status, workspace_id): (String, Option<Uuid>) = sqlx::query_as(
            "SELECT status, workspace_id FROM workspace.projects
             WHERE organization_id = $1 AND id = $2 FOR UPDATE",
        )
        .bind(organization_id)
        .bind(project_id)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_error)?
        .ok_or_else(|| AppError::not_found("project not found"))?;
        if project_status != STAGED {
            return Err(AppError::conflict(
                "PUBLICATION_STATE_INCONSISTENT",
                "staged project is no longer staged",
            ));
        }
        // Authority is re-checked now: it may have been revoked since staging.
        self.require(organization_id, workspace_id, None, PROJECT_MANAGE)
            .await?;
        self.bind_project(project_id).await?;

        let manifest: Value = row.try_get("manifest").map_err(db_error)?;
        if manifest_lacks_crs(&manifest) {
            return Err(invalid(
                "PUBLICATION_CRS_MISSING",
                "this publication was staged before layer CRS was declared; abort it and stage it again",
            ));
        }
        let layers: Vec<ManifestLayer> =
            serde_json::from_value(manifest.get("layers").cloned().unwrap_or(Value::Null))
                .map_err(|error| AppError::internal(format!("stored manifest: {error}")))?;
        let origin_ref: String = row.try_get("origin_ref").map_err(db_error)?;
        let origin_revision = manifest
            .get("origin_revision")
            .and_then(Value::as_str)
            .map(str::to_owned);
        // Bound re-checked here, under the locks, even though staging validated it: the
        // stored manifest is the authority for how much is scanned below.
        let total: i64 = layers.iter().map(|layer| layer.feature_count).sum();
        if total > MAX_PUBLISH_FEATURES || layers.len() > MAX_LAYERS {
            return Err(invalid(
                "INVALID_MANIFEST",
                "the stored manifest exceeds the publish limits",
            ));
        }
        let layer_map = self
            .verify_inventory(organization_id, project_id, &layers, &bindings)
            .await?;

        // Staged rows do not hold a slug (partial unique index), so a competing project
        // may have taken it since staging; refuse before activation. The index is the
        // backstop for a race between two commits.
        let slug_lost: bool = sqlx::query_scalar(
            "SELECT EXISTS (
                 SELECT 1 FROM workspace.projects AS s
                 JOIN workspace.projects AS o
                   ON o.organization_id = s.organization_id AND o.slug = s.slug
                  AND o.id <> s.id AND o.status <> 'staged'
                 WHERE s.organization_id = $1 AND s.id = $2)",
        )
        .bind(organization_id)
        .bind(project_id)
        .fetch_one(&mut *self.tx)
        .await
        .map_err(db_error)?;
        if slug_lost {
            return Err(AppError::conflict(
                "PROJECT_SLUG_EXISTS",
                "a project with this slug already exists; abort and publish under another slug",
            ));
        }
        let now = Timestamp::now();
        let activated = sqlx::query(
            "UPDATE workspace.projects SET status = 'active', updated_at = $3
             WHERE organization_id = $1 AND id = $2 AND status = 'staged'",
        )
        .bind(organization_id)
        .bind(project_id)
        .bind(now)
        .execute(&mut *self.tx)
        .await
        .map_err(slug_conflict)?
        .rows_affected();
        if activated != 1 {
            return Err(AppError::internal("staged project activation lost a race"));
        }
        let operation_id: Uuid = row.try_get("operation_id").map_err(db_error)?;
        sqlx::query(
            "INSERT INTO workspace.project_lineage (
                 organization_id, project_id, relation, origin_kind, origin_ref, origin_revision,
                 operation_id, actor_id, feature_id_policy, layer_map, completeness, created_at
             ) VALUES ($1, $2, 'publish', 'local', $3, $4, $5, $6, 'preserve', $7, $8, $9)",
        )
        .bind(organization_id)
        .bind(project_id)
        .bind(&origin_ref)
        .bind(origin_revision)
        .bind(operation_id)
        .bind(self.actor_id)
        .bind(Value::Array(layer_map.clone()))
        .bind(json!({
            "layers": layers.len(),
            "features": total,
            "not_transferred": ["history", "assets"],
        }))
        .bind(now)
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        sqlx::query(
            "UPDATE workspace.project_publications
             SET status = 'committed', layer_map = $3, committed_at = $4, updated_at = $4
             WHERE organization_id = $1 AND id = $2 AND status = 'staged'",
        )
        .bind(organization_id)
        .bind(publication_id)
        .bind(Value::Array(layer_map))
        .bind(now)
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        self.audit(
            organization_id,
            "project.publish.commit",
            "project",
            Some(project_id),
            "success",
            json!({ "publication_id": publication_id, "features": total }),
        )
        .await?;
        let row = self
            .publication_row(organization_id, publication_id)
            .await?;
        Ok((publication_wire(&row)?, true))
    }

    /// Manifest layer set == bound layer set == the staged project's active layers,
    /// each source ready with exactly the declared feature IDs. Messages never name
    /// feature data.
    async fn verify_inventory(
        &mut self,
        organization_id: Uuid,
        project_id: Uuid,
        manifest: &[ManifestLayer],
        bindings: &[LayerBinding],
    ) -> Result<Vec<Value>, AppError> {
        let mismatch =
            |message: &str| AppError::conflict("PUBLICATION_LAYER_MISMATCH", message.to_owned());
        let mut wanted: Vec<&str> = manifest.iter().map(|l| l.local_layer_id.as_str()).collect();
        wanted.sort_unstable();
        let bound: Vec<&str> = bindings.iter().map(|b| b.local_layer_id.as_str()).collect();
        let distinct: BTreeSet<Uuid> = bindings.iter().map(|b| b.layer_id).collect();
        if wanted != bound || distinct.len() != bindings.len() {
            return Err(mismatch(
                "layer bindings must cover the manifest exactly once",
            ));
        }
        let active: Vec<(Uuid, Uuid)> = sqlx::query_as(
            "SELECT id, source_id FROM spatial.layers
             WHERE organization_id = $1 AND project_id = $2 AND lifecycle = 'active'",
        )
        .bind(organization_id)
        .bind(project_id)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_error)?;
        if active.len() != bindings.len() {
            return Err(mismatch(
                "the staged project holds layers outside the manifest",
            ));
        }
        let by_layer: BTreeMap<Uuid, Uuid> = active.into_iter().collect();
        let mut sources = BTreeSet::new();
        let mut map = Vec::with_capacity(bindings.len());
        for binding in bindings {
            let source_id = by_layer
                .get(&binding.layer_id)
                .copied()
                .ok_or_else(|| mismatch("a bound layer is not in the staged project"))?;
            if !sources.insert(source_id) {
                return Err(mismatch(
                    "two manifest layers share one authoritative source",
                ));
            }
            let declared = manifest
                .iter()
                .find(|layer| layer.local_layer_id == binding.local_layer_id)
                .ok_or_else(|| mismatch("binding names a layer outside the manifest"))?;
            let (state, stored_crs, content_revision, schema_revision): (
                String,
                Option<i32>,
                String,
                String,
            ) = sqlx::query_as(
                "SELECT validation_state, stored_crs, content_revision, schema_revision
                 FROM spatial.data_sources
                 WHERE organization_id = $1 AND project_id = $2 AND id = $3",
            )
            .bind(organization_id)
            .bind(project_id)
            .bind(source_id)
            .fetch_one(&mut *self.tx)
            .await
            .map_err(db_error)?;
            if state != "ready" {
                return Err(AppError::conflict(
                    "PUBLICATION_SOURCE_NOT_READY",
                    "a staged source is not valid and ready",
                ));
            }
            if stored_crs != Some(declared.stored_crs) {
                return Err(AppError::conflict(
                    "PUBLICATION_CRS_MISMATCH",
                    format!(
                        "staged layer {} is stored in a different CRS than the manifest declares",
                        declared.local_layer_id
                    ),
                ));
            }
            // Count first: a source that holds more than declared is refused before the
            // expensive digest aggregation runs over it.
            let count: i64 = sqlx::query_scalar(
                "SELECT count(*)::bigint FROM spatial.reference_features
                 WHERE organization_id = $1 AND project_id = $2 AND source_id = $3",
            )
            .bind(organization_id)
            .bind(project_id)
            .bind(source_id)
            .fetch_one(&mut *self.tx)
            .await
            .map_err(db_error)?;
            let digest: String = if count == declared.feature_count {
                sqlx::query_scalar(
                    "SELECT encode(sha256(convert_to(COALESCE(
                         string_agg(feature_id, chr(10) ORDER BY feature_id COLLATE \"C\"), ''),
                         'UTF8')), 'hex')
                     FROM spatial.reference_features
                     WHERE organization_id = $1 AND project_id = $2 AND source_id = $3",
                )
                .bind(organization_id)
                .bind(project_id)
                .bind(source_id)
                .fetch_one(&mut *self.tx)
                .await
                .map_err(db_error)?
            } else {
                String::new()
            };
            if count != declared.feature_count || digest != declared.ids_sha256 {
                return Err(AppError::conflict(
                    "PUBLICATION_INVENTORY_MISMATCH",
                    format!(
                        "staged features of layer {} differ from the manifest",
                        declared.local_layer_id
                    ),
                ));
            }
            map.push(json!({
                "local_layer_id": binding.local_layer_id,
                "layer_id": binding.layer_id,
                "source_id": source_id,
                "feature_count": count,
                "ids_sha256": digest,
                "stored_crs": stored_crs,
                "content_revision": content_revision,
                "schema_revision": schema_revision,
            }));
        }
        Ok(map)
    }

    /// Abort a staged publication (idempotent). The staged project becomes `deleted`
    /// and its slug is released; staged rows stay for audit. Local data is untouched.
    pub async fn abort_publication(
        &mut self,
        organization_id: Uuid,
        publication_id: Uuid,
    ) -> Result<(Value, bool), AppError> {
        self.limit_waits(SHORT_STATEMENT_TIMEOUT_MS).await?;
        self.member(organization_id, false, false).await?;
        self.advisory(&format!("publication:{organization_id}:{publication_id}"))
            .await?;
        let row = self
            .lock_publication(organization_id, publication_id)
            .await?;
        let status: String = row.try_get("status").map_err(db_error)?;
        // Same authority as staging, also for the recorded (aborted) answer.
        let project_id: Uuid = row.try_get("project_id").map_err(db_error)?;
        let recorded_workspace: Option<Uuid> = sqlx::query_scalar(
            "SELECT workspace_id FROM workspace.projects WHERE organization_id = $1 AND id = $2",
        )
        .bind(organization_id)
        .bind(project_id)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_error)?
        .ok_or_else(|| AppError::not_found("publication not found"))?;
        self.require(
            organization_id,
            recorded_workspace,
            Some(project_id),
            PROJECT_MANAGE,
        )
        .await?;
        match status.as_str() {
            "aborted" => return Ok((publication_wire(&row)?, false)),
            "committed" => {
                return Err(AppError::conflict(
                    "PUBLICATION_ALREADY_COMMITTED",
                    "a committed publication cannot be aborted; archive the project instead",
                ))
            }
            _ => {}
        }
        self.abort_staged(organization_id, publication_id, project_id, "requested")
            .await?;
        let row = self
            .publication_row(organization_id, publication_id)
            .await?;
        Ok((publication_wire(&row)?, true))
    }

    async fn abort_staged(
        &mut self,
        organization_id: Uuid,
        publication_id: Uuid,
        project_id: Uuid,
        reason: &str,
    ) -> Result<(), AppError> {
        let now = Timestamp::now();
        sqlx::query(
            "UPDATE workspace.projects
             SET status = 'deleted', deleted_at = $3, updated_at = $3,
                 slug = left(slug, 100) || '-aborted-' || left(id::text, 8)
             WHERE organization_id = $1 AND id = $2 AND status = 'staged'",
        )
        .bind(organization_id)
        .bind(project_id)
        .bind(now)
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        sqlx::query(
            "UPDATE workspace.project_publications
             SET status = 'aborted', aborted_at = $3, updated_at = $3
             WHERE organization_id = $1 AND id = $2 AND status = 'staged'",
        )
        .bind(organization_id)
        .bind(publication_id)
        .bind(now)
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        self.audit(
            organization_id,
            "project.publish.abort",
            "project",
            Some(project_id),
            "success",
            json!({ "publication_id": publication_id, "reason": reason }),
        )
        .await
    }

    /// Retire this actor's expired, uncommitted publications (project becomes `deleted`,
    /// data kept). Other actors' expired rows need no cleanup for correctness: staged
    /// rows hold no slug and are invisible to them. Lineage exists only for committed
    /// projects, so there is none to clean here.
    async fn abort_expired(&mut self, organization_id: Uuid) -> Result<(), AppError> {
        let expired: Vec<(Uuid, Uuid)> = sqlx::query_as(
            "SELECT id, project_id FROM workspace.project_publications
             WHERE organization_id = $1 AND requested_by = $2 AND status = 'staged'
               AND expires_at <= clock_timestamp()
             ORDER BY created_at LIMIT 10 FOR UPDATE",
        )
        .bind(organization_id)
        .bind(self.actor_id)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_error)?;
        for (publication_id, project_id) in expired {
            self.abort_staged(organization_id, publication_id, project_id, "expired")
                .await?;
        }
        Ok(())
    }

    /// Independent copy of the vector catalog of `source_project` with its own
    /// project ID, preserved feature IDs and recorded lineage. Needs read and share on
    /// the source and manage on the destination; scoped (GIS-restricted) members are
    /// refused so a partial view is never presented as a full project. One
    /// transaction: nothing is visible unless everything copied. The bool is "created".
    pub async fn clone_project(
        &mut self,
        organization_id: Uuid,
        source_project: Uuid,
        input: &CloneInput,
    ) -> Result<(Value, bool), AppError> {
        // No organization row lock: a clone near the cap runs for a long time and must not
        // stall every other write in the organization. Contention is per operation and
        // per organization clone slot, both with a bounded wait.
        self.limit_waits(LONG_STATEMENT_TIMEOUT_MS).await?;
        self.member(organization_id, false, false).await?;
        self.hold_organization_active(organization_id).await?;
        self.advisory(&format!(
            "clone-op:{organization_id}:{}:{}",
            self.actor_id, input.operation_id
        ))
        .await?;
        // Authority first, on every path: a replay must not outlive revoked access.
        sqlx::query(
            "SELECT id FROM workspace.projects WHERE organization_id = $1 AND id = $2 FOR SHARE",
        )
        .bind(organization_id)
        .bind(source_project)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_error)?;
        if self
            .project_is_gis_scoped(organization_id, source_project)
            .await?
        {
            return Err(AppError::forbidden(
                "Thao tác chưa được cấp quyền trong phạm vi GIS",
            ));
        }
        self.project(organization_id, source_project)
            .await?
            .filter(|project| matches!(project.status.as_str(), "active" | "archived"))
            .ok_or_else(|| AppError::not_found("project not found"))?;
        self.require(organization_id, None, Some(source_project), PROJECT_READ)
            .await?;
        self.require(organization_id, None, Some(source_project), PROJECT_SHARE)
            .await?;
        self.authorize_new_project(organization_id, input.workspace_id)
            .await?;
        let replay: Option<(Uuid, Uuid, String, String)> = sqlx::query_as(
            "SELECT l.project_id, l.origin_project_id, p.slug, l.relation
             FROM workspace.project_lineage AS l
             JOIN workspace.projects AS p
               ON p.organization_id = l.organization_id AND p.id = l.project_id
             WHERE l.organization_id = $1 AND l.actor_id = $2 AND l.operation_id = $3
               AND l.relation IN ('clone', 'fork')",
        )
        .bind(organization_id)
        .bind(self.actor_id)
        .bind(input.operation_id)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_error)?;
        if let Some((project_id, origin, slug, relation)) = replay {
            if origin != source_project || slug != input.slug || relation != input.relation.as_str()
            {
                return Err(AppError::conflict(
                    "OPERATION_ID_REUSED",
                    "operation id was already used for a different clone",
                ));
            }
            return Ok((
                self.clone_wire(organization_id, project_id, false).await?,
                false,
            ));
        }
        // Admission, after the replay answer and still before any copying: one clone at a
        // time per organization (a second waits at most `lock_timeout`, then retries), and
        // a per-minute budget counted from existing lineage rows under that same lock.
        self.advisory(&format!("clone-admission:{organization_id}"))
            .await?;
        let recent: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM workspace.project_lineage
             WHERE organization_id = $1 AND relation IN ('clone', 'fork')
               AND created_at > clock_timestamp() - interval '1 minute'",
        )
        .bind(organization_id)
        .fetch_one(&mut *self.tx)
        .await
        .map_err(db_error)?;
        if recent >= MAX_CLONES_PER_MINUTE {
            return Err(AppError::rate_limited(Some(60)));
        }
        if self.slug_taken(organization_id, &input.slug).await? {
            return Err(AppError::conflict(
                "PROJECT_SLUG_EXISTS",
                "a project with this slug already exists",
            ));
        }
        self.bind_project(source_project).await?;
        let (sources, features, layers, skipped): (i64, i64, i64, i64) = sqlx::query_as(
            "SELECT
                 (SELECT count(*) FROM spatial.data_sources
                   WHERE organization_id = $1 AND project_id = $2 AND lifecycle = 'active'
                     AND kind = ANY($3)),
                 (SELECT count(*) FROM spatial.reference_features AS f
                   JOIN spatial.data_sources AS s
                     ON s.organization_id = f.organization_id AND s.project_id = f.project_id
                    AND s.id = f.source_id
                   WHERE f.organization_id = $1 AND f.project_id = $2 AND s.lifecycle = 'active'
                     AND s.kind = ANY($3)),
                 (SELECT count(*) FROM spatial.layers AS l
                   JOIN spatial.data_sources AS s
                     ON s.organization_id = l.organization_id AND s.project_id = l.project_id
                    AND s.id = l.source_id
                   WHERE l.organization_id = $1 AND l.project_id = $2 AND l.lifecycle = 'active'
                     AND s.lifecycle = 'active' AND s.kind = ANY($3)),
                 (SELECT count(*) FROM spatial.data_sources
                   WHERE organization_id = $1 AND project_id = $2 AND lifecycle = 'active'
                     AND NOT (kind = ANY($3)))",
        )
        .bind(organization_id)
        .bind(source_project)
        .bind(&CLONE_KINDS[..])
        .fetch_one(&mut *self.tx)
        .await
        .map_err(db_error)?;
        if sources > CLONE_MAX_SOURCES || layers > CLONE_MAX_LAYERS || features > CLONE_MAX_FEATURES
        {
            return Err(invalid(
                "CLONE_TOO_LARGE",
                "the project exceeds the synchronous clone limits",
            ));
        }

        for ddl in [
            "CREATE TEMP TABLE ovg_clone_sources (LIKE spatial.data_sources) ON COMMIT DROP",
            "CREATE TEMP TABLE ovg_clone_fields (LIKE spatial.source_fields) ON COMMIT DROP",
            "CREATE TEMP TABLE ovg_clone_features (LIKE spatial.reference_features) ON COMMIT DROP",
            "CREATE TEMP TABLE ovg_clone_layers (LIKE spatial.layers) ON COMMIT DROP",
            "CREATE TEMP TABLE ovg_clone_map (kind text NOT NULL, old_id uuid NOT NULL, \
             new_id uuid NOT NULL) ON COMMIT DROP",
        ] {
            sqlx::query(ddl)
                .execute(&mut *self.tx)
                .await
                .map_err(db_error)?;
        }
        // Read the source under its own RLS binding into session-local temp tables.
        let copy_sources = "INSERT INTO ovg_clone_sources SELECT * FROM spatial.data_sources
             WHERE organization_id = $1 AND project_id = $2 AND lifecycle = 'active'
               AND kind = ANY($3)";
        let copy_fields = "INSERT INTO ovg_clone_fields SELECT * FROM spatial.source_fields
             WHERE organization_id = $1 AND project_id = $2
               AND source_id IN (SELECT id FROM ovg_clone_sources)";
        let copy_features =
            "INSERT INTO ovg_clone_features SELECT * FROM spatial.reference_features
             WHERE organization_id = $1 AND project_id = $2
               AND source_id IN (SELECT id FROM ovg_clone_sources)";
        let copy_layers = "INSERT INTO ovg_clone_layers SELECT * FROM spatial.layers
             WHERE organization_id = $1 AND project_id = $2 AND lifecycle = 'active'
               AND source_id IN (SELECT id FROM ovg_clone_sources)";
        let mut staged = [0u64; 4];
        for (slot, sql) in [copy_sources, copy_fields, copy_features, copy_layers]
            .into_iter()
            .enumerate()
        {
            let mut query = sqlx::query(sql).bind(organization_id).bind(source_project);
            if slot == 0 {
                query = query.bind(&CLONE_KINDS[..]);
            }
            staged[slot] = query
                .execute(&mut *self.tx)
                .await
                .map_err(db_error)?
                .rows_affected();
        }
        if staged[0] as i64 != sources || staged[2] as i64 != features || staged[3] as i64 != layers
        {
            return Err(AppError::conflict(
                "CLONE_SOURCE_CHANGED",
                "the source project changed while it was being cloned; retry",
            ));
        }

        let old_sources: Vec<Uuid> =
            sqlx::query_scalar("SELECT id FROM ovg_clone_sources ORDER BY id")
                .fetch_all(&mut *self.tx)
                .await
                .map_err(db_error)?;
        let old_layers: Vec<(Uuid, Uuid)> =
            sqlx::query_as("SELECT id, source_id FROM ovg_clone_layers ORDER BY id")
                .fetch_all(&mut *self.tx)
                .await
                .map_err(db_error)?;
        let source_pairs: Vec<(Uuid, Uuid)> =
            old_sources.iter().map(|id| (*id, Uuid::new_v4())).collect();
        let layer_pairs: Vec<(Uuid, Uuid)> = old_layers
            .iter()
            .map(|(id, _)| (*id, Uuid::new_v4()))
            .collect();
        for (kind, pairs) in [("source", &source_pairs), ("layer", &layer_pairs)] {
            let (old, new): (Vec<Uuid>, Vec<Uuid>) = pairs.iter().copied().unzip();
            sqlx::query(
                "INSERT INTO ovg_clone_map (kind, old_id, new_id)
                 SELECT $1, o, n FROM unnest($2::uuid[], $3::uuid[]) AS t(o, n)",
            )
            .bind(kind)
            .bind(old)
            .bind(new)
            .execute(&mut *self.tx)
            .await
            .map_err(db_error)?;
        }

        let project_id = self
            .insert_project(
                organization_id,
                input.workspace_id,
                &input.name,
                &input.slug,
                "active",
            )
            .await?;
        // Rewrite identities in the temp copies; feature IDs are preserved by policy.
        for sql in [
            "UPDATE ovg_clone_fields AS t SET project_id = $1, source_id = m.new_id
             FROM ovg_clone_map AS m WHERE m.kind = 'source' AND m.old_id = t.source_id",
            "UPDATE ovg_clone_features AS t SET project_id = $1, source_id = m.new_id
             FROM ovg_clone_map AS m WHERE m.kind = 'source' AND m.old_id = t.source_id",
            "UPDATE ovg_clone_layers AS t SET project_id = $1, id = lm.new_id, source_id = sm.new_id
             FROM ovg_clone_map AS sm, ovg_clone_map AS lm
             WHERE sm.kind = 'source' AND sm.old_id = t.source_id
               AND lm.kind = 'layer' AND lm.old_id = t.id",
            "UPDATE ovg_clone_sources AS t SET project_id = $1, id = m.new_id
             FROM ovg_clone_map AS m WHERE m.kind = 'source' AND m.old_id = t.id",
        ] {
            sqlx::query(sql)
                .bind(project_id)
                .execute(&mut *self.tx)
                .await
                .map_err(db_error)?;
        }
        self.bind_project(project_id).await?;
        let inserted = [
            "INSERT INTO spatial.data_sources SELECT * FROM ovg_clone_sources",
            "INSERT INTO spatial.source_fields SELECT * FROM ovg_clone_fields",
            "INSERT INTO spatial.reference_features SELECT * FROM ovg_clone_features",
            "INSERT INTO spatial.layers SELECT * FROM ovg_clone_layers",
        ];
        for (slot, sql) in inserted.into_iter().enumerate() {
            let rows = sqlx::query(sql)
                .execute(&mut *self.tx)
                .await
                .map_err(db_error)?
                .rows_affected();
            if rows != staged[slot] {
                return Err(AppError::internal("clone copied an unexpected row count"));
            }
        }

        let layer_map: Vec<Value> = old_layers
            .iter()
            .zip(&layer_pairs)
            .map(|((_, old_source), (old_layer, new_layer))| {
                let new_source = source_pairs
                    .iter()
                    .find(|(old, _)| old == old_source)
                    .map(|(_, new)| *new);
                json!({
                    "origin_layer_id": old_layer,
                    "layer_id": new_layer,
                    "origin_source_id": old_source,
                    "source_id": new_source,
                })
            })
            .collect();
        sqlx::query(
            "INSERT INTO workspace.project_lineage (
                 organization_id, project_id, relation, origin_kind, origin_project_id,
                 operation_id, actor_id, feature_id_policy, layer_map, completeness, created_at
             ) VALUES ($1, $2, $9, 'project', $3, $4, $5, 'preserve', $6, $7, $8)",
        )
        .bind(organization_id)
        .bind(project_id)
        .bind(source_project)
        .bind(input.operation_id)
        .bind(self.actor_id)
        .bind(Value::Array(layer_map))
        .bind(json!({
            "sources": sources,
            "layers": layers,
            "features": features,
            "sources_not_copied": skipped,
            "not_copied": NOT_COPIED,
        }))
        .bind(Timestamp::now())
        .bind(input.relation.as_str())
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        self.audit(
            organization_id,
            "project.clone",
            "project",
            Some(project_id),
            "success",
            json!({
                "relation": input.relation.as_str(),
                "origin_project_id": source_project,
                "operation_id": input.operation_id,
                "features": features,
            }),
        )
        .await?;
        Ok((
            self.clone_wire(organization_id, project_id, true).await?,
            true,
        ))
    }

    async fn clone_wire(
        &mut self,
        organization_id: Uuid,
        project_id: Uuid,
        created: bool,
    ) -> Result<Value, AppError> {
        let project = self
            .project(organization_id, project_id)
            .await?
            .ok_or_else(|| AppError::internal("cloned project missing"))?;
        let lineage = self.lineage_row(organization_id, project_id).await?;
        Ok(json!({ "project": project, "lineage": lineage, "replayed": !created }))
    }

    async fn lineage_row(
        &mut self,
        organization_id: Uuid,
        project_id: Uuid,
    ) -> Result<Value, AppError> {
        self.require(organization_id, None, Some(project_id), PROJECT_READ)
            .await?;
        if self
            .project_is_gis_scoped(organization_id, project_id)
            .await?
        {
            return Err(AppError::forbidden(
                "Thao tác chưa được cấp quyền trong phạm vi GIS",
            ));
        }
        let row = sqlx::query(
            "SELECT relation, origin_kind, origin_ref, origin_project_id, origin_revision,
                    operation_id, actor_id, feature_id_policy, layer_map, completeness, created_at
             FROM workspace.project_lineage WHERE organization_id = $1 AND project_id = $2",
        )
        .bind(organization_id)
        .bind(project_id)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_error)?;
        let Some(row) = row else {
            return Ok(Value::Null);
        };
        let origin: Option<Uuid> = row.try_get("origin_project_id").map_err(db_error)?;
        // Whole-project mappings and counts require unrestricted access to the origin.
        let origin_visible = match origin {
            Some(origin) => {
                self.permissions(organization_id, None, Some(origin))
                    .await?
                    .contains(PROJECT_READ)
                    && !self.project_is_gis_scoped(organization_id, origin).await?
            }
            None => true,
        };
        let text = |key: &str| row.try_get::<Option<String>, _>(key).map_err(db_error);
        let (origin_ref, origin_revision, layer_map, completeness) = if origin_visible {
            (
                text("origin_ref")?,
                text("origin_revision")?,
                row.try_get::<Value, _>("layer_map").map_err(db_error)?,
                row.try_get::<Value, _>("completeness").map_err(db_error)?,
            )
        } else {
            (None, None, json!([]), json!({}))
        };
        Ok(json!({
            "project_id": project_id,
            "relation": text("relation")?,
            "origin_kind": text("origin_kind")?,
            "origin_ref": origin_ref,
            "origin_project_id": if origin_visible { origin } else { None },
            "origin_visible": origin_visible,
            "origin_revision": origin_revision,
            "operation_id": row.try_get::<Uuid, _>("operation_id").map_err(db_error)?,
            "actor_id": row.try_get::<Uuid, _>("actor_id").map_err(db_error)?,
            "feature_id_policy": text("feature_id_policy")?,
            "layer_map": layer_map,
            "completeness": completeness,
            "created_at": python_timestamp(
                row.try_get::<Timestamp, _>("created_at").map_err(db_error)?
            ),
        }))
    }

    /// Lineage of one project; `null` for a project created natively on the Server.
    pub async fn project_lineage(
        &mut self,
        organization_id: Uuid,
        project_id: Uuid,
    ) -> Result<Value, AppError> {
        self.project_guard(organization_id, project_id, true)
            .await?;
        self.member(organization_id, false, false).await?;
        self.project(organization_id, project_id)
            .await?
            .filter(|project| matches!(project.status.as_str(), "active" | "archived"))
            .ok_or_else(|| AppError::not_found("project not found"))?;
        self.lineage_row(organization_id, project_id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> PublishInput {
        PublishInput {
            operation_id: Uuid::nil(),
            workspace_id: None,
            name: "Hanoi".to_owned(),
            slug: "hanoi".to_owned(),
            origin_ref: "local-project-1".to_owned(),
            origin_revision: None,
            manifest: PublishManifest {
                layers: vec![ManifestLayer {
                    local_layer_id: "roads".to_owned(),
                    name: "Roads".to_owned(),
                    feature_count: 2,
                    stored_crs: 4326,
                    ids_sha256: "0".repeat(64),
                }],
                assets: Vec::new(),
            },
        }
    }

    #[test]
    fn manifest_validation_fails_closed() {
        assert!(input().validate().is_ok());
        let mut assets = input();
        assets.manifest.assets.push(json!({"name": "a"}));
        assert!(assets.validate().is_err());
        let mut duplicate = input();
        duplicate
            .manifest
            .layers
            .push(duplicate.manifest.layers[0].clone());
        assert!(duplicate.validate().is_err());
        let mut digest = input();
        digest.manifest.layers[0].ids_sha256 = "ABC".to_owned();
        assert!(digest.validate().is_err());
        let mut count = input();
        count.manifest.layers[0].feature_count = -1;
        assert!(count.validate().is_err());
        let mut empty = input();
        empty.manifest.layers.clear();
        assert!(empty.validate().is_err());
        let mut origin = input();
        origin.origin_ref = "a\nb".to_owned();
        assert!(origin.validate().is_err());
    }

    #[test]
    fn clone_relation_defaults_to_clone_and_only_knows_clone_or_fork() {
        let base =
            r#"{"operation_id":"00000000-0000-0000-0000-000000000001","name":"a","slug":"a""#;
        let plain: CloneInput = serde_json::from_str(&format!("{base}}}")).unwrap();
        assert_eq!(plain.relation, CloneRelation::Clone);
        let fork: CloneInput =
            serde_json::from_str(&format!(r#"{base},"relation":"fork"}}"#)).unwrap();
        assert_eq!(
            (fork.relation, fork.relation.as_str()),
            (CloneRelation::Fork, "fork")
        );
        assert!(
            serde_json::from_str::<CloneInput>(&format!(r#"{base},"relation":"publish"}}"#))
                .is_err()
        );
    }

    #[test]
    fn manifest_declares_a_positive_crs_per_layer() {
        let mut crs = input();
        crs.manifest.layers[0].stored_crs = 0;
        assert!(crs.validate().is_err());
        // The CRS is part of the retry fingerprint: changing it is a different request.
        let mut other = input();
        other.manifest.layers[0].stored_crs = 3857;
        assert_ne!(input().fingerprint().unwrap(), other.fingerprint().unwrap());
        let wire = r#"{"local_layer_id":"a","name":"A","feature_count":0,"ids_sha256":"x"}"#;
        assert!(
            serde_json::from_str::<ManifestLayer>(wire).is_err(),
            "stored_crs is required"
        );
    }

    #[test]
    fn total_feature_count_is_bounded_not_only_each_layer() {
        let mut big = input();
        big.manifest.layers[0].feature_count = MAX_PUBLISH_FEATURES;
        assert!(big.validate().is_ok());
        let mut second = big.manifest.layers[0].clone();
        second.local_layer_id = "more".to_owned();
        second.feature_count = 1;
        big.manifest.layers.push(second);
        assert!(big.validate().is_err());
    }

    // Checked at compile time; assert! on constants inside a test trips clippy -D warnings.
    const _: () = assert!(LOCK_TIMEOUT_MS < SHORT_STATEMENT_TIMEOUT_MS);
    const _: () = assert!(SHORT_STATEMENT_TIMEOUT_MS <= LONG_STATEMENT_TIMEOUT_MS);
    const _: () = assert!(MAX_OPEN_PUBLICATIONS < MAX_ORG_OPEN_PUBLICATIONS);
    const _: () = assert!(MAX_CLONES_PER_MINUTE >= 1);

    #[test]
    fn a_manifest_staged_before_crs_existed_is_detected() {
        let old = json!({"layers": [{"local_layer_id": "a", "name": "A", "feature_count": 0,
                                     "ids_sha256": "x"}]});
        let new = json!({"layers": [{"local_layer_id": "a", "stored_crs": 4326}]});
        assert!(manifest_lacks_crs(&old) && !manifest_lacks_crs(&new));
        assert!(!manifest_lacks_crs(&json!({"layers": []})));
    }

    #[test]
    fn fingerprint_ignores_only_the_operation_id() {
        let first = input();
        let mut retry = input();
        retry.operation_id = Uuid::new_v4();
        assert_eq!(first.fingerprint().unwrap(), retry.fingerprint().unwrap());
        retry.manifest.layers[0].feature_count = 3;
        assert_ne!(first.fingerprint().unwrap(), retry.fingerprint().unwrap());
    }

    #[test]
    fn binding_pairs_are_order_independent() {
        let map = json!([
            {"local_layer_id": "b", "layer_id": "2"},
            {"local_layer_id": "a", "layer_id": "1"},
        ]);
        assert_eq!(
            binding_pairs(Some(&map)),
            vec![
                ("a".to_owned(), "1".to_owned()),
                ("b".to_owned(), "2".to_owned())
            ]
        );
        assert!(binding_pairs(None).is_empty());
    }

    #[test]
    fn tokens_and_digests() {
        assert!(is_sha256(&"a".repeat(64)));
        assert!(!is_sha256(&"A".repeat(64)));
        assert!(is_token("layer_1.v2:x", 128));
        assert!(!is_token("a b", 128));
        assert!(!is_token("", 128));
    }
}
