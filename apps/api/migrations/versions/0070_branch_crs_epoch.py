"""SPEC 085 §06B data branches record the source CRS and permission epoch they were made under.

UNVERIFIED: not executed against PostgreSQL. A merge or re-pin refuses (fail closed) when the
source's stored CRS is no longer the CRS the branch was created under, and passes the recorded
CRS as the native-CRS acknowledgement the normal changeset commit requires for extended
VN-2000 sources. The permission epoch is provenance only: authority is always re-checked at
merge, never inferred from the epoch.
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
      UPDATE editing.data_branches AS b
         SET stored_crs = s.stored_crs
        FROM spatial.data_sources AS s
       WHERE s.organization_id = b.organization_id
         AND s.project_id = b.project_id
         AND s.id = b.source_id;
    """)


def downgrade():
    op.execute("""
      ALTER TABLE editing.data_branches
        DROP CONSTRAINT data_branches_permission_epoch_check,
        DROP CONSTRAINT data_branches_stored_crs_check,
        DROP COLUMN permission_epoch,
        DROP COLUMN stored_crs;
    """)
