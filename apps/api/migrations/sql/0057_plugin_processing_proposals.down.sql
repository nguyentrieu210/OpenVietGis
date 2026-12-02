-- revision: 0057_plugin_processing_proposals
-- Converted from versions/0057_plugin_processing_proposals.py downgrade(). UNVERIFIED.
ALTER TABLE extensions.plugin_processing_approvals NO FORCE ROW LEVEL SECURITY;
DO $$
BEGIN
  IF EXISTS (SELECT 1 FROM extensions.plugin_processing_approvals) THEN
    RAISE EXCEPTION 'Archive plugin processing evidence before downgrade';
  END IF;
END
$$;
DROP TABLE extensions.plugin_processing_approvals;
ALTER TABLE extensions.plugin_processing_proposals NO FORCE ROW LEVEL SECURITY;
DO $$
BEGIN
  IF EXISTS (SELECT 1 FROM extensions.plugin_processing_proposals) THEN
    RAISE EXCEPTION 'Archive plugin processing evidence before downgrade';
  END IF;
END
$$;
DROP TABLE extensions.plugin_processing_proposals;
