-- revision: 0067_data_branches
-- down_revision: 0066_region_management
-- Draft converted from versions/0067_data_branches.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
CREATE TABLE editing.data_branches (
        organization_id uuid NOT NULL, project_id uuid NOT NULL, id uuid NOT NULL,
        source_id uuid NOT NULL, name varchar(160) NOT NULL,
        base_content_revision varchar(64) NOT NULL, base_schema_revision varchar(64),
        status varchar(16) NOT NULL DEFAULT 'open',
        operations jsonb NOT NULL DEFAULT '[]'::jsonb,
        draft_revision integer NOT NULL DEFAULT 1,
        created_by uuid NOT NULL, created_by_display varchar(200) NOT NULL,
        created_at timestamptz NOT NULL DEFAULT now(),
        updated_at timestamptz NOT NULL DEFAULT now(),
        merged_changeset_id uuid, merged_by uuid, merged_at timestamptz, closed_at timestamptz,
        PRIMARY KEY(organization_id,project_id,id),
        FOREIGN KEY(organization_id,project_id,source_id)
          REFERENCES spatial.data_sources(organization_id,project_id,id),
        CHECK(status IN ('open','merged','closed')),
        CHECK(jsonb_typeof(operations)='array' AND jsonb_array_length(operations) <= 2000),
        CHECK(draft_revision >= 1),
        CHECK((status='merged') = (merged_changeset_id IS NOT NULL))
      );
      CREATE INDEX ix_data_branches_source
        ON editing.data_branches(organization_id,project_id,source_id,status);

ALTER TABLE editing.data_branches ENABLE ROW LEVEL SECURITY;

ALTER TABLE editing.data_branches FORCE ROW LEVEL SECURITY;

CREATE POLICY data_branches_tenant ON editing.data_branches FOR ALL TO openvietgis_runtime USING(organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid) WITH CHECK(organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid);

GRANT SELECT,INSERT,UPDATE ON editing.data_branches TO openvietgis_runtime;
