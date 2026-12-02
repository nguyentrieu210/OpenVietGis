-- revision: 0071_region_history_fork_lineage
-- down_revision: 0070_branch_crs_epoch
-- Draft converted from versions/0071_region_history_fork_lineage.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
CREATE TABLE gis_access.region_revisions (
        organization_id uuid NOT NULL, project_id uuid NOT NULL, region_id uuid NOT NULL,
        change_id uuid NOT NULL,
        boundary_revision integer NOT NULL,
        name varchar(160) NOT NULL,
        boundary geometry(MultiPolygon,4326) NOT NULL,
        valid_from timestamptz, valid_until timestamptz,
        status varchar(16) NOT NULL,
        replaced_by uuid NOT NULL, replaced_at timestamptz NOT NULL DEFAULT clock_timestamp(),
        PRIMARY KEY(organization_id,project_id,change_id),
        FOREIGN KEY(organization_id,project_id,region_id)
          REFERENCES gis_access.regions(organization_id,project_id,id) ON DELETE CASCADE,
        CHECK(boundary_revision >= 1)
      );
      CREATE INDEX ix_gis_region_revisions_region
        ON gis_access.region_revisions(organization_id,project_id,region_id,replaced_at DESC);

ALTER TABLE gis_access.region_revisions ENABLE ROW LEVEL SECURITY;

ALTER TABLE gis_access.region_revisions FORCE ROW LEVEL SECURITY;

CREATE POLICY region_revisions_tenant ON gis_access.region_revisions FOR ALL TO openvietgis_runtime USING(organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid) WITH CHECK(organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid);

GRANT SELECT,INSERT ON gis_access.region_revisions TO openvietgis_runtime;

-- The only unnamed single-column CHECK on relation, so PostgreSQL named it after the column.

ALTER TABLE workspace.project_lineage
        DROP CONSTRAINT project_lineage_relation_check,
        ADD CONSTRAINT ck_project_lineage_relation
          CHECK(relation IN ('publish','clone','fork'));
