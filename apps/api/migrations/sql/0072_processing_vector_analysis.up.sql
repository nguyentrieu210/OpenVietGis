-- revision: 0072_processing_vector_analysis
-- down_revision: 0071_region_history_fork_lineage
-- SPEC 089: accept every id of the shared vector registry (crates/ovg-processing).
ALTER TABLE processing.jobs DROP CONSTRAINT ck_processing_algo;

ALTER TABLE processing.jobs ADD CONSTRAINT ck_processing_algo CHECK (algorithm_id IN ('buffer','clip','dissolve','difference','intersection','union','reproject','spatial_join','symmetric_difference','merge_layers','centroids','convex_hull','simplify','smooth','densify','line_intersections','count_points_in_polygon','nearest_neighbour','points_along_lines','locate_points_on_lines','dbscan','kmeans'));
