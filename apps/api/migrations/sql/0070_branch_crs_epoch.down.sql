-- revision: 0070_branch_crs_epoch
-- Draft converted from versions/0070_branch_crs_epoch.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
ALTER TABLE editing.data_branches
        DROP CONSTRAINT data_branches_permission_epoch_check,
        DROP CONSTRAINT data_branches_stored_crs_check,
        DROP COLUMN permission_epoch,
        DROP COLUMN stored_crs;
