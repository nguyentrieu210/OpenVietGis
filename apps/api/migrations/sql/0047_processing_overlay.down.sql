-- revision: 0047_processing_overlay
-- Draft converted from versions/0047_processing_overlay.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
-- Fail rather than deleting or relabeling jobs if a new algorithm has been used.

ALTER TABLE processing.jobs DROP CONSTRAINT ck_processing_algo;

ALTER TABLE processing.jobs ADD CONSTRAINT ck_processing_algo CHECK (algorithm_id IN ('buffer','clip','dissolve'));
