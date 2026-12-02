-- revision: 0047_processing_overlay
-- down_revision: 0046_map_display_config
-- Draft converted from versions/0047_processing_overlay.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
ALTER TABLE processing.jobs DROP CONSTRAINT ck_processing_algo;

ALTER TABLE processing.jobs ADD CONSTRAINT ck_processing_algo CHECK (algorithm_id IN ('buffer','clip','dissolve','difference','intersection'));
