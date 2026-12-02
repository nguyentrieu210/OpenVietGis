-- revision: 0051_native_vn2000_export
-- down_revision: 0050_native_vn2000_processing
-- Draft converted from versions/0051_native_vn2000_export.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
ALTER TABLE transfers.derived_artifacts DROP CONSTRAINT ck_derived_artifact_crs;

ALTER TABLE transfers.derived_artifacts ADD CONSTRAINT ck_derived_artifact_crs
CHECK (output_crs IN (4326,3857,4756,5899) OR (output_crs IN (3405,3406,5896,5897,5898,9205,9206,9207,9208,9209,9210,9211,9212,9213,9214,9215,9216,9217,9218)
    AND output_format IN ('geopackage','shapefile_zip')));
