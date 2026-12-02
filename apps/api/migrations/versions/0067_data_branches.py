"""SPEC 085 §06B data branches: staged, reviewable edits pinned to a base revision.

A branch never holds authoritative data. Its draft operations are merged only
through the normal changeset commit (same permissions, revision/CRS/schema
checks, history, outbox and idempotent receipt).
"""

from alembic import op

revision = "0067_data_branches"
down_revision = "0066_region_management"
branch_labels = None
depends_on = None

TENANT = "organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid"


def upgrade():
    op.execute("""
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
    """)
    op.execute("ALTER TABLE editing.data_branches ENABLE ROW LEVEL SECURITY")
    op.execute("ALTER TABLE editing.data_branches FORCE ROW LEVEL SECURITY")
    op.execute(
        "CREATE POLICY data_branches_tenant ON editing.data_branches FOR ALL TO openvietgis_runtime "
        f"USING({TENANT}) WITH CHECK({TENANT})"
    )
    op.execute("GRANT SELECT,INSERT,UPDATE ON editing.data_branches TO openvietgis_runtime")


def downgrade():
    op.execute("DROP TABLE editing.data_branches")
