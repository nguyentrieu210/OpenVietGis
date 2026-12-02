"""SPEC 085 §06B data branches record the source CRS they were made under.

UNVERIFIED: not executed against PostgreSQL. A merge, re-pin or save refuses (fail closed) when
the source's stored CRS is no longer the CRS the branch was created under, and the client must
declare the draft CRS for an extended VN-2000 source. permission_epoch is reserved: recorded at
creation, never enforced (merge re-checks live authority instead).

The backfill reads and writes FORCE ROW LEVEL SECURITY tables whose policies are TO
openvietgis_runtime only, so a non-superuser owner would silently touch zero rows. Like 0019,
FORCE is lifted for the backfill inside this migration's transaction and restored after a check
that no branch with a known source CRS was left without one.
"""

from alembic import op

revision = "0070_branch_crs_epoch"
down_revision = "0069_project_publish_lineage"
branch_labels = None
depends_on = None


def upgrade():
    op.execute("""
      ALTER TABLE editing.data_branches
        ADD COLUMN stored_crs integer,
        ADD COLUMN permission_epoch bigint,
        ADD CONSTRAINT data_branches_stored_crs_check CHECK(stored_crs IS NULL OR stored_crs > 0),
        ADD CONSTRAINT data_branches_permission_epoch_check
          CHECK(permission_epoch IS NULL OR permission_epoch >= 0);
    """)
    # Migration owner only; both are restored below in the same transaction.
    op.execute("ALTER TABLE editing.data_branches NO FORCE ROW LEVEL SECURITY")
    op.execute("ALTER TABLE spatial.data_sources NO FORCE ROW LEVEL SECURITY")
    op.execute("""
      UPDATE editing.data_branches AS b
         SET stored_crs = s.stored_crs
        FROM spatial.data_sources AS s
       WHERE s.organization_id = b.organization_id
         AND s.project_id = b.project_id
         AND s.id = b.source_id;
    """)
    op.execute("""
      DO $$
      BEGIN
        IF EXISTS (
          SELECT 1 FROM editing.data_branches AS b
            JOIN spatial.data_sources AS s
              ON s.organization_id = b.organization_id
             AND s.project_id = b.project_id AND s.id = b.source_id
           WHERE b.stored_crs IS NULL AND s.stored_crs IS NOT NULL
        ) THEN
          RAISE EXCEPTION 'branch CRS backfill left a branch without its source CRS';
        END IF;
      END $$;
    """)
    op.execute("ALTER TABLE spatial.data_sources FORCE ROW LEVEL SECURITY")
    op.execute("ALTER TABLE editing.data_branches FORCE ROW LEVEL SECURITY")


def downgrade():
    op.execute("""
      ALTER TABLE editing.data_branches
        DROP CONSTRAINT data_branches_permission_epoch_check,
        DROP CONSTRAINT data_branches_stored_crs_check,
        DROP COLUMN permission_epoch,
        DROP COLUMN stored_crs;
    """)
