//! Human-managed immutable delegation intents. These records DO NOT enable
//! service execution. RLS deliberately denies service access in this revision.
use super::{delegation::ImportDelegation, now_micros, Job, Result, TransferError, TransferScope};
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use uuid::Uuid;

impl TransferScope<'_> {
    async fn require_delegation_manager(&mut self) -> Result<()> {
        self.authorize(true).await?;
        let safe: bool = sqlx::query_scalar(
            "SELECT current_user='openvietgis_runtime'
          AND row_security_active('transfers.import_delegations'::regclass)
          AND row_security_active('transfers.import_delegation_revocations'::regclass)",
        )
        .fetch_one(&mut **self.tx.tx_mut())
        .await?;
        if !safe {
            return Err(TransferError::internal(
                "delegation requires forced runtime RLS",
            ));
        }
        let ok:bool=sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM org.organization_memberships m
             JOIN workspace.projects p ON p.organization_id=m.organization_id AND p.id=$3
             WHERE m.organization_id=$1 AND m.user_id=$2 AND m.status='active'
               AND (m.role IN ('owner','admin') OR EXISTS (
                 SELECT 1 FROM org.resource_grants g
                 WHERE g.organization_id=m.organization_id AND g.membership_id=m.id
                 AND g.subject_kind='membership' AND g.revoked_at IS NULL AND g.role='manager'
                 AND (g.scope_kind='organization' OR (g.scope_kind='workspace' AND g.workspace_id=p.workspace_id)
                 OR (g.scope_kind='project' AND g.project_id=p.id)))))")
          .bind(self.organization_id).bind(self.actor_id).bind(self.project_id)
          .fetch_one(&mut **self.tx.tx_mut()).await?;
        if !ok {
            return Err(TransferError::detail(
                403,
                "missing permission: project.manage",
            ));
        }
        Ok(())
    }
    pub async fn prepare_import_delegation(
        &mut self,
        job: &Job,
        principal: Uuid,
        credential: Uuid,
        expires: DateTime<Utc>,
        max_attempt: i32,
        grant_id: Uuid,
    ) -> Result<Value> {
        self.require_delegation_manager().await?;
        let bad = || {
            TransferError::validation("INVALID_ETL_DELEGATION","A future queued import with unchanged inspection and an eligible named service credential is required.")
        };
        if job.kind != "import"
            || job.status != "queued"
            || job.attempt_count != 0
            || job.wire["organization_id"] != json!(self.organization_id)
            || job.wire["project_id"] != json!(self.project_id)
        {
            return Err(bad());
        }
        let asset_id = job.source_asset_id.ok_or_else(bad)?;
        let asset = self.get_source_asset(asset_id).await?.ok_or_else(bad)?;
        let due: DateTime<Utc> = job.options["scheduled_at"]
            .as_str()
            .ok_or_else(bad)?
            .parse()
            .map_err(|_| bad())?;
        let operation = job.wire["operation_id"]
            .as_str()
            .and_then(|s| Uuid::parse_str(s).ok())
            .ok_or_else(bad)?;
        let inspection = job.wire["inspection_report"]["inspection_fingerprint"]
            .as_str()
            .ok_or_else(bad)?
            .to_owned();
        let g = ImportDelegation {
            grant_id,
            organization_id: self.organization_id,
            project_id: self.project_id,
            job_id: job.id,
            operation_id: operation,
            source_asset_id: asset_id,
            source_sha256: asset.sha256,
            request_fingerprint: job.request_fingerprint.clone(),
            inspection_fingerprint: inspection,
            grantor_user_id: self.actor_id,
            principal_id: principal,
            credential_id: credential,
            issued_at: now_micros(),
            not_before: due,
            expires_at: expires,
            max_attempt,
        };
        // Org/project write locks held by TransferScope serialize human issuance/revocation.
        let existing: Option<Value> = sqlx::query_scalar(
            "SELECT jsonb_build_object('grant',to_jsonb(d),'revoked_at',r.revoked_at,'execution_supported',false)
            FROM transfers.import_delegations d LEFT JOIN transfers.import_delegation_revocations r
            ON r.organization_id=d.organization_id AND r.project_id=d.project_id AND r.grant_id=d.grant_id
            WHERE d.organization_id=$1 AND d.project_id=$2 AND d.grant_id=$3",
        )
        .bind(self.organization_id)
        .bind(self.project_id)
        .bind(grant_id)
        .fetch_optional(&mut **self.tx.tx_mut())
        .await?;
        if let Some(existing) = existing {
            let old: ImportDelegation = serde_json::from_value(existing["grant"].clone())
                .map_err(|_| TransferError::internal("invalid stored delegation"))?;
            let mut replay = g.clone();
            replay.issued_at = old.issued_at;
            if replay != old {
                return Err(TransferError::conflict(
                    "DELEGATION_INTENT_CONFLICT",
                    "Grant ID already used for another intent.",
                ));
            }
            return Ok(existing);
        }
        if !g.valid() || g.not_before <= g.issued_at {
            return Err(bad());
        }
        // Require an active credential with actual project edit authorization.
        // No token secret is read or returned.
        let service_ok:bool=sqlx::query_scalar(
          "SELECT EXISTS(SELECT 1 FROM org.service_credentials c
           JOIN org.service_principals s ON s.organization_id=c.organization_id AND s.id=c.service_principal_id
           JOIN org.resource_grants g ON g.organization_id=s.organization_id AND g.service_principal_id=s.id
           JOIN workspace.projects p ON p.organization_id=s.organization_id AND p.id=$4
           WHERE c.organization_id=$1 AND s.id=$2 AND c.id=$3 AND c.revoked_at IS NULL
           AND (c.expires_at IS NULL OR c.expires_at>=$5)
           AND s.status='active' AND s.revoked_at IS NULL AND g.revoked_at IS NULL
           AND g.subject_kind='service_principal' AND g.role IN ('manager','editor','contributor')
           AND (c.permission_ceiling IS NULL OR ('project.edit'=ANY(c.permission_ceiling) AND 'project.read'=ANY(c.permission_ceiling)))
           AND (g.scope_kind='organization' OR (g.scope_kind='workspace' AND g.workspace_id=p.workspace_id)
           OR (g.scope_kind='project' AND g.project_id=p.id)))")
          .bind(self.organization_id).bind(principal).bind(credential).bind(self.project_id).bind(expires)
          .fetch_one(&mut **self.tx.tx_mut()).await?;
        if !service_ok {
            return Err(bad());
        }
        let outstanding:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM transfers.import_delegations d
          WHERE d.organization_id=$1 AND d.project_id=$2 AND d.job_id=$3 AND d.expires_at>clock_timestamp()
          AND NOT EXISTS(SELECT 1 FROM transfers.import_delegation_revocations r WHERE
          r.organization_id=d.organization_id AND r.project_id=d.project_id AND r.grant_id=d.grant_id))")
          .bind(self.organization_id).bind(self.project_id).bind(job.id).fetch_one(&mut **self.tx.tx_mut()).await?;
        if outstanding {
            return Err(TransferError::conflict(
                "DELEGATION_ALREADY_PREPARED",
                "Revoke the earlier intent before preparing another.",
            ));
        }
        sqlx::query("INSERT INTO transfers.import_delegations(organization_id,project_id,grant_id,job_id,operation_id,
          source_asset_id,source_sha256,request_fingerprint,inspection_fingerprint,grantor_user_id,principal_id,credential_id,
          issued_at,not_before,expires_at,max_attempt) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16)")
          .bind(g.organization_id).bind(g.project_id).bind(g.grant_id).bind(g.job_id).bind(g.operation_id)
          .bind(g.source_asset_id).bind(&g.source_sha256).bind(&g.request_fingerprint).bind(&g.inspection_fingerprint)
          .bind(g.grantor_user_id).bind(g.principal_id).bind(g.credential_id).bind(g.issued_at).bind(g.not_before)
          .bind(g.expires_at).bind(g.max_attempt).execute(&mut **self.tx.tx_mut()).await?;
        self.audit(
            "transfers.delegation.prepare",
            "import_delegation",
            g.grant_id,
            g.issued_at,
            json!({"project_id":g.project_id,"job_id":g.job_id,"execution_supported":false}),
        )
        .await?;
        Ok(json!({"grant":g,"revoked_at":null,"execution_supported":false}))
    }
    pub async fn list_import_delegations(&mut self, job_id: Uuid) -> Result<Value> {
        self.require_delegation_manager().await?;
        let rows:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('grant',to_jsonb(d),'revoked_at',r.revoked_at,'execution_supported',false)
          FROM transfers.import_delegations d LEFT JOIN transfers.import_delegation_revocations r
          ON r.organization_id=d.organization_id AND r.project_id=d.project_id AND r.grant_id=d.grant_id
          WHERE d.organization_id=$1 AND d.project_id=$2 AND d.job_id=$3 ORDER BY d.issued_at DESC,d.grant_id LIMIT 100")
          .bind(self.organization_id).bind(self.project_id).bind(job_id).fetch_all(&mut **self.tx.tx_mut()).await?;
        Ok(json!({"items":rows,"execution_supported":false}))
    }
    pub async fn revoke_import_delegation(
        &mut self,
        job_id: Uuid,
        grant_id: Uuid,
    ) -> Result<Value> {
        self.require_delegation_manager().await?;
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM transfers.import_delegations WHERE
           organization_id=$1 AND project_id=$2 AND job_id=$3 AND grant_id=$4)",
        )
        .bind(self.organization_id)
        .bind(self.project_id)
        .bind(job_id)
        .bind(grant_id)
        .fetch_one(&mut **self.tx.tx_mut())
        .await?;
        if !exists {
            return Err(TransferError::not_found("Delegation not found."));
        }
        let now = now_micros();
        let n=sqlx::query("INSERT INTO transfers.import_delegation_revocations(organization_id,project_id,grant_id,revoked_by,revoked_at)
          VALUES($1,$2,$3,$4,$5) ON CONFLICT(organization_id,project_id,grant_id) DO NOTHING")
          .bind(self.organization_id).bind(self.project_id).bind(grant_id).bind(self.actor_id).bind(now)
          .execute(&mut **self.tx.tx_mut()).await?.rows_affected();
        if n == 1 {
            self.audit(
                "transfers.delegation.revoke",
                "import_delegation",
                grant_id,
                now,
                json!({"project_id":self.project_id,"job_id":job_id}),
            )
            .await?;
        }
        Ok(json!({"grant_id":grant_id,"revoked":true,"execution_supported":false}))
    }
}
