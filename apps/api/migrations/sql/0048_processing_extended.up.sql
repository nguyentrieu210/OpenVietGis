-- revision: 0048_processing_extended
-- down_revision: 0047_processing_overlay
-- Draft converted from versions/0048_processing_extended.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
ALTER TABLE processing.jobs DROP CONSTRAINT ck_processing_algo;

ALTER TABLE processing.jobs ADD CONSTRAINT ck_processing_algo CHECK (algorithm_id IN ('buffer','clip','dissolve','difference','intersection','union','reproject','spatial_join'));
