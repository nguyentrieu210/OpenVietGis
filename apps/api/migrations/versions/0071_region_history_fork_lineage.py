"""SPEC 085 §07 region boundary history and §04A linked-fork lineage.

UNVERIFIED: not executed against PostgreSQL. gis_access.region_revisions keeps a snapshot (name,
boundary, validity window, status) of a region as it was before EVERY update, written in the
same transaction as the update; several snapshots can share a boundary revision. The
runtime role can read and add rows but never change or remove them. The lineage relation CHECK
now also admits 'fork' (a linked copy of another project); publish still requires a local
origin and clone/fork a project origin through the existing publish<=>local check.
"""

from alembic import op

revision = "0071_region_history_fork_lineage"
down_revision = "0070_branch_crs_epoch"
branch_labels = None
depends_on = None

TENANT = "organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid"


def upgrade():
    op.execute("""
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
    """)
    op.execute("ALTER TABLE gis_access.region_revisions ENABLE ROW LEVEL SECURITY")
    op.execute("ALTER TABLE gis_access.region_revisions FORCE ROW LEVEL SECURITY")
    op.execute(
        "CREATE POLICY region_revisions_tenant ON gis_access.region_revisions "
        "FOR ALL TO openvietgis_runtime "
        f"USING({TENANT}) WITH CHECK({TENANT})"
    )
    op.execute("GRANT SELECT,INSERT ON gis_access.region_revisions TO openvietgis_runtime")
    # The only unnamed single-column CHECK on relation, so PostgreSQL named it after the column.
    op.execute("""
      ALTER TABLE workspace.project_lineage
        DROP CONSTRAINT project_lineage_relation_check,
        ADD CONSTRAINT ck_project_lineage_relation
          CHECK(relation IN ('publish','clone','fork'));
    """)


def downgrade():
    # Fails (by design) while a fork lineage row exists; retire those projects first.
    op.execute("""
      ALTER TABLE workspace.project_lineage
        DROP CONSTRAINT ck_project_lineage_relation,
        ADD CONSTRAINT project_lineage_relation_check CHECK(relation IN ('publish','clone'));
      DROP TABLE gis_access.region_revisions;
    """)
