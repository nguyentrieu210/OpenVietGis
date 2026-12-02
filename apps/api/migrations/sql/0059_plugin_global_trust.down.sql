-- revision: 0059_plugin_global_trust
-- Converted from versions/0059_plugin_global_trust.py downgrade(). UNVERIFIED.
ALTER TABLE extensions.plugin_trust_checkpoints NO FORCE ROW LEVEL SECURITY;
DO $$
BEGIN
  IF EXISTS (SELECT 1 FROM extensions.plugin_trust_checkpoints) THEN
    RAISE EXCEPTION 'Preserve trust checkpoint evidence before downgrade';
  END IF;
END
$$;
DROP TABLE extensions.plugin_trust_checkpoints;
