-- revision: 0061_plugin_license_grants
-- Converted from versions/0061_plugin_license_grants.py downgrade(). UNVERIFIED.
ALTER TABLE extensions.plugin_license_grants NO FORCE ROW LEVEL SECURITY;
DO $$
BEGIN
  IF EXISTS (SELECT 1 FROM extensions.plugin_license_grants) THEN
    RAISE EXCEPTION 'Archive license history before downgrade';
  END IF;
END
$$;
DROP TABLE extensions.plugin_license_grants;
