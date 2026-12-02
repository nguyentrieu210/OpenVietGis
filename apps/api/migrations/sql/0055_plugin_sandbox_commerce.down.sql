-- revision: 0055_plugin_sandbox_commerce
-- Converted from versions/0055_plugin_sandbox_commerce.py downgrade(). UNVERIFIED.
-- FORCE RLS is lifted per table before its emptiness check (owner would otherwise see no rows).
ALTER TABLE extensions.plugin_sandbox_orders NO FORCE ROW LEVEL SECURITY;
DO $$
BEGIN
  IF EXISTS (SELECT 1 FROM extensions.plugin_sandbox_orders) THEN
    RAISE EXCEPTION 'Archive sandbox accounting records before downgrade';
  END IF;
END
$$;
ALTER TABLE extensions.plugin_sandbox_events NO FORCE ROW LEVEL SECURITY;
DO $$
BEGIN
  IF EXISTS (SELECT 1 FROM extensions.plugin_sandbox_events) THEN
    RAISE EXCEPTION 'Archive sandbox accounting records before downgrade';
  END IF;
END
$$;
DROP TABLE extensions.plugin_sandbox_events;
DROP TABLE extensions.plugin_sandbox_orders;
