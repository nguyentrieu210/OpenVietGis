-- revision: 0006_spatial_catalog
-- Draft converted from versions/0006_spatial_catalog.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
-- Only the R003 catalog is removed. R002 rows, privileges and policies remain.

DROP TABLE spatial.catalog_changes;

DROP TABLE spatial.layers;

DROP TABLE spatial.reference_features;

DROP TABLE spatial.source_fields;

DROP TABLE spatial.data_sources;

DROP FUNCTION spatial.valid_extent(jsonb, integer);

DROP FUNCTION spatial.valid_attributes(jsonb);

DROP FUNCTION spatial.valid_change_values(jsonb, boolean, boolean);

DROP FUNCTION spatial.valid_revision(jsonb, boolean);

DROP SCHEMA spatial;

ALTER TABLE audit.audit_events DROP CONSTRAINT uq_audit_events_organization_id_id;
