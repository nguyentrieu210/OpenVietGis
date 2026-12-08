-- revision: 0078_cloud_upload_sessions
-- down_revision: 0077_native_identity
-- ADR-010 cloud object storage ledger: a server-managed organization byte quota and durable
-- multipart upload sessions. Bytes are reserved atomically on the organization counter row,
-- never summed through project-filtered RLS. A missing quota row means cloud storage is
-- disabled for that organization (fail closed). Limits are set by the owner role only.
CREATE TABLE transfers.cloud_quotas (
            organization_id uuid PRIMARY KEY,
            limit_bytes bigint NOT NULL,
            reserved_bytes bigint NOT NULL DEFAULT 0,
            committed_bytes bigint NOT NULL DEFAULT 0,
            updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
            CONSTRAINT fk_cloud_quota_organization FOREIGN KEY (organization_id)
                REFERENCES org.organizations (id) ON DELETE RESTRICT,
            CONSTRAINT ck_cloud_quota_bytes CHECK (
                limit_bytes >= 0 AND reserved_bytes >= 0 AND committed_bytes >= 0
            )
        );

CREATE TABLE transfers.cloud_upload_sessions (
            id uuid PRIMARY KEY,
            organization_id uuid NOT NULL,
            project_id uuid NOT NULL,
            actor_type varchar(32) NOT NULL,
            actor_id uuid NOT NULL,
            idempotency_key varchar(128) NOT NULL,
            request_fingerprint varchar(64) NOT NULL,
            filename varchar(255) NOT NULL,
            object_key varchar(255) NOT NULL,
            declared_parts jsonb NOT NULL,
            total_bytes bigint NOT NULL,
            provider_upload_id varchar(1024),
            committed_etag varchar(1024),
            state varchar(16) NOT NULL,
            revision integer NOT NULL,
            expires_at timestamptz NOT NULL,
            created_at timestamptz NOT NULL,
            updated_at timestamptz NOT NULL,
            CONSTRAINT uq_cloud_upload_scope UNIQUE (organization_id, project_id, id),
            CONSTRAINT uq_cloud_upload_idempotency
                UNIQUE (organization_id, project_id, actor_type, actor_id, idempotency_key),
            CONSTRAINT uq_cloud_upload_object_key UNIQUE (object_key),
            CONSTRAINT fk_cloud_upload_project FOREIGN KEY (organization_id, project_id)
                REFERENCES workspace.projects (organization_id, id) ON DELETE RESTRICT,
            CONSTRAINT fk_cloud_upload_quota FOREIGN KEY (organization_id)
                REFERENCES transfers.cloud_quotas (organization_id) ON DELETE RESTRICT,
            CONSTRAINT ck_cloud_upload_actor CHECK (actor_type IN ('human', 'service_principal')),
            CONSTRAINT ck_cloud_upload_idempotency_key CHECK (
                idempotency_key ~ '^[A-Za-z0-9._:-]{1,128}$'
            ),
            CONSTRAINT ck_cloud_upload_fingerprint CHECK (request_fingerprint ~ '^[a-f0-9]{64}$'),
            CONSTRAINT ck_cloud_upload_filename CHECK (
                length(filename) >= 1 AND position('/' IN filename) = 0
            ),
            -- The key always lives under this row's own organization and project.
            CONSTRAINT ck_cloud_upload_object_key CHECK (
                object_key ~ '^[a-z0-9][a-z0-9/_.-]{0,199}$'
                AND object_key !~ '(^|/)\.\.(/|$)'
                AND starts_with(object_key, 'orgs/' || replace(organization_id::text, '-', '')
                    || '/projects/' || replace(project_id::text, '-', '') || '/')
            ),
            CONSTRAINT ck_cloud_upload_parts CHECK (
                jsonb_typeof(declared_parts) = 'array'
                AND jsonb_array_length(declared_parts) BETWEEN 1 AND 10000
            ),
            CONSTRAINT ck_cloud_upload_total CHECK (total_bytes > 0),
            CONSTRAINT ck_cloud_upload_state CHECK (
                state IN ('pending', 'uploading', 'completing', 'committed', 'aborting', 'released')
            ),
            CONSTRAINT ck_cloud_upload_provider_id CHECK (
                state IN ('pending', 'aborting', 'released') OR provider_upload_id IS NOT NULL
            ),
            CONSTRAINT ck_cloud_upload_revision CHECK (revision >= 1)
        );

CREATE INDEX ix_cloud_upload_open_expiry
        ON transfers.cloud_upload_sessions (organization_id, project_id, expires_at)
        WHERE state NOT IN ('committed', 'released');

ALTER TABLE transfers.cloud_quotas ENABLE ROW LEVEL SECURITY;

ALTER TABLE transfers.cloud_quotas FORCE ROW LEVEL SECURITY;

CREATE POLICY cloud_quotas_organization_scope ON transfers.cloud_quotas
        FOR ALL TO openvietgis_runtime
        USING (organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid)
        WITH CHECK (organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid);

-- The runtime only moves bytes between reserved and committed; it never sets limits.
GRANT SELECT ON transfers.cloud_quotas TO openvietgis_runtime;

GRANT UPDATE (reserved_bytes, committed_bytes, updated_at) ON transfers.cloud_quotas
        TO openvietgis_runtime;

ALTER TABLE transfers.cloud_upload_sessions ENABLE ROW LEVEL SECURITY;

ALTER TABLE transfers.cloud_upload_sessions FORCE ROW LEVEL SECURITY;

CREATE POLICY cloud_upload_sessions_project_scope ON transfers.cloud_upload_sessions
        FOR ALL TO openvietgis_runtime
        USING (
            organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid
            AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
            AND NOT gis_access.scoped(organization_id, project_id)
        )
        WITH CHECK (
            organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid
            AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
            AND NOT gis_access.scoped(organization_id, project_id)
        );

-- Sessions are an audit ledger: no DELETE, and identity/scope/plan columns are immutable.
GRANT SELECT, INSERT ON transfers.cloud_upload_sessions TO openvietgis_runtime;

GRANT UPDATE (provider_upload_id, committed_etag, state, revision, updated_at)
        ON transfers.cloud_upload_sessions TO openvietgis_runtime;
