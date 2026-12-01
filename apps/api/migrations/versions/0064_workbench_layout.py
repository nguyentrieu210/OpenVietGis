"""Personal project-scoped workbench layout snapshots."""
from alembic import op

revision = "0064_workbench_layout"
down_revision = "0063_merge_0052_0062"
branch_labels = None
depends_on = None


def upgrade():
    op.execute("""
        CREATE TABLE workspace.personal_workbench_layouts (
            organization_id uuid NOT NULL,
            project_id uuid NOT NULL,
            user_id uuid NOT NULL REFERENCES identity.users(id) ON DELETE CASCADE,
            revision integer NOT NULL CHECK (revision > 0),
            layout jsonb NOT NULL CHECK (octet_length(layout::text) <= 160000),
            PRIMARY KEY (organization_id, project_id, user_id),
            FOREIGN KEY (organization_id, project_id)
                REFERENCES workspace.projects(organization_id,id) ON DELETE CASCADE
        )
    """)
    op.execute("ALTER TABLE workspace.personal_workbench_layouts ENABLE ROW LEVEL SECURITY")
    op.execute("ALTER TABLE workspace.personal_workbench_layouts FORCE ROW LEVEL SECURITY")
    op.execute("""
        CREATE POLICY personal_layout ON workspace.personal_workbench_layouts
        FOR ALL TO openvietgis_runtime
        USING (
            organization_id = NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
            AND project_id = NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
            AND user_id = NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid
            AND NOT gis_access.scoped(organization_id,project_id)
        )
        WITH CHECK (
            organization_id = NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
            AND project_id = NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
            AND user_id = NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid
            AND NOT gis_access.scoped(organization_id,project_id)
        )
    """)
    op.execute(
        "GRANT SELECT, INSERT, UPDATE ON workspace.personal_workbench_layouts "
        "TO openvietgis_runtime"
    )


def downgrade():
    op.execute("DROP TABLE workspace.personal_workbench_layouts")
