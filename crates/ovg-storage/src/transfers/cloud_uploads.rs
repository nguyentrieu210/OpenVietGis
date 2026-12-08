//! ADR-010 cloud upload ledger over `transfers.cloud_quotas` / `transfers.cloud_upload_sessions`
//! (migration 0078).
//!
//! Every call runs inside a [`TransferScope`] opened for write (organization -> project lock
//! order, project.edit, active project) and only touches sessions of that scope's project
//! AND actor. Bytes are reserved by one conditional UPDATE on the organization counter row,
//! so concurrent attempts across all projects of an organization cannot exceed the limit.
//! A missing counter row means cloud storage is disabled (fail closed).
//!
//! Lifecycle: `pending` (bytes reserved, provider outcome unknown) -> `uploading` (provider
//! upload ID known) -> `completing` (completion requested, outcome unknown) -> `committed`
//! (object verified; bytes move to committed and stay charged). Any open state may go to
//! `aborting`; only `released` (after the caller VERIFIED provider cleanup) frees bytes.
//! Expiry alone never frees bytes: it only stops an upload from progressing.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::postgres::PgRow;
use uuid::Uuid;

use super::{col, Result, TransferError, TransferScope};
use ovg_core::Timestamp;

/// S3 multipart limits.
pub const MAX_PART_NUMBER: u32 = 10_000;
pub const MIN_PART_BYTES: u64 = 5 * 1024 * 1024;
pub const MAX_PART_BYTES: u64 = 5 * 1024 * 1024 * 1024;
/// Upper bound of an upload session lifetime.
pub const MAX_SESSION_SECONDS: i64 = 24 * 60 * 60;

/// One part the client declared (and quota was reserved for) before upload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeclaredPart {
    pub number: u32,
    pub size: u64,
    /// Base64 SHA-256 of the part, as `x-amz-checksum-sha256`.
    pub checksum_sha256: String,
}

fn invalid_part() -> TransferError {
    TransferError::validation("INVALID_UPLOAD_PART", "Invalid multipart upload part.")
}

#[must_use]
pub fn valid_checksum(checksum: &str) -> bool {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD
        .decode(checksum)
        .is_ok_and(|digest| digest.len() == 32)
}

/// Validate a declared upload plan and return its total size for quota reservation:
/// consecutive part numbers from one, S3 part-size limits, SHA-256 checksum per part.
pub fn validate_plan(parts: &[DeclaredPart]) -> Result<u64> {
    if parts.is_empty() || parts.len() > MAX_PART_NUMBER as usize {
        return Err(invalid_part());
    }
    let mut total = 0_u64;
    for (index, part) in parts.iter().enumerate() {
        let last = index + 1 == parts.len();
        let consecutive = part.number as usize == index + 1;
        let min = if last { 1 } else { MIN_PART_BYTES };
        if !consecutive
            || !(1..=MAX_PART_NUMBER).contains(&part.number)
            || !(min..=MAX_PART_BYTES).contains(&part.size)
            || !valid_checksum(&part.checksum_sha256)
        {
            return Err(invalid_part());
        }
        total = total.checked_add(part.size).ok_or_else(invalid_part)?;
    }
    Ok(total)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadState {
    Pending,
    Uploading,
    Completing,
    Committed,
    Aborting,
    Released,
}

impl UploadState {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Uploading => "uploading",
            Self::Completing => "completing",
            Self::Committed => "committed",
            Self::Aborting => "aborting",
            Self::Released => "released",
        }
    }

    fn parse(value: &str) -> Result<Self> {
        Ok(match value {
            "pending" => Self::Pending,
            "uploading" => Self::Uploading,
            "completing" => Self::Completing,
            "committed" => Self::Committed,
            "aborting" => Self::Aborting,
            "released" => Self::Released,
            _ => return Err(TransferError::internal("unknown cloud upload state")),
        })
    }
}

/// A persisted upload session. Never carries credentials or signed URLs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudUpload {
    pub id: Uuid,
    pub filename: String,
    pub object_key: String,
    pub parts: Vec<DeclaredPart>,
    pub total_bytes: u64,
    pub provider_upload_id: Option<String>,
    pub committed_etag: Option<String>,
    pub state: UploadState,
    pub revision: i32,
    pub expires_at: Timestamp,
    pub created_at: Timestamp,
}

pub struct BeginUpload<'r> {
    /// New session ID (ignored when the idempotency key replays an earlier session).
    pub id: Uuid,
    pub idempotency_key: &'r str,
    pub filename: &'r str,
    /// Server-generated key under `orgs/{org}/projects/{project}/`; never reused.
    pub object_key: &'r str,
    pub parts: &'r [DeclaredPart],
    pub ttl_seconds: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Begun {
    Created(CloudUpload),
    /// Same actor, key and request as an earlier call: that session, charged once.
    Replayed(CloudUpload),
}

