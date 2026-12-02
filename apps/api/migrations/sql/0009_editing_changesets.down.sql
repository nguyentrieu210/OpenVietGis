-- revision: 0009_editing_changesets
-- Draft converted from versions/0009_editing_changesets.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
SET CONSTRAINTS ALL IMMEDIATE;

DROP TABLE editing.changeset_operations;

DROP TABLE editing.changesets;

DROP FUNCTION editing.reject_mutation();

DROP SCHEMA editing;

REVOKE DELETE ON spatial.reference_features FROM openvietgis_runtime;

DELETE FROM spatial.catalog_changes WHERE operation = 'edit_features';

ALTER TABLE spatial.catalog_changes DROP CONSTRAINT ck_change_resource;

ALTER TABLE spatial.catalog_changes ADD CONSTRAINT ck_change_resource CHECK (COALESCE(
            (resource_type='data_source' AND source_id=resource_id AND layer_id IS NULL
                AND operation IN (
                    'register_source','import_source','update_source',
                    'correct_source_crs','retire_source','refresh_reference_fixture'
                )
            ) OR (
                resource_type='layer' AND layer_id=resource_id AND source_id IS NULL
                AND operation IN ('create_layer','rename_layer','retire_layer')
            ), false
        ));
