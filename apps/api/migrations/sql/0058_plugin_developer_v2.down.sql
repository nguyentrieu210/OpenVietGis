-- revision: 0058_plugin_developer_v2
-- Converted from versions/0058_plugin_developer_v2.py downgrade(). UNVERIFIED.
ALTER TABLE extensions.marketplace_v2_withdrawals NO FORCE ROW LEVEL SECURITY;
DO $$
BEGIN
  IF EXISTS (SELECT 1 FROM extensions.marketplace_v2_withdrawals) THEN
    RAISE EXCEPTION 'Archive developer release evidence before downgrade';
  END IF;
END
$$;
DROP TABLE extensions.marketplace_v2_withdrawals;
ALTER TABLE extensions.marketplace_v2_submissions NO FORCE ROW LEVEL SECURITY;
DO $$
BEGIN
  IF EXISTS (SELECT 1 FROM extensions.marketplace_v2_submissions) THEN
    RAISE EXCEPTION 'Archive developer release evidence before downgrade';
  END IF;
END
$$;
DROP TABLE extensions.marketplace_v2_submissions;
