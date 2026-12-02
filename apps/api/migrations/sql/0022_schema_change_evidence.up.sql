-- revision: 0022_schema_change_evidence
-- down_revision: 0021_professional_tools
-- Converted from versions/0022_schema_change_evidence.py upgrade() (_constraint(True)). UNVERIFIED.
ALTER TABLE spatial.catalog_changes DROP CONSTRAINT ck_change_resource;
ALTER TABLE spatial.catalog_changes ADD CONSTRAINT ck_change_resource CHECK (COALESCE(
        (resource_type='data_source' AND source_id=resource_id AND layer_id IS NULL
        AND operation IN ('register_source','import_source','processing_publish','edit_features','update_source','correct_source_crs','retire_source','refresh_reference_fixture', 'update_schema'))
        OR (resource_type='layer' AND layer_id=resource_id AND source_id IS NULL
        AND operation IN ('create_layer','rename_layer','retire_layer')), false));
