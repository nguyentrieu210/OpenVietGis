-- revision: 0070_branch_crs_epoch
-- down_revision: 0069_project_publish_lineage
-- Draft converted from versions/0070_branch_crs_epoch.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
ALTER TABLE editing.data_branches
        ADD COLUMN stored_crs integer,
        ADD COLUMN permission_epoch bigint,
        ADD CONSTRAINT data_branches_stored_crs_check CHECK(stored_crs IS NULL OR stored_crs > 0),
        ADD CONSTRAINT data_branches_permission_epoch_check
          CHECK(permission_epoch IS NULL OR permission_epoch >= 0);

-- Migration owner only; both are restored below in the same transaction.

ALTER TABLE editing.data_branches NO FORCE ROW LEVEL SECURITY;

ALTER TABLE spatial.data_sources NO FORCE ROW LEVEL SECURITY;

UPDATE editing.data_branches AS b
         SET stored_crs = s.stored_crs
        FROM spatial.data_sources AS s
       WHERE s.organization_id = b.organization_id
         AND s.project_id = b.project_id
         AND s.id = b.source_id;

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

ALTER TABLE spatial.data_sources FORCE ROW LEVEL SECURITY;

ALTER TABLE editing.data_branches FORCE ROW LEVEL SECURITY;
