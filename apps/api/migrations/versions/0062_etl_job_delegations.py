"""Job-scoped deferred import delegation records; no credential secret storage."""

from alembic import op

revision = "0062_etl_job_delegations"
down_revision = "0061_plugin_license_grants"
branch_labels = None
depends_on = None


def upgrade():
    op.execute(
        """
      CREATE TABLE transfers.import_delegations (
        organization_id uuid NOT NULL, project_id uuid NOT NULL, grant_id uuid NOT NULL,
        job_id uuid NOT NULL, operation_id uuid NOT NULL, source_asset_id uuid NOT NULL,
        source_sha256 varchar(64) NOT NULL CHECK(source_sha256 ~ '^[a-f0-9]{64}$'),
        request_fingerprint varchar(64) NOT NULL CHECK(request_fingerprint ~ '^[a-f0-9]{64}$'),
        inspection_fingerprint varchar(64) NOT NULL CHECK(inspection_fingerprint ~ """
        """'^[a-f0-9]{64}$'),
        grantor_user_id uuid NOT NULL, principal_id uuid NOT NULL, credential_id uuid NOT NULL,
        issued_at timestamptz NOT NULL, not_before timestamptz NOT NULL, expires_at """
        """timestamptz NOT NULL,
        max_attempt integer NOT NULL CHECK(max_attempt BETWEEN 1 AND 5),
        PRIMARY KEY(organization_id,project_id,grant_id),
        FOREIGN KEY(organization_id,project_id,job_id) REFERENCES """
        """transfers.jobs(organization_id,project_id,id) ON DELETE RESTRICT,
        FOREIGN KEY(organization_id,project_id,source_asset_id) REFERENCES """
        """transfers.source_assets(organization_id,project_id,id) ON DELETE RESTRICT,
        FOREIGN KEY(organization_id,principal_id) REFERENCES """
        """org.service_principals(organization_id,id) ON DELETE RESTRICT,
        FOREIGN KEY(organization_id,credential_id) REFERENCES """
        """org.service_credentials(organization_id,id) ON DELETE RESTRICT,
        CHECK(issued_at<=not_before AND not_before<=issued_at+interval '720 hours'
          AND not_before<expires_at AND expires_at<=not_before+interval '24 hours')
      );
      CREATE INDEX import_delegations_job ON """
        """transfers.import_delegations(organization_id,project_id,job_id);
      CREATE TABLE transfers.import_delegation_revocations (
        organization_id uuid NOT NULL,project_id uuid NOT NULL,grant_id uuid NOT NULL,
        revoked_by uuid NOT NULL,revoked_at timestamptz NOT NULL DEFAULT clock_timestamp(),
        PRIMARY KEY(organization_id,project_id,grant_id),
        FOREIGN KEY(organization_id,project_id,grant_id)
          REFERENCES """
        """transfers.import_delegations(organization_id,project_id,grant_id) ON DELETE RESTRICT
      );
      ALTER TABLE transfers.import_delegations ENABLE ROW LEVEL SECURITY;
      ALTER TABLE transfers.import_delegations FORCE ROW LEVEL SECURITY;
      ALTER TABLE transfers.import_delegation_revocations ENABLE ROW LEVEL SECURITY;
      ALTER TABLE transfers.import_delegation_revocations FORCE ROW LEVEL SECURITY;
      CREATE POLICY delegation_read ON transfers.import_delegations FOR SELECT TO """
        """openvietgis_runtime USING (
        organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
        AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
        AND NULLIF(current_setting('openvietgis.actor_user_id',true),'') IS NOT NULL
        AND NOT gis_access.scoped(organization_id,project_id)
      );
      CREATE POLICY delegation_insert ON transfers.import_delegations FOR INSERT TO """
        """openvietgis_runtime WITH CHECK (
        organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
        AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
        AND grantor_user_id=NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid
        AND NOT gis_access.scoped(organization_id,project_id)
      );
      CREATE POLICY delegation_revocation_read ON """
        """transfers.import_delegation_revocations FOR SELECT TO openvietgis_runtime USING (
        organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
        AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
        AND NULLIF(current_setting('openvietgis.actor_user_id',true),'') IS NOT NULL
        AND NOT gis_access.scoped(organization_id,project_id)
      );
      CREATE POLICY delegation_revocation_insert ON """
        """transfers.import_delegation_revocations FOR INSERT TO openvietgis_runtime WITH CHECK (
        organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
        AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
        AND revoked_by=NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid
        AND NOT gis_access.scoped(organization_id,project_id)
      );
      GRANT SELECT,INSERT ON """
        """transfers.import_delegations,
        transfers.import_delegation_revocations TO openvietgis_runtime;
    """
    )


def downgrade():
    op.execute("ALTER TABLE transfers.import_delegations NO FORCE ROW LEVEL SECURITY")
    op.execute("ALTER TABLE transfers.import_delegation_revocations NO FORCE ROW LEVEL SECURITY")
    if (
        op.get_bind()
        .exec_driver_sql("SELECT EXISTS(SELECT 1 FROM transfers.import_delegations)")
        .scalar()
    ):
        raise RuntimeError("Archive ETL delegation history before downgrade")
    op.execute("DROP TABLE transfers.import_delegation_revocations")
    op.execute("DROP TABLE transfers.import_delegations")
