"""SPEC 085 §07 region management on top of the existing gis_access ACL.

Regions add identity, lifecycle and work assignment. Assignment is not
authorization: access is granted only by gis_access.rules, which may now
record the region (and boundary revision) they were derived from.
"""

from alembic import op

revision = "0066_region_management"
down_revision = "0065_navigation_bookmarks"
branch_labels = None
depends_on = None

TENANT = "organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid"


def upgrade():
    op.execute("""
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
    """)
    for table in ["regions", "region_assignments"]:
        op.execute(f"ALTER TABLE gis_access.{table} ENABLE ROW LEVEL SECURITY")
        op.execute(f"ALTER TABLE gis_access.{table} FORCE ROW LEVEL SECURITY")
        op.execute(
            f"CREATE POLICY {table}_tenant ON gis_access.{table} FOR ALL TO openvietgis_runtime "
            f"USING({TENANT}) WITH CHECK({TENANT})"
        )
        op.execute(f"GRANT SELECT,INSERT,UPDATE ON gis_access.{table} TO openvietgis_runtime")


def downgrade():
    op.execute("""
      ALTER TABLE gis_access.rules DROP CONSTRAINT ck_gis_rules_region_link,
        DROP CONSTRAINT fk_gis_rules_region, DROP COLUMN region_revision, DROP COLUMN region_id;
      DROP TABLE gis_access.region_assignments;
      DROP TABLE gis_access.regions;
    """)
