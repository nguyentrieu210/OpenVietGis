-- revision: 0044_gis_acl_statement_scope
-- down_revision: 0043_chat_rooms
-- Converted from versions/0044_gis_acl_statement_scope.py upgrade() (_recreate(with_hoist=True)). UNVERIFIED.
-- Evaluate the GIS ACL "is this actor scoped?" check once per statement, not per row.
DROP POLICY layers_gis_acl ON spatial.layers;
CREATE POLICY layers_gis_acl ON spatial.layers AS RESTRICTIVE FOR ALL TO openvietgis_runtime
USING ((COALESCE(current_setting('openvietgis.acl_internal',true),'')='on') OR (SELECT NOT gis_access.scoped(NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid,NULLIF(current_setting('openvietgis.project_id',true),'')::uuid)) OR (gis_access.layer_allowed(organization_id,project_id,id)))
WITH CHECK ((COALESCE(current_setting('openvietgis.acl_internal',true),'')='on') OR (SELECT NOT gis_access.scoped(NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid,NULLIF(current_setting('openvietgis.project_id',true),'')::uuid)) OR (gis_access.layer_allowed(organization_id,project_id,id)));

DROP POLICY data_sources_gis_acl ON spatial.data_sources;
CREATE POLICY data_sources_gis_acl ON spatial.data_sources AS RESTRICTIVE FOR ALL TO openvietgis_runtime
USING ((COALESCE(current_setting('openvietgis.acl_internal',true),'')='on') OR (SELECT NOT gis_access.scoped(NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid,NULLIF(current_setting('openvietgis.project_id',true),'')::uuid)) OR (gis_access.source_allowed(organization_id,project_id,id)))
WITH CHECK ((COALESCE(current_setting('openvietgis.acl_internal',true),'')='on') OR (SELECT NOT gis_access.scoped(NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid,NULLIF(current_setting('openvietgis.project_id',true),'')::uuid)) OR (gis_access.source_allowed(organization_id,project_id,id)));

DROP POLICY source_fields_gis_acl ON spatial.source_fields;
CREATE POLICY source_fields_gis_acl ON spatial.source_fields AS RESTRICTIVE FOR ALL TO openvietgis_runtime
USING ((COALESCE(current_setting('openvietgis.acl_internal',true),'')='on') OR (SELECT NOT gis_access.scoped(NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid,NULLIF(current_setting('openvietgis.project_id',true),'')::uuid)) OR (gis_access.source_allowed(organization_id,project_id,source_id)))
WITH CHECK ((COALESCE(current_setting('openvietgis.acl_internal',true),'')='on') OR (SELECT NOT gis_access.scoped(NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid,NULLIF(current_setting('openvietgis.project_id',true),'')::uuid)) OR (gis_access.source_allowed(organization_id,project_id,source_id)));

DROP POLICY reference_features_gis_acl ON spatial.reference_features;
CREATE POLICY reference_features_gis_acl ON spatial.reference_features AS RESTRICTIVE FOR ALL TO openvietgis_runtime
USING ((COALESCE(current_setting('openvietgis.acl_internal',true),'')='on') OR (SELECT NOT gis_access.scoped(NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid,NULLIF(current_setting('openvietgis.project_id',true),'')::uuid)) OR (gis_access.feature_allowed(organization_id,project_id,source_id,feature_id,attributes,geometry)))
WITH CHECK ((COALESCE(current_setting('openvietgis.acl_internal',true),'')='on') OR (SELECT NOT gis_access.scoped(NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid,NULLIF(current_setting('openvietgis.project_id',true),'')::uuid)) OR (gis_access.feature_allowed(organization_id,project_id,source_id,feature_id,attributes,geometry)));

DROP POLICY catalog_changes_gis_acl ON spatial.catalog_changes;
CREATE POLICY catalog_changes_gis_acl ON spatial.catalog_changes AS RESTRICTIVE FOR ALL TO openvietgis_runtime
USING ((COALESCE(current_setting('openvietgis.acl_internal',true),'')='on') OR (SELECT NOT gis_access.scoped(NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid,NULLIF(current_setting('openvietgis.project_id',true),'')::uuid)) OR (NOT gis_access.scoped(organization_id,project_id)))
WITH CHECK ((COALESCE(current_setting('openvietgis.acl_internal',true),'')='on') OR (SELECT NOT gis_access.scoped(NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid,NULLIF(current_setting('openvietgis.project_id',true),'')::uuid)) OR (NOT gis_access.scoped(organization_id,project_id)));
