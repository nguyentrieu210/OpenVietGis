-- revision: 0008_import_export
-- Draft converted from versions/0008_import_export.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
DROP TABLE transfers.derived_artifacts;

DROP TABLE transfers.job_attempts;

DROP TABLE transfers.jobs;

SET CONSTRAINTS ALL IMMEDIATE;

DELETE FROM spatial.catalog_changes
        WHERE operation = 'import_source'
           OR source_id IN (SELECT id FROM spatial.data_sources WHERE kind = 'imported_file')
           OR layer_id IN (
               SELECT id FROM spatial.layers
               WHERE source_id IN (SELECT id FROM spatial.data_sources WHERE kind = 'imported_file')
           );

DELETE FROM spatial.layers
        WHERE source_id IN (SELECT id FROM spatial.data_sources WHERE kind = 'imported_file');

DELETE FROM spatial.reference_features
        WHERE source_id IN (SELECT id FROM spatial.data_sources WHERE kind = 'imported_file');

DELETE FROM spatial.source_fields
        WHERE source_id IN (SELECT id FROM spatial.data_sources WHERE kind = 'imported_file');

DELETE FROM spatial.data_sources WHERE kind = 'imported_file';

ALTER TABLE spatial.catalog_changes DROP CONSTRAINT ck_change_revisions;

ALTER TABLE spatial.catalog_changes DROP CONSTRAINT ck_change_resource;

ALTER TABLE spatial.catalog_changes ADD CONSTRAINT ck_change_resource CHECK (COALESCE(
            (resource_type='data_source' AND source_id=resource_id AND layer_id IS NULL
                AND operation IN (
                    'register_source','update_source','correct_source_crs','retire_source',
                    'refresh_reference_fixture'
                )
            ) OR (
                resource_type='layer' AND layer_id=resource_id AND source_id IS NULL
                AND operation IN ('create_layer','rename_layer','retire_layer')
            ), false
        ));

ALTER TABLE spatial.catalog_changes ADD CONSTRAINT ck_change_revisions CHECK (COALESCE(
            spatial.valid_revision(new_revision, resource_type='data_source')
            AND (prior_revision IS NULL OR
                spatial.valid_revision(prior_revision, resource_type='data_source'))
            AND (prior_revision IS NULL) = (operation IN ('register_source','create_layer'))
            AND CASE WHEN resource_type='data_source' THEN
                (new_revision->>'catalog_revision')::numeric =
                    COALESCE((prior_revision->>'catalog_revision')::numeric, 0) + 1
                AND (
                    operation NOT IN ('update_source','retire_source') OR (
                        new_revision->>'content_revision' = prior_revision->>'content_revision'
                        AND new_revision->>'schema_revision' =
                            prior_revision->>'schema_revision'
                    )
                )
            ELSE (new_revision->>'layer_revision')::numeric =
                COALESCE((prior_revision->>'layer_revision')::numeric, 0) + 1 END,
            false
        ));

ALTER TABLE spatial.data_sources DROP CONSTRAINT ck_source_ready_metadata;

ALTER TABLE spatial.data_sources ADD CONSTRAINT ck_source_ready_metadata CHECK (COALESCE(
            CASE WHEN validation_state='ready' THEN
                source_crs IN (4326,3857,4756,5899)
                AND source_crs=stored_crs
                AND schema_state='known'
                AND geometry_family IN ('Point','LineString','Polygon')
                AND dimensions='XY'
                AND feature_count_state='known'
                AND extent_state=CASE WHEN feature_count=0 THEN 'empty' ELSE 'available' END
            ELSE extent_state='unavailable' END, false
        ));

ALTER TABLE spatial.data_sources DROP CONSTRAINT fk_sources_asset;

ALTER TABLE spatial.data_sources DROP CONSTRAINT ck_source_kind;

ALTER TABLE spatial.data_sources ADD CONSTRAINT ck_source_kind
            CHECK (kind='reference_fixture' AND source_asset_id IS NULL);

DROP TABLE transfers.source_assets;

DROP SCHEMA transfers;