#[must_use]
pub fn valid_idempotency_key(key: &str) -> bool {
    (1..=128).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
}

/// Request identity for idempotent replay: filename and exact declared parts.
#[must_use]
pub fn request_fingerprint(filename: &str, parts: &[DeclaredPart]) -> String {
    let canonical = json!({ "filename": filename, "parts": parts }).to_string();
    format!("{:x}", Sha256::digest(canonical.as_bytes()))
}

/// The key prefix every object of this organization and project must carry.
#[must_use]
pub fn key_prefix(organization_id: Uuid, project_id: Uuid) -> String {
    format!(
        "orgs/{}/projects/{}/",
        organization_id.simple(),
        project_id.simple()
    )
}

fn quota_disabled() -> TransferError {
    TransferError::coded(
        403,
        "CLOUD_STORAGE_DISABLED",
        "Cloud storage is not enabled for this organization.",
    )
}

fn not_found() -> TransferError {
    TransferError::coded(404, "CLOUD_UPLOAD_NOT_FOUND", "Upload session not found.")
}

const COLUMNS: &str = "id, filename, object_key, declared_parts, total_bytes, provider_upload_id,
     committed_etag, state, revision, expires_at, created_at, request_fingerprint,
     expires_at <= clock_timestamp() AS expired";

fn upload_from_row(row: &PgRow) -> Result<CloudUpload> {
    let parts: Value = col(row, "declared_parts")?;
    let parts: Vec<DeclaredPart> = serde_json::from_value(parts)
        .map_err(|_| TransferError::internal("stored cloud upload parts are malformed"))?;
    let total: i64 = col(row, "total_bytes")?;
    let state: String = col(row, "state")?;
    Ok(CloudUpload {
        id: col(row, "id")?,
        filename: col(row, "filename")?,
        object_key: col(row, "object_key")?,
        parts,
        total_bytes: u64::try_from(total)
            .map_err(|_| TransferError::internal("negative cloud upload size"))?,
        provider_upload_id: col(row, "provider_upload_id")?,
        committed_etag: col(row, "committed_etag")?,
        state: UploadState::parse(&state)?,
        revision: col(row, "revision")?,
        expires_at: col(row, "expires_at")?,
        created_at: col(row, "created_at")?,
    })
}

/// A fence claim must have changed the row itself; an idempotent replay did not win it.
fn claimed((upload, changed): (CloudUpload, bool)) -> Result<CloudUpload> {
    if changed {
        Ok(upload)
    } else {
        Err(TransferError::conflict(
            "CLOUD_UPLOAD_IN_PROGRESS",
            "Another request already started this provider step.",
        ))
    }
}

/// True when a provider CreateMultipartUpload was attempted for a `pending` session
/// (revision 2+ via `cloud_upload_claim_create`) and its outcome is not recorded.
#[must_use]
pub fn create_attempted(upload: &CloudUpload) -> bool {
    upload.state == UploadState::Pending && upload.revision > 1
}

/// What a session listing shows: no key, provider ID, ETag or declared checksums.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudUploadSummary {
    pub id: Uuid,
    pub filename: String,
    pub state: UploadState,
    pub revision: i32,
    pub total_bytes: u64,
    pub part_count: u32,
    pub expires_at: Timestamp,
    pub created_at: Timestamp,
}

impl CloudUploadSummary {
    /// A provider create or completion was sent and its result is not recorded yet.
    #[must_use]
    pub fn provider_outcome_unknown(&self) -> bool {
        (self.state == UploadState::Pending && self.revision > 1)
            || self.state == UploadState::Completing
    }
}

impl From<&CloudUpload> for CloudUploadSummary {
    fn from(upload: &CloudUpload) -> Self {
        Self {
            id: upload.id,
            filename: upload.filename.clone(),
            state: upload.state,
            revision: upload.revision,
            total_bytes: upload.total_bytes,
            part_count: u32::try_from(upload.parts.len()).unwrap_or(u32::MAX),
            expires_at: upload.expires_at,
            created_at: upload.created_at,
        }
    }
}

/// Session listing page size bounds.
pub const MAX_LIST_LIMIT: u32 = 100;
pub const DEFAULT_LIST_LIMIT: u32 = 25;

/// Keyset position after the last listed session: newest first, ties broken by ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListCursor {
    pub created_at: Timestamp,
    pub id: Uuid,
}

fn invalid_cursor() -> TransferError {
    TransferError::validation("INVALID_CURSOR", "Invalid page cursor.")
}

impl ListCursor {
    /// Opaque to clients: `{unix microseconds}.{id}`. Postgres keeps microseconds exactly.
    #[must_use]
    pub fn encode(&self) -> String {
        let micros = self.created_at.timestamp() * 1_000_000
            + i64::from(self.created_at.timestamp_subsec_micros());
        format!("{micros}.{}", self.id.simple())
    }

