-- revision: 0054_plugin_v2_dependency_lock
-- Converted from versions/0054_plugin_v2_dependency_lock.py downgrade(). UNVERIFIED.
-- A downgrade would discard immutable approval evidence, including on old grants.
ALTER TABLE extensions.plugin_v2_grant_events NO FORCE ROW LEVEL SECURITY;
DO $$
BEGIN
  IF EXISTS (SELECT 1 FROM extensions.plugin_v2_grant_events WHERE dependency_lock IS NOT NULL) THEN
    RAISE EXCEPTION 'Archive dependency approval evidence before downgrade';
  END IF;
END
$$;
DROP INDEX extensions.plugin_v2_grants_epoch;
ALTER TABLE extensions.plugin_v2_grant_events DROP CONSTRAINT plugin_v2_lock_shape, DROP COLUMN dependency_lock, DROP COLUMN lock_digest, DROP COLUMN catalog_epoch;
ALTER TABLE extensions.plugin_v2_grant_events FORCE ROW LEVEL SECURITY;
