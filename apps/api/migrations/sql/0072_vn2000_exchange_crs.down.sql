-- revision: 0072_vn2000_exchange_crs
-- Restores the 0050/0051 definitions; refuses while rows depend on SPEC 086.
DO $$
BEGIN
  IF EXISTS (SELECT 1 FROM spatial.data_sources
       WHERE source_crs IN (32648, 32649)
          OR (validation_state='ready' AND kind<>'derived_processing'
              AND (source_crs NOT IN (4326,3857,4756,5899) OR stored_crs NOT IN (4326,3857,4756,5899))))
     OR EXISTS (SELECT 1 FROM transfers.derived_artifacts
       WHERE output_crs IN (32648, 32649)
          OR (output_crs NOT IN (4326,3857,4756,5899) AND output_format NOT IN ('geopackage','shapefile_zip')))
  THEN
    RAISE EXCEPTION 'Remove SPEC 086 VN-2000 imports and artifacts before downgrade';
  END IF;
END
$$;

ALTER TABLE transfers.derived_artifacts DROP CONSTRAINT ck_derived_artifact_crs;
ALTER TABLE transfers.derived_artifacts ADD CONSTRAINT ck_derived_artifact_crs
CHECK (output_crs IN (4326,3857,4756,5899) OR (output_crs IN (3405,3406,5896,5897,5898,9205,9206,9207,9208,9209,9210,9211,9212,9213,9214,9215,9216,9217,9218)
    AND output_format IN ('geopackage','shapefile_zip')));

ALTER TABLE spatial.data_sources DROP CONSTRAINT ck_native_vn2000_processing_only;
ALTER TABLE spatial.data_sources ADD CONSTRAINT ck_native_vn2000_processing_only
        CHECK (validation_state<>'ready' OR (COALESCE(source_crs NOT IN (3405, 3406, 5896, 5897, 5898, 9205, 9206, 9207, 9208, 9209, 9210, 9211, 9212, 9213, 9214, 9215, 9216, 9217, 9218),false)
        AND COALESCE(stored_crs NOT IN (3405, 3406, 5896, 5897, 5898, 9205, 9206, 9207, 9208, 9209, 9210, 9211, 9212, 9213, 9214, 9215, 9216, 9217, 9218),false))
        OR (kind='derived_processing' AND source_crs=stored_crs));

ALTER TABLE spatial.data_sources DROP CONSTRAINT ck_source_ready_metadata;
ALTER TABLE spatial.data_sources ADD CONSTRAINT ck_source_ready_metadata CHECK (COALESCE(
            CASE WHEN validation_state='ready' THEN
                source_crs IN (4326,3857,4756,5899,3405,3406,5896,5897,5898,9205,9206,9207,9208,
                               9209,9210,9211,9212,9213,9214,9215,9216,9217,9218)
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

ALTER TABLE spatial.data_sources DROP CONSTRAINT ck_source_crs;
ALTER TABLE spatial.data_sources ADD CONSTRAINT ck_source_crs CHECK (
        source_crs IN (4326,3857,4756,5899,3405,3406,5896,5897,5898,9205,9206,9207,9208,9209,
                       9210,9211,9212,9213,9214,9215,9216,9217,9218)
        OR source_crs IS NULL);
