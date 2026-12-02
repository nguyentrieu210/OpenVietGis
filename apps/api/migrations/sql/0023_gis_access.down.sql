-- revision: 0023_gis_access
-- Converted from versions/0023_gis_access.py downgrade(). UNVERIFIED.
DROP POLICY layers_gis_acl ON spatial.layers;
DROP POLICY data_sources_gis_acl ON spatial.data_sources;
DROP POLICY source_fields_gis_acl ON spatial.source_fields;
DROP POLICY reference_features_gis_acl ON spatial.reference_features;
DROP POLICY catalog_changes_gis_acl ON spatial.catalog_changes;
DROP SCHEMA gis_access CASCADE;
