-- revision: 0011_processing_jobs
-- Draft converted from versions/0011_processing_jobs.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
SET CONSTRAINTS ALL IMMEDIATE;

DROP TABLE processing.jobs;

DROP SCHEMA processing;

DELETE FROM spatial.catalog_changes
        WHERE operation = 'processing_publish'
           OR source_id IN (SELECT id FROM spatial.data_sources WHERE kind = 'derived_processing')
           OR layer_id IN (
               SELECT id FROM spatial.layers
               WHERE source_id IN (
                   SELECT id FROM spatial.data_sources WHERE kind = 'derived_processing'
               )
           );

DELETE FROM spatial.layers
        WHERE source_id IN (SELECT id FROM spatial.data_sources WHERE kind = 'derived_processing');

DELETE FROM spatial.reference_features
        WHERE source_id IN (SELECT id FROM spatial.data_sources WHERE kind = 'derived_processing');

DELETE FROM spatial.source_fields
        WHERE source_id IN (SELECT id FROM spatial.data_sources WHERE kind = 'derived_processing');

DELETE FROM spatial.data_sources WHERE kind = 'derived_processing';

ALTER TABLE spatial.catalog_changes DROP CONSTRAINT ck_change_revisions;

ALTER TABLE spatial.catalog_changes DROP CONSTRAINT ck_change_resource;

ALTER TABLE spatial.catalog_changes ADD CONSTRAINT ck_change_resource CHECK (COALESCE(
            (resource_type='data_source' AND source_id=resource_id AND layer_id IS NULL
                AND operation IN (
                    'register_source','import_source','edit_features','update_source',
                    'correct_source_crs','retire_source','refresh_reference_fixture'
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
            AND (prior_revision IS NULL) = (
                operation IN ('register_source','import_source','create_layer')
            )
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
                AND stored_crs IN (4326,3857,4756,5899)
                AND (kind = 'imported_file' OR source_crs = stored_crs)
                AND schema_state='known'
                AND geometry_family IN ('Point','LineString','Polygon')
                AND dimensions='XY'
                AND feature_count_state='known'
                AND extent_state=CASE WHEN feature_count=0 THEN 'empty' ELSE 'available' END
            ELSE extent_state='unavailable' END, false
        ));

ALTER TABLE spatial.data_sources DROP CONSTRAINT ck_source_kind;

ALTER TABLE spatial.data_sources ADD CONSTRAINT ck_source_kind CHECK (
            (kind = 'reference_fixture' AND source_asset_id IS NULL)
            OR (kind = 'imported_file' AND source_asset_id IS NOT NULL)
        );
