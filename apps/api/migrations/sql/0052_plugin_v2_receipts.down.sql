-- revision: 0052_plugin_v2_receipts
-- Converted from versions/0052_plugin_v2_receipts.py downgrade(). UNVERIFIED.
-- Never silently delete an audit trail. The runtime can be disabled without downgrade.
-- FORCE RLS is lifted first so the owner sees every row in the emptiness check.
ALTER TABLE extensions.plugin_v2_receipts NO FORCE ROW LEVEL SECURITY;
DO $$
BEGIN
  IF EXISTS (SELECT 1 FROM extensions.plugin_v2_receipts) THEN
    RAISE EXCEPTION 'Export and explicitly archive plugin receipts before downgrade';
  END IF;
END
$$;
DROP TABLE extensions.plugin_v2_receipts;
