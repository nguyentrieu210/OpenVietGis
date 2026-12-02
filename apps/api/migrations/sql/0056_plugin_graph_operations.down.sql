-- revision: 0056_plugin_graph_operations
-- Converted from versions/0056_plugin_graph_operations.py downgrade(). UNVERIFIED.
ALTER TABLE extensions.plugin_graph_switches NO FORCE ROW LEVEL SECURITY;
DO $$
BEGIN
  IF EXISTS (SELECT 1 FROM extensions.plugin_graph_switches) THEN
    RAISE EXCEPTION 'Archive plugin graph operation receipts before downgrade';
  END IF;
END
$$;
DROP TABLE extensions.plugin_graph_switches;
ALTER TABLE extensions.plugin_graph_installs NO FORCE ROW LEVEL SECURITY;
DO $$
BEGIN
  IF EXISTS (SELECT 1 FROM extensions.plugin_graph_installs) THEN
    RAISE EXCEPTION 'Archive plugin graph operation receipts before downgrade';
  END IF;
END
$$;
DROP TABLE extensions.plugin_graph_installs;
