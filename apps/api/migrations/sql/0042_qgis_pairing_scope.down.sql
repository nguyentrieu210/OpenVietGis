-- revision: 0042_qgis_pairing_scope
-- Draft converted from versions/0042_qgis_pairing_scope.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
DROP POLICY qgis_device_binding_read ON integration_hub.connector_bindings;

DROP POLICY qgis_device_pairing_read ON integration_hub.binding_pairing_tokens;
