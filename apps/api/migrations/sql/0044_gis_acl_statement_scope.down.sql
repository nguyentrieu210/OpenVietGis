-- revision: 0044_gis_acl_statement_scope
-- Converted from versions/0044_gis_acl_statement_scope.py downgrade() (_recreate(with_hoist=False)). UNVERIFIED.
DROP POLICY layers_gis_acl ON spatial.layers;
CREATE POLICY layers_gis_acl ON spatial.layers AS RESTRICTIVE FOR ALL TO openvietgis_runtime
USING ((COALESCE(current_setting('openvietgis.acl_internal',true),'')='on') OR (gis_access.layer_allowed(organization_id,project_id,id)))
WITH CHECK ((COALESCE(current_setting('openvietgis.acl_internal',true),'')='on') OR (gis_access.layer_allowed(organization_id,project_id,id)));

DROP POLICY data_sources_gis_acl ON spatial.data_sources;
CREATE POLICY data_sources_gis_acl ON spatial.data_sources AS RESTRICTIVE FOR ALL TO openvietgis_runtime
USING ((COALESCE(current_setting('openvietgis.acl_internal',true),'')='on') OR (gis_access.source_allowed(organization_id,project_id,id)))
WITH CHECK ((COALESCE(current_setting('openvietgis.acl_internal',true),'')='on') OR (gis_access.source_allowed(organization_id,project_id,id)));

DROP POLICY source_fields_gis_acl ON spatial.source_fields;
CREATE POLICY source_fields_gis_acl ON spatial.source_fields AS RESTRICTIVE FOR ALL TO openvietgis_runtime
USING ((COALESCE(current_setting('openvietgis.acl_internal',true),'')='on') OR (gis_access.source_allowed(organization_id,project_id,source_id)))
WITH CHECK ((COALESCE(current_setting('openvietgis.acl_internal',true),'')='on') OR (gis_access.source_allowed(organization_id,project_id,source_id)));

DROP POLICY reference_features_gis_acl ON spatial.reference_features;
CREATE POLICY reference_features_gis_acl ON spatial.reference_features AS RESTRICTIVE FOR ALL TO openvietgis_runtime
USING ((COALESCE(current_setting('openvietgis.acl_internal',true),'')='on') OR (gis_access.feature_allowed(organization_id,project_id,source_id,feature_id,attributes,geometry)))
WITH CHECK ((COALESCE(current_setting('openvietgis.acl_internal',true),'')='on') OR (gis_access.feature_allowed(organization_id,project_id,source_id,feature_id,attributes,geometry)));

DROP POLICY catalog_changes_gis_acl ON spatial.catalog_changes;
CREATE POLICY catalog_changes_gis_acl ON spatial.catalog_changes AS RESTRICTIVE FOR ALL TO openvietgis_runtime
USING ((COALESCE(current_setting('openvietgis.acl_internal',true),'')='on') OR (NOT gis_access.scoped(organization_id,project_id)))
WITH CHECK ((COALESCE(current_setting('openvietgis.acl_internal',true),'')='on') OR (NOT gis_access.scoped(organization_id,project_id)));
