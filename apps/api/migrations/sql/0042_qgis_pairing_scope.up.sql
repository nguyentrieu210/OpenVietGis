-- revision: 0042_qgis_pairing_scope
-- down_revision: 0041_r029_managed_realtime
-- Draft converted from versions/0042_qgis_pairing_scope.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
CREATE POLICY qgis_device_pairing_read ON integration_hub.binding_pairing_tokens
        FOR SELECT TO openvietgis_runtime USING (
            organization_id = NULLIF(
        current_setting('openvietgis.organization_id', true), '')::uuid
        AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
        AND NULLIF(current_setting('openvietgis.actor_user_id', true), '') IS NULL AND service_principal_id = NULLIF(current_setting('openvietgis.qgis_pairing_principal', true), '')::uuid
            AND service_credential_id = NULLIF(current_setting('openvietgis.qgis_pairing_credential', true), '')::uuid
            AND revoked_at IS NULL AND expires_at > now()
        );

CREATE POLICY qgis_device_binding_read ON integration_hub.connector_bindings
        FOR SELECT TO openvietgis_runtime USING (
            organization_id = NULLIF(
        current_setting('openvietgis.organization_id', true), '')::uuid
        AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
        AND NULLIF(current_setting('openvietgis.actor_user_id', true), '') IS NULL AND state = 'active' AND service_principal_id = NULLIF(current_setting('openvietgis.qgis_pairing_principal', true), '')::uuid
            AND EXISTS (
                SELECT 1 FROM integration_hub.binding_pairing_tokens AS tok
                WHERE tok.organization_id = connector_bindings.organization_id
                  AND tok.project_id = connector_bindings.project_id
                  AND tok.binding_id = connector_bindings.id
                  AND tok.service_principal_id = NULLIF(current_setting('openvietgis.qgis_pairing_principal', true), '')::uuid
                  AND tok.service_credential_id = NULLIF(current_setting('openvietgis.qgis_pairing_credential', true), '')::uuid
                  AND tok.revoked_at IS NULL AND tok.expires_at > now()
            )
        );
