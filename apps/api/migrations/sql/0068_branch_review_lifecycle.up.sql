-- revision: 0068_branch_review_lifecycle
-- down_revision: 0067_data_branches
-- Draft converted from versions/0068_branch_review_lifecycle.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
ALTER TABLE editing.data_branches
        ADD COLUMN owner_id uuid,
        ADD COLUMN review_required boolean NOT NULL DEFAULT false,
        ADD COLUMN reviewer_user_id uuid,
        ADD COLUMN review_status varchar(20) NOT NULL DEFAULT 'none',
        ADD COLUMN reviewed_draft_revision integer,
        ADD COLUMN reviewed_content_revision varchar(64),
        ADD COLUMN review_note varchar(500) NOT NULL DEFAULT '',
        ADD COLUMN reviewed_at timestamptz,
        ADD COLUMN rebased_from_content_revision varchar(64),
        ADD COLUMN rejected_at timestamptz,
        ADD COLUMN archived_at timestamptz;
      UPDATE editing.data_branches SET owner_id = created_by WHERE owner_id IS NULL;
      ALTER TABLE editing.data_branches ALTER COLUMN owner_id SET NOT NULL;
      ALTER TABLE editing.data_branches DROP CONSTRAINT IF EXISTS data_branches_status_check;
      ALTER TABLE editing.data_branches
        ADD CONSTRAINT data_branches_status_check
          CHECK(status IN ('open','merged','closed','rejected')),
        ADD CONSTRAINT data_branches_review_status_check
          CHECK(review_status IN ('none','pending','approved','changes_requested')),
        ADD CONSTRAINT data_branches_review_binding_check
          CHECK(review_status = 'none'
                OR (reviewer_user_id IS NOT NULL AND reviewed_draft_revision IS NOT NULL)),
        ADD CONSTRAINT data_branches_archive_check
          CHECK(archived_at IS NULL OR status <> 'open');
