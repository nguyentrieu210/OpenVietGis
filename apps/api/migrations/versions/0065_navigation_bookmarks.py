"""Store private, project-scoped navigation bookmarks."""

from alembic import op

revision = "0065_navigation_bookmarks"
down_revision = "0064_workbench_layout"
branch_labels = None
depends_on = None


def upgrade():
    op.execute("""
        CREATE TABLE workspace.personal_navigation_bookmarks (
            organization_id uuid NOT NULL,
            project_id uuid NOT NULL,
            user_id uuid NOT NULL REFERENCES identity.users(id) ON DELETE CASCADE,
            revision integer NOT NULL CHECK (revision > 0),
            items jsonb NOT NULL CHECK (
                CASE WHEN jsonb_typeof(items) = 'array'
                THEN jsonb_array_length(items) <= 100 AND octet_length(items::text) <= 320000
                ELSE false END
            ),
            PRIMARY KEY (organization_id, project_id, user_id),
            FOREIGN KEY (organization_id, project_id)
                REFERENCES workspace.projects(organization_id, id) ON DELETE CASCADE
        )
    """)
    op.execute("ALTER TABLE workspace.personal_navigation_bookmarks ENABLE ROW LEVEL SECURITY")
    op.execute("ALTER TABLE workspace.personal_navigation_bookmarks FORCE ROW LEVEL SECURITY")
    # The same predicate applies to row visibility and INSERT/UPDATE checks.
    op.execute("""
        CREATE POLICY personal_bookmarks ON workspace.personal_navigation_bookmarks
        FOR ALL TO openvietgis_runtime
        USING (
            organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid
            AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
            AND user_id = NULLIF(current_setting('openvietgis.actor_user_id', true), '')::uuid
            AND NOT gis_access.scoped(organization_id, project_id)
        )
    """)
    op.execute(
        "GRANT SELECT, INSERT, UPDATE ON workspace.personal_navigation_bookmarks "
        "TO openvietgis_runtime"
    )


def downgrade():
    op.execute("DROP TABLE workspace.personal_navigation_bookmarks")