    pub fn decode(cursor: &str) -> Result<Self> {
        let (micros, id) = cursor.split_once('.').ok_or_else(invalid_cursor)?;
        if micros.is_empty() || micros.len() > 19 || !micros.bytes().all(|b| b.is_ascii_digit()) {
            return Err(invalid_cursor());
        }
        let micros: i64 = micros.parse().map_err(|_| invalid_cursor())?;
        let nanos = u32::try_from(micros % 1_000_000).map_err(|_| invalid_cursor())? * 1_000;
        let created_at =
            Timestamp::from_timestamp(micros / 1_000_000, nanos).ok_or_else(invalid_cursor)?;
        if id.len() != 32 {
            return Err(invalid_cursor());
        }
        let id = Uuid::try_parse(id).map_err(|_| invalid_cursor())?;
        Ok(Self { created_at, id })
    }
}

/// Resuming needs the caller's freshly hashed plan to equal the stored one exactly (every
/// number, size and checksum, hence the file size), on a live `uploading` session at the
/// caller's revision. Filename and size alone never identify the file.
pub fn resume_check(
    upload: &CloudUpload,
    expired: bool,
    revision: i32,
    parts: &[DeclaredPart],
) -> Result<()> {
    if upload.state != UploadState::Uploading || upload.revision != revision {
        return Err(TransferError::conflict(
            "CLOUD_UPLOAD_CONFLICT",
            "Only the current revision of an uploading session can be resumed.",
        ));
    }
    if expired {
        return Err(TransferError::conflict(
            "CLOUD_UPLOAD_EXPIRED",
            "The upload session expired; abort it to release its quota.",
        ));
    }
    if upload.parts != parts {
        return Err(TransferError::conflict(
            "CLOUD_UPLOAD_FILE_MISMATCH",
            "The selected file does not match this upload session.",
        ));
    }
    Ok(())
}

fn bytes_i64(bytes: u64) -> Result<i64> {
    i64::try_from(bytes).map_err(|_| invalid_part())
}

