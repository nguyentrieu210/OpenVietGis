-- revision: 0054_plugin_v2_dependency_lock
-- down_revision: 0053_plugin_v2_grants
-- Draft converted from versions/0054_plugin_v2_dependency_lock.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
ALTER TABLE extensions.plugin_v2_grant_events
  ADD COLUMN dependency_lock jsonb,
  ADD COLUMN lock_digest varchar(64),
  ADD COLUMN catalog_epoch bigint,
  ADD CONSTRAINT plugin_v2_lock_shape CHECK (
    (dependency_lock IS NULL AND lock_digest IS NULL AND catalog_epoch IS NULL)
    OR (dependency_lock IS NOT NULL AND lock_digest IS NOT NULL AND catalog_epoch IS NOT NULL
        AND jsonb_typeof(dependency_lock)='array'
        AND jsonb_array_length(dependency_lock) BETWEEN 1 AND 100
        AND octet_length(dependency_lock::text)<=262144
        AND lock_digest ~ '^[a-f0-9]{64}$'
        AND catalog_epoch BETWEEN 1 AND 9007199254740991));

CREATE INDEX plugin_v2_grants_epoch ON extensions.plugin_v2_grant_events (organization_id,project_id,catalog_epoch DESC) WHERE catalog_epoch IS NOT NULL;
