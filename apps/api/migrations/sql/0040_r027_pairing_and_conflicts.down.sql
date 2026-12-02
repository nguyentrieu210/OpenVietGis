-- revision: 0040_r027_pairing_and_conflicts
-- Draft converted from versions/0040_r027_pairing_and_conflicts.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
DROP TABLE IF EXISTS integration_hub.sync_conflicts;

DROP TABLE IF EXISTS integration_hub.binding_pairing_tokens;

ALTER TABLE integration_hub.connector_bindings
        DROP COLUMN IF EXISTS service_principal_id,
        DROP COLUMN IF EXISTS last_paired_at,
        DROP COLUMN IF EXISTS activated_at;

ALTER TABLE integration_hub.connector_bindings
        DROP CONSTRAINT IF EXISTS connector_bindings_state_check;

ALTER TABLE integration_hub.connector_bindings
        ADD CONSTRAINT connector_bindings_state_check
        CHECK (state IN ('draft', 'paused', 'revoked'));
