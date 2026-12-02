-- revision: 0039_r027_connector_bindings
-- Draft converted from versions/0039_r027_connector_bindings.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
-- Fail closed if newer migrations have other integration_hub objects.

DROP TABLE integration_hub.connector_bindings;

DROP SCHEMA integration_hub;
