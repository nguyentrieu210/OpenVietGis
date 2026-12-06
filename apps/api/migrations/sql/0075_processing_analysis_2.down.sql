-- revision: 0075_processing_analysis_2
-- Fails (by design) while SPEC 095 jobs exist; archive or delete those jobs first.
ALTER TABLE processing.jobs DROP CONSTRAINT ck_processing_algo;

ALTER TABLE processing.jobs ADD CONSTRAINT ck_processing_algo CHECK (algorithm_id IN ('buffer','clip','dissolve','difference','intersection','union','reproject','spatial_join','symmetric_difference','merge_layers','centroids','convex_hull','simplify','smooth','densify','line_intersections','count_points_in_polygon','nearest_neighbour','points_along_lines','locate_points_on_lines','dbscan','kmeans'));