impl TransferScope<'_> {
    async fn cloud_quota_exists(&mut self) -> Result<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM transfers.cloud_quotas WHERE organization_id = $1)",
        )
        .bind(self.organization_id)
        .fetch_one(&mut **self.tx.tx_mut())
        .await?)
    }

    /// Load this actor's session in this project (row, expired flag), or `None`.
    async fn cloud_upload_row(&mut self, id: Uuid) -> Result<Option<(CloudUpload, String, bool)>> {
        let row = sqlx::query(&format!(
            "SELECT {COLUMNS} FROM transfers.cloud_upload_sessions
             WHERE organization_id = $1 AND project_id = $2 AND id = $3
               AND actor_type = $4 AND actor_id = $5"
        ))
        .bind(self.organization_id)
        .bind(self.project_id)
        .bind(id)
        .bind(self.actor_type)
        .bind(self.actor_id)
        .fetch_optional(&mut **self.tx.tx_mut())
        .await?;
        row.map(|row| {
            Ok((
                upload_from_row(&row)?,
                col(&row, "request_fingerprint")?,
                col(&row, "expired")?,
            ))
        })
        .transpose()
    }

    /// Reserve the declared bytes and create a `pending` session, or replay an earlier one.
    pub async fn cloud_upload_begin(&mut self, request: &BeginUpload<'_>) -> Result<Begun> {
        self.authorize(true).await?;
        let total = bytes_i64(validate_plan(request.parts)?)?;
        if !valid_idempotency_key(request.idempotency_key) {
            return Err(TransferError::validation(
                "INVALID_IDEMPOTENCY_KEY",
                "Invalid idempotency key.",
            ));
        }
        if request.filename.is_empty()
            || request.filename.len() > 255
            || request.filename.contains('/')
            || request.filename.chars().any(char::is_control)
        {
            return Err(TransferError::validation(
                "INVALID_FILENAME",
                "Invalid filename.",
            ));
        }
        if !request
            .object_key
            .starts_with(&key_prefix(self.organization_id, self.project_id))
        {
            return Err(TransferError::validation(
                "INVALID_STORAGE_KEY",
                "Invalid storage key.",
            ));
        }
        if !(1..=MAX_SESSION_SECONDS).contains(&request.ttl_seconds) {
            return Err(TransferError::validation(
                "INVALID_UPLOAD_TTL",
                "Upload session lifetime is out of range.",
            ));
        }
        let fingerprint = request_fingerprint(request.filename, request.parts);
        let existing = sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM transfers.cloud_upload_sessions
             WHERE organization_id = $1 AND project_id = $2 AND actor_type = $3
               AND actor_id = $4 AND idempotency_key = $5",
        )
        .bind(self.organization_id)
        .bind(self.project_id)
        .bind(self.actor_type)
        .bind(self.actor_id)
        .bind(request.idempotency_key)
        .fetch_optional(&mut **self.tx.tx_mut())
        .await?;
        if let Some(id) = existing {
            let (upload, stored, _) = self.cloud_upload_row(id).await?.ok_or_else(not_found)?;
            if stored != fingerprint {
                return Err(TransferError::conflict(
                    "IDEMPOTENCY_KEY_REUSED",
                    "The idempotency key was already used for a different upload.",
                ));
            }
            return Ok(Begun::Replayed(upload));
        }
        // One conditional row update: atomic across every project of the organization.
        let reserved = sqlx::query(
            "UPDATE transfers.cloud_quotas
             SET reserved_bytes = reserved_bytes + $2, updated_at = clock_timestamp()
             WHERE organization_id = $1
               AND $2 <= limit_bytes - reserved_bytes - committed_bytes",
        )
        .bind(self.organization_id)
        .bind(total)
        .execute(&mut **self.tx.tx_mut())
        .await?
        .rows_affected();
        if reserved != 1 {
            return Err(if self.cloud_quota_exists().await? {
                TransferError::coded(
                    413,
                    "CLOUD_QUOTA_EXCEEDED",
                    "The organization cloud storage quota would be exceeded.",
                )
            } else {
                quota_disabled()
            });
        }
        let parts = serde_json::to_value(request.parts)
            .map_err(|_| TransferError::internal("cloud upload parts are not serializable"))?;
        let row = sqlx::query(&format!(
            "INSERT INTO transfers.cloud_upload_sessions (
                 id, organization_id, project_id, actor_type, actor_id, idempotency_key,
                 request_fingerprint, filename, object_key, declared_parts, total_bytes,
                 state, revision, expires_at, created_at, updated_at
             ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, 'pending', 1,
                       clock_timestamp() + make_interval(secs => $12), clock_timestamp(),
                       clock_timestamp())
             RETURNING {COLUMNS}"
        ))
        .bind(request.id)
        .bind(self.organization_id)
        .bind(self.project_id)
        .bind(self.actor_type)
        .bind(self.actor_id)
        .bind(request.idempotency_key)
        .bind(&fingerprint)
        .bind(request.filename)
        .bind(request.object_key)
        .bind(parts)
        .bind(total)
        .bind(request.ttl_seconds as f64)
        .fetch_one(&mut **self.tx.tx_mut())
        .await
        .map_err(|error| match &error {
            sqlx::Error::Database(db)
                if matches!(
                    db.constraint(),
                    Some("uq_cloud_upload_object_key" | "cloud_upload_sessions_pkey")
                ) =>
            {
                TransferError::conflict(
                    "OBJECT_KEY_EXISTS",
                    "The storage object already exists and is never overwritten.",
                )
            }
            _ => error.into(),
        })?;
        Ok(Begun::Created(upload_from_row(&row)?))
    }

    /// This actor's session in this project; other actors and tenants get 404.
    pub async fn cloud_upload(&mut self, id: Uuid) -> Result<CloudUpload> {
        self.authorize(false).await?;
        Ok(self.cloud_upload_row(id).await?.ok_or_else(not_found)?.0)
    }

    /// Compare-and-set one transition; a retry that already reached `to` is returned as is.
    #[allow(clippy::too_many_arguments)]
    async fn cloud_upload_transition(
        &mut self,
        id: Uuid,
        revision: i32,
        from: &[UploadState],
        to: UploadState,
        refuse_expired: bool,
        provider_upload_id: Option<&str>,
        etag: Option<&str>,
    ) -> Result<(CloudUpload, bool)> {
        self.authorize(true).await?;
        let from: Vec<&str> = from.iter().map(|state| state.as_str()).collect();
        let row = sqlx::query(&format!(
            "UPDATE transfers.cloud_upload_sessions
             SET state = $6, revision = revision + 1, updated_at = clock_timestamp(),
                 provider_upload_id = COALESCE($9, provider_upload_id),
                 committed_etag = COALESCE($10, committed_etag)
             WHERE organization_id = $1 AND project_id = $2 AND id = $3
               AND actor_type = $4 AND actor_id = $5 AND revision = $7
               AND state = ANY($8)
               AND (NOT $11 OR expires_at > clock_timestamp())
             RETURNING {COLUMNS}"
        ))
        .bind(self.organization_id)
        .bind(self.project_id)
        .bind(id)
        .bind(self.actor_type)
        .bind(self.actor_id)
        .bind(to.as_str())
        .bind(revision)
        .bind(&from)
        .bind(provider_upload_id)
        .bind(etag)
        .bind(refuse_expired)
        .fetch_optional(&mut **self.tx.tx_mut())
        .await?;
        if let Some(row) = row {
            return Ok((upload_from_row(&row)?, true));
        }
        let (current, _, expired) = self.cloud_upload_row(id).await?.ok_or_else(not_found)?;
        let same_upload_id =
            provider_upload_id.is_none_or(|id| current.provider_upload_id.as_deref() == Some(id));
        // A replay must carry the same verified ETag; a different one is a conflict.
        let same_etag = etag.is_none_or(|etag| current.committed_etag.as_deref() == Some(etag));
        if current.state == to && same_upload_id && same_etag {
            return Ok((current, false));
        }
        if refuse_expired && expired && from.contains(&current.state.as_str()) {
            return Err(TransferError::conflict(
                "CLOUD_UPLOAD_EXPIRED",
                "The upload session expired; abort it to release its quota.",
            ));
        }
        Err(TransferError::conflict(
            "CLOUD_UPLOAD_CONFLICT",
            "The upload session changed; reload it and retry.",
        ))
    }

    /// Fence the single provider CreateMultipartUpload: `pending` revision 1 (never attempted)
    /// becomes `pending` revision 2 (attempted, outcome unknown until `started`). Only one
    /// caller ever wins; a lost or repeated claim is a conflict, never a second attempt.
    pub async fn cloud_upload_claim_create(&mut self, id: Uuid) -> Result<CloudUpload> {
        let claim = self
            .cloud_upload_transition(
                id,
                1,
                &[UploadState::Pending],
                UploadState::Pending,
                true,
                None,
                None,
            )
            .await?;
        claimed(claim)
    }

    /// Fence the single provider CompleteMultipartUpload: `uploading -> completing`, won by
    /// exactly one caller (a replay that already reached `completing` is refused).
    pub async fn cloud_upload_claim_complete(
        &mut self,
        id: Uuid,
        revision: i32,
    ) -> Result<CloudUpload> {
        let claim = self
            .cloud_upload_transition(
                id,
                revision,
                &[UploadState::Uploading],
                UploadState::Completing,
                true,
                None,
                None,
            )
            .await?;
        claimed(claim)
    }

    /// `completing -> uploading` ONLY when the completion was refused before any provider
    /// mutation (read-only part verification failed); the upload can then be repaired.
    pub async fn cloud_upload_complete_rejected(
        &mut self,
        id: Uuid,
        revision: i32,
    ) -> Result<CloudUpload> {
        let (upload, _) = self
            .cloud_upload_transition(
                id,
                revision,
                &[UploadState::Completing],
                UploadState::Uploading,
                false,
                None,
                None,
            )
            .await?;
        Ok(upload)
    }

    /// `pending -> uploading` once the provider returned its upload ID.
    pub async fn cloud_upload_started(
        &mut self,
        id: Uuid,
        revision: i32,
        provider_upload_id: &str,
    ) -> Result<CloudUpload> {
        if provider_upload_id.is_empty() || provider_upload_id.len() > 1024 {
            return Err(TransferError::internal("invalid provider upload ID"));
        }
        let (upload, _) = self
            .cloud_upload_transition(
                id,
                revision,
                &[UploadState::Pending],
                UploadState::Uploading,
                true,
                Some(provider_upload_id),
                None,
            )
            .await?;
        Ok(upload)
    }

    /// `uploading -> completing` before asking the provider to complete (outcome unknown).
    pub async fn cloud_upload_completing(
        &mut self,
        id: Uuid,
        revision: i32,
    ) -> Result<CloudUpload> {
        let (upload, _) = self
            .cloud_upload_transition(
                id,
                revision,
                &[UploadState::Uploading],
                UploadState::Completing,
                true,
                None,
                None,
            )
            .await?;
        Ok(upload)
    }

    /// `completing -> committed` after the provider object was verified at the declared size.
    /// The bytes move from reserved to committed exactly once and stay charged.
    pub async fn cloud_upload_committed(
        &mut self,
        id: Uuid,
        revision: i32,
        verified_size: u64,
        etag: Option<&str>,
    ) -> Result<CloudUpload> {
        self.authorize(true).await?;
        let (current, _, _) = self.cloud_upload_row(id).await?.ok_or_else(not_found)?;
        if verified_size != current.total_bytes {
            return Err(TransferError::validation(
                "UPLOAD_INTEGRITY_FAILED",
                "Uploaded parts do not match the declared size or checksum.",
            ));
        }
        let (upload, changed) = self
            .cloud_upload_transition(
                id,
                revision,
                &[UploadState::Completing],
                UploadState::Committed,
                false,
                None,
                etag,
            )
            .await?;
        if changed {
            self.move_cloud_bytes(upload.total_bytes, true).await?;
        }
        Ok(upload)
    }

    /// `pending` (create never attempted) or `uploading` -> `aborting`. Bytes stay reserved
    /// until cleanup is verified. Refused while a provider create or completion outcome is
    /// unknown: aborting then could release bytes of an object or upload that exists.
    pub async fn cloud_upload_aborting(&mut self, id: Uuid, revision: i32) -> Result<CloudUpload> {
        self.authorize(true).await?;
        let (current, _, _) = self.cloud_upload_row(id).await?.ok_or_else(not_found)?;
        if create_attempted(&current) || current.state == UploadState::Completing {
            return Err(TransferError::conflict(
                "CLOUD_UPLOAD_OUTCOME_UNKNOWN",
                "A provider step has an unknown outcome; the session stays reserved for recovery.",
            ));
        }
        let (upload, _) = self
            .cloud_upload_transition(
                id,
                revision,
                &[UploadState::Pending, UploadState::Uploading],
                UploadState::Aborting,
                false,
                None,
                None,
            )
            .await?;
        Ok(upload)
    }

    /// `pending -> aborting -> released` in this transaction, freeing the reserved bytes.
    /// Call ONLY when no provider upload can exist: the create was never attempted
    /// (revision 1) or the provider definitively refused it (it answered with a denial).
    pub async fn cloud_upload_release_unstarted(
        &mut self,
        id: Uuid,
        revision: i32,
    ) -> Result<CloudUpload> {
        let claim = self
            .cloud_upload_transition(
                id,
                revision,
                &[UploadState::Pending],
                UploadState::Aborting,
                false,
                None,
                None,
            )
            .await?;
        let aborting = claimed(claim)?;
        self.cloud_upload_released(aborting.id, aborting.revision)
            .await
    }

    /// `aborting -> released`, freeing the reserved bytes. Call ONLY after the provider
    /// abort succeeded (or the upload is gone) AND a HEAD proved the object absent.
    pub async fn cloud_upload_released(&mut self, id: Uuid, revision: i32) -> Result<CloudUpload> {
        let (upload, changed) = self
            .cloud_upload_transition(
                id,
                revision,
                &[UploadState::Aborting],
                UploadState::Released,
                false,
                None,
                None,
            )
            .await?;
        if changed {
            self.move_cloud_bytes(upload.total_bytes, false).await?;
        }
        Ok(upload)
    }

    /// Reserved -> committed (`commit`) or reserved -> freed; a negative counter is refused.
    async fn move_cloud_bytes(&mut self, bytes: u64, commit: bool) -> Result<()> {
        let bytes = bytes_i64(bytes)?;
        let moved = sqlx::query(
            "UPDATE transfers.cloud_quotas
             SET reserved_bytes = reserved_bytes - $2,
                 committed_bytes = committed_bytes + CASE WHEN $3 THEN $2 ELSE 0 END,
                 updated_at = clock_timestamp()
             WHERE organization_id = $1 AND reserved_bytes >= $2",
        )
        .bind(self.organization_id)
        .bind(bytes)
        .bind(commit)
        .execute(&mut **self.tx.tx_mut())
        .await?
        .rows_affected();
        if moved != 1 {
            return Err(TransferError::internal(
                "cloud quota ledger does not hold the session's reserved bytes",
            ));
        }
        Ok(())
    }

    /// This actor's sessions in this project, newest first, one bounded page plus the cursor
    /// of the next one. Reads only ledger rows (never the bucket) and never the stored plan.
    /// Needs project read only: listing works without a quota row.
    pub async fn cloud_upload_list(
        &mut self,
        limit: u32,
        after: Option<ListCursor>,
    ) -> Result<(Vec<CloudUploadSummary>, Option<ListCursor>)> {
        self.authorize(false).await?;
        let limit = limit.clamp(1, MAX_LIST_LIMIT);
        let rows = sqlx::query(
            "SELECT id, filename, state, revision, total_bytes,
                    jsonb_array_length(declared_parts) AS part_count, expires_at, created_at
             FROM transfers.cloud_upload_sessions
             WHERE organization_id = $1 AND project_id = $2
               AND actor_type = $3 AND actor_id = $4
               AND ($5::timestamptz IS NULL OR (created_at, id) < ($5::timestamptz, $6::uuid))
             ORDER BY created_at DESC, id DESC
             LIMIT $7",
        )
        .bind(self.organization_id)
        .bind(self.project_id)
        .bind(self.actor_type)
        .bind(self.actor_id)
        .bind(after.map(|cursor| cursor.created_at))
        .bind(after.map(|cursor| cursor.id))
        .bind(i64::from(limit) + 1)
        .fetch_all(&mut **self.tx.tx_mut())
        .await?;
        let mut items = rows
            .iter()
            .map(|row| {
                let state: String = col(row, "state")?;
                let total: i64 = col(row, "total_bytes")?;
                let parts: i32 = col(row, "part_count")?;
                Ok(CloudUploadSummary {
                    id: col(row, "id")?,
                    filename: col(row, "filename")?,
                    state: UploadState::parse(&state)?,
                    revision: col(row, "revision")?,
                    total_bytes: u64::try_from(total)
                        .map_err(|_| TransferError::internal("negative cloud upload size"))?,
                    part_count: u32::try_from(parts)
                        .map_err(|_| TransferError::internal("negative cloud upload part count"))?,
                    expires_at: col(row, "expires_at")?,
                    created_at: col(row, "created_at")?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let next = if items.len() > limit as usize {
            items.truncate(limit as usize);
            items.last().map(|last| ListCursor {
                created_at: last.created_at,
                id: last.id,
            })
        } else {
            None
        };
        Ok((items, next))
    }

    /// Confirm that a re-selected file is exactly the one this session was planned for.
    /// Read-only: no reservation, no transition, no provider call.
    pub async fn cloud_upload_verify_resume(
        &mut self,
        id: Uuid,
        revision: i32,
        parts: &[DeclaredPart],
    ) -> Result<CloudUpload> {
        self.authorize(true).await?;
        let (upload, _, expired) = self.cloud_upload_row(id).await?.ok_or_else(not_found)?;
        resume_check(&upload, expired, revision, parts)?;
        Ok(upload)
    }

    /// (limit, reserved, committed) bytes of this organization, or `None` when disabled.
    pub async fn cloud_quota(&mut self) -> Result<Option<(i64, i64, i64)>> {
        self.authorize(false).await?;
        Ok(sqlx::query_as(
            "SELECT limit_bytes, reserved_bytes, committed_bytes
             FROM transfers.cloud_quotas WHERE organization_id = $1",
        )
        .bind(self.organization_id)
        .fetch_optional(&mut **self.tx.tx_mut())
        .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;

    fn sum(data: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(Sha256::digest(data))
    }

    fn part(number: u32, size: u64) -> DeclaredPart {
        DeclaredPart {
            number,
            size,
            checksum_sha256: sum(b"p"),
        }
    }

    #[test]
    fn list_cursor_round_trips_exact_microseconds_and_rejects_tampering() {
        let cursor = ListCursor {
            created_at: Timestamp::from_timestamp(1_796_515_199, 123_456_000).unwrap(),
            id: Uuid::from_u128(7),
        };
        let encoded = cursor.encode();
        assert_eq!(
            encoded,
            format!("1796515199123456.{}", Uuid::from_u128(7).simple())
        );
        assert_eq!(ListCursor::decode(&encoded).unwrap(), cursor);
        for bad in [
            "",
            "1.2",
            "-1.00000000000000000000000000000007",
            "x.00000000000000000000000000000007",
            "99999999999999999999.00000000000000000000000000000007",
            "1796515199123456",
            "1796515199123456.00000000-0000-0000-0000-000000000007",
            "1796515199123456.0000000000000000000000000000000g",
        ] {
            assert!(ListCursor::decode(bad).is_err(), "{bad}");
        }
    }

    fn uploading(parts: Vec<DeclaredPart>) -> CloudUpload {
        CloudUpload {
            id: Uuid::nil(),
            filename: "a.tif".into(),
            object_key: String::new(),
            total_bytes: parts.iter().map(|part| part.size).sum(),
            parts,
            provider_upload_id: Some("u".into()),
            committed_etag: None,
            state: UploadState::Uploading,
            revision: 3,
            expires_at: Timestamp::now(),
            created_at: Timestamp::now(),
        }
    }

    #[test]
    fn resume_needs_the_exact_plan_on_a_live_current_uploading_session() {
        let plan = vec![part(1, MIN_PART_BYTES), part(2, 10)];
        let upload = uploading(plan.clone());
        assert!(resume_check(&upload, false, 3, &plan).is_ok());
        let code = |result: Result<()>| match result {
            Err(TransferError::Coded { code, .. }) => code,
            other => panic!("{other:?}"),
        };
        // Same file name and total size but one different checksum is another file.
        let mut other = plan.clone();
        other[1].checksum_sha256 = sum(b"q");
        assert_eq!(
            code(resume_check(&upload, false, 3, &other)),
            "CLOUD_UPLOAD_FILE_MISMATCH"
        );
        assert_eq!(
            code(resume_check(&upload, false, 3, &plan[..1])),
            "CLOUD_UPLOAD_FILE_MISMATCH"
        );
        assert_eq!(
            code(resume_check(&upload, false, 2, &plan)),
            "CLOUD_UPLOAD_CONFLICT"
        );
        assert_eq!(
            code(resume_check(&upload, true, 3, &plan)),
            "CLOUD_UPLOAD_EXPIRED"
        );
        for state in [
            UploadState::Pending,
            UploadState::Completing,
            UploadState::Committed,
            UploadState::Aborting,
            UploadState::Released,
        ] {
            let session = CloudUpload {
                state,
                ..upload.clone()
            };
            assert_eq!(
                code(resume_check(&session, false, 3, &plan)),
                "CLOUD_UPLOAD_CONFLICT"
            );
        }
    }

    #[test]
    fn summaries_flag_unknown_outcomes_without_storage_internals() {
        let upload = uploading(vec![part(1, 10)]);
        let summary = CloudUploadSummary::from(&upload);
        assert_eq!(summary.part_count, 1);
        assert!(!summary.provider_outcome_unknown());
        let completing = CloudUploadSummary {
            state: UploadState::Completing,
            ..summary.clone()
        };
        assert!(completing.provider_outcome_unknown());
        let create = CloudUploadSummary {
            state: UploadState::Pending,
            revision: 2,
            ..summary.clone()
        };
        assert!(create.provider_outcome_unknown());
        let fresh = CloudUploadSummary {
            state: UploadState::Pending,
            revision: 1,
            ..summary
        };
        assert!(!fresh.provider_outcome_unknown());
    }

    #[test]
    fn plan_totals_bytes_and_enforces_part_limits() {
        assert_eq!(
            validate_plan(&[part(1, MIN_PART_BYTES), part(2, 10)]).unwrap(),
            MIN_PART_BYTES + 10
        );
        assert_eq!(validate_plan(&[part(1, 1)]).unwrap(), 1);
        assert!(validate_plan(&[]).is_err());
        assert!(validate_plan(&[part(1, 10), part(2, 10)]).is_err());
        assert!(validate_plan(&[part(2, MIN_PART_BYTES), part(1, 10)]).is_err());
        assert!(validate_plan(&[part(1, MIN_PART_BYTES), part(1, 10)]).is_err());
        assert!(validate_plan(&[part(0, 1)]).is_err());
        assert!(validate_plan(&[part(MAX_PART_NUMBER + 1, 1)]).is_err());
        assert!(validate_plan(&[part(1, MAX_PART_BYTES + 1)]).is_err());
        assert!(validate_plan(&[part(1, 0)]).is_err());
        let mut bad = part(1, 1);
        bad.checksum_sha256 = "AAAA".into();
        assert!(validate_plan(&[bad]).is_err());
    }

    #[test]
    fn declared_parts_round_trip_and_reject_unknown_fields() {
        let parts = vec![part(1, MIN_PART_BYTES), part(2, 3)];
        let value = serde_json::to_value(&parts).unwrap();
        assert_eq!(
            serde_json::from_value::<Vec<DeclaredPart>>(value).unwrap(),
            parts
        );
        let extra = json!([{ "number": 1, "size": 1, "checksum_sha256": sum(b"x"), "x": 1 }]);
        assert!(serde_json::from_value::<Vec<DeclaredPart>>(extra).is_err());
    }

    #[test]
    fn fingerprint_binds_filename_and_exact_parts() {
        let parts = [part(1, MIN_PART_BYTES), part(2, 3)];
        let base = request_fingerprint("ortho.tif", &parts);
        assert_eq!(base.len(), 64);
        assert_eq!(base, request_fingerprint("ortho.tif", &parts));
        assert_ne!(base, request_fingerprint("other.tif", &parts));
        assert_ne!(
            base,
            request_fingerprint("ortho.tif", &[part(1, MIN_PART_BYTES), part(2, 4)])
        );
        let mut changed = parts.clone();
        changed[1].checksum_sha256 = sum(b"q");
        assert_ne!(base, request_fingerprint("ortho.tif", &changed));
    }

    #[test]
    fn idempotency_keys_and_states_are_strict() {
        assert!(valid_idempotency_key("a-b_c.d:1"));
        assert!(!valid_idempotency_key(""));
        assert!(!valid_idempotency_key(&"a".repeat(129)));
        assert!(!valid_idempotency_key("a b"));
        assert!(!valid_idempotency_key("a/b"));
        for state in [
            UploadState::Pending,
            UploadState::Uploading,
            UploadState::Completing,
            UploadState::Committed,
            UploadState::Aborting,
            UploadState::Released,
        ] {
            assert_eq!(UploadState::parse(state.as_str()).unwrap(), state);
        }
        assert!(UploadState::parse("done").is_err());
    }

    #[test]
    fn key_prefix_is_the_object_store_tenant_layout() {
        let (org, project) = (Uuid::from_u128(1), Uuid::from_u128(2));
        assert_eq!(
            key_prefix(org, project),
            "orgs/00000000000000000000000000000001/projects/00000000000000000000000000000002/"
        );
    }
}
