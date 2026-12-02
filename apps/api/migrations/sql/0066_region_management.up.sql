-- revision: 0066_region_management
-- down_revision: 0065_navigation_bookmarks
-- Draft converted from versions/0066_region_management.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
CREATE TABLE gis_access.regions (
        organization_id uuid NOT NULL, project_id uuid NOT NULL, id uuid NOT NULL,
        code varchar(64) NOT NULL, name varchar(160) NOT NULL,
        boundary geometry(MultiPolygon,4326) NOT NULL,
        boundary_revision integer NOT NULL DEFAULT 1,
        status varchar(16) NOT NULL DEFAULT 'active',
        valid_from timestamptz, valid_until timestamptz,
        created_by uuid NOT NULL, created_at timestamptz NOT NULL DEFAULT now(),
        updated_at timestamptz NOT NULL DEFAULT now(),
        PRIMARY KEY(organization_id,project_id,id),
        UNIQUE(organization_id,project_id,code),
        FOREIGN KEY(organization_id,project_id)
          REFERENCES workspace.projects(organization_id,id) ON DELETE CASCADE,
        CHECK(status IN ('active','archived')),
        CHECK(boundary_revision >= 1),
        CHECK(ST_IsValid(boundary) AND NOT ST_IsEmpty(boundary)),
        CHECK(valid_until IS NULL OR valid_from IS NULL OR valid_until > valid_from)
      );
      CREATE INDEX ix_gis_regions_boundary ON gis_access.regions USING gist(boundary);
      CREATE TABLE gis_access.region_assignments (
        organization_id uuid NOT NULL, project_id uuid NOT NULL, id uuid NOT NULL,
        region_id uuid NOT NULL, user_id uuid, group_id uuid,
        valid_from timestamptz, valid_until timestamptz,
        created_by uuid NOT NULL, created_at timestamptz NOT NULL DEFAULT now(),
        revoked_at timestamptz, revoked_by uuid,
        PRIMARY KEY(organization_id,project_id,id),
        FOREIGN KEY(organization_id,project_id,region_id)
          REFERENCES gis_access.regions(organization_id,project_id,id) ON DELETE CASCADE,
        FOREIGN KEY(organization_id,user_id)
          REFERENCES org.organization_memberships(organization_id,user_id) ON DELETE CASCADE,
        FOREIGN KEY(organization_id,project_id,group_id)
          REFERENCES gis_access.groups(organization_id,project_id,id) ON DELETE CASCADE,
        CHECK((user_id IS NOT NULL) <> (group_id IS NOT NULL)),
        CHECK(valid_until IS NULL OR valid_from IS NULL OR valid_until > valid_from)
      );
      CREATE INDEX ix_gis_region_assignments_region
        ON gis_access.region_assignments(organization_id,project_id,region_id)
        WHERE revoked_at IS NULL;
      ALTER TABLE gis_access.rules
        ADD COLUMN region_id uuid, ADD COLUMN region_revision integer,
        ADD CONSTRAINT fk_gis_rules_region FOREIGN KEY(organization_id,project_id,region_id)
          REFERENCES gis_access.regions(organization_id,project_id,id),
        ADD CONSTRAINT ck_gis_rules_region_link
          CHECK((region_id IS NULL) = (region_revision IS NULL)
                AND (region_id IS NULL OR region IS NOT NULL));
      CREATE INDEX ix_gis_rules_region ON gis_access.rules(organization_id,project_id,region_id)
        WHERE region_id IS NOT NULL AND revoked_at IS NULL;

ALTER TABLE gis_access.regions ENABLE ROW LEVEL SECURITY;

ALTER TABLE gis_access.regions FORCE ROW LEVEL SECURITY;

CREATE POLICY regions_tenant ON gis_access.regions FOR ALL TO openvietgis_runtime USING(organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid) WITH CHECK(organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid);

GRANT SELECT,INSERT,UPDATE ON gis_access.regions TO openvietgis_runtime;

ALTER TABLE gis_access.region_assignments ENABLE ROW LEVEL SECURITY;

ALTER TABLE gis_access.region_assignments FORCE ROW LEVEL SECURITY;

CREATE POLICY region_assignments_tenant ON gis_access.region_assignments FOR ALL TO openvietgis_runtime USING(organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid) WITH CHECK(organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid);

GRANT SELECT,INSERT,UPDATE ON gis_access.region_assignments TO openvietgis_runtime;
