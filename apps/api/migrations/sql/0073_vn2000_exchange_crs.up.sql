-- revision: 0073_vn2000_exchange_crs
-- down_revision: 0071_region_history_fork_lineage
-- SPEC 086: imported layers may be stored in any VN-2000 zone. WGS 84 UTM 48N/49N
-- (32648/32649) is an import source and export output, never a storage CRS.
ALTER TABLE spatial.data_sources DROP CONSTRAINT ck_source_crs;
ALTER TABLE spatial.data_sources ADD CONSTRAINT ck_source_crs CHECK (
        source_crs IN (4326,3857,4756,5899,3405,3406,5896,5897,5898,9205,9206,9207,9208,9209,
                       9210,9211,9212,9213,9214,9215,9216,9217,9218,32648,32649)
        OR source_crs IS NULL);

ALTER TABLE spatial.data_sources DROP CONSTRAINT ck_source_ready_metadata;
ALTER TABLE spatial.data_sources ADD CONSTRAINT ck_source_ready_metadata CHECK (COALESCE(
            CASE WHEN validation_state='ready' THEN
                source_crs IN (4326,3857,4756,5899,3405,3406,5896,5897,5898,9205,9206,9207,9208,
                               9209,9210,9211,9212,9213,9214,9215,9216,9217,9218,32648,32649)
                AND stored_crs IN (4326,3857,4756,5899,3405,3406,5896,5897,5898,9205,9206,9207,9208,
                                   9209,9210,9211,9212,9213,9214,9215,9216,9217,9218)
                AND (kind IN ('imported_file', 'derived_processing') OR source_crs = stored_crs)
                AND schema_state='known'
                AND geometry_family IN ('Point','LineString','Polygon')
                AND dimensions='XY'
                AND feature_count_state='known'
                AND extent_state=CASE WHEN feature_count=0 THEN 'empty' ELSE 'available' END
            ELSE extent_state='unavailable' END, false
        ));

ALTER TABLE spatial.data_sources DROP CONSTRAINT ck_native_vn2000_processing_only;
ALTER TABLE spatial.data_sources ADD CONSTRAINT ck_native_vn2000_processing_only CHECK (
        validation_state<>'ready'
        OR (COALESCE(source_crs IN (4326,3857,4756,5899),false)
            AND COALESCE(stored_crs IN (4326,3857,4756,5899),false))
        OR (kind='derived_processing' AND source_crs=stored_crs)
        OR kind='imported_file');

ALTER TABLE transfers.derived_artifacts DROP CONSTRAINT ck_derived_artifact_crs;
ALTER TABLE transfers.derived_artifacts ADD CONSTRAINT ck_derived_artifact_crs CHECK (
        output_crs IN (4326,3857,4756,5899,3405,3406,5896,5897,5898,9205,9206,9207,9208,9209,
                       9210,9211,9212,9213,9214,9215,9216,9217,9218,32648,32649));
