-- revision: 0068_branch_review_lifecycle
-- Draft converted from versions/0068_branch_review_lifecycle.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
ALTER TABLE editing.data_branches
        DROP CONSTRAINT data_branches_archive_check,
        DROP CONSTRAINT data_branches_review_binding_check,
        DROP CONSTRAINT data_branches_review_status_check,
        DROP CONSTRAINT data_branches_status_check;
      UPDATE editing.data_branches SET status='closed' WHERE status='rejected';
      ALTER TABLE editing.data_branches
        ADD CONSTRAINT data_branches_status_check CHECK(status IN ('open','merged','closed')),
        DROP COLUMN archived_at, DROP COLUMN rejected_at,
        DROP COLUMN rebased_from_content_revision, DROP COLUMN reviewed_at,
        DROP COLUMN review_note, DROP COLUMN reviewed_content_revision,
        DROP COLUMN reviewed_draft_revision, DROP COLUMN review_status,
        DROP COLUMN reviewer_user_id, DROP COLUMN review_required, DROP COLUMN owner_id;
