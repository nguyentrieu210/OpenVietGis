-- revision: 0053_plugin_v2_grants
-- Converted from versions/0053_plugin_v2_grants.py downgrade(). UNVERIFIED.
ALTER TABLE extensions.plugin_v2_grant_events NO FORCE ROW LEVEL SECURITY;
DO $$
BEGIN
  IF EXISTS (SELECT 1 FROM extensions.plugin_v2_grant_events) THEN
    RAISE EXCEPTION 'Archive plugin grant audit before downgrade';
  END IF;
END
$$;
DROP TABLE extensions.plugin_v2_grant_events;
