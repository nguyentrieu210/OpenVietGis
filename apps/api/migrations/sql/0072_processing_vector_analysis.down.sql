-- revision: 0072_processing_vector_analysis
-- Fails (by design) while SPEC 089 jobs exist; archive or delete those jobs first.
ALTER TABLE processing.jobs DROP CONSTRAINT ck_processing_algo;

ALTER TABLE processing.jobs ADD CONSTRAINT ck_processing_algo CHECK (algorithm_id IN ('buffer','clip','dissolve','difference','intersection','union','reproject','spatial_join'));
