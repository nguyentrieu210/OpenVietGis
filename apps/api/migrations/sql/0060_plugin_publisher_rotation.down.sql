-- revision: 0060_plugin_publisher_rotation
-- Converted from versions/0060_plugin_publisher_rotation.py downgrade(). UNVERIFIED.
ALTER TABLE extensions.marketplace_publisher_rotations NO FORCE ROW LEVEL SECURITY;
DO $$
BEGIN
  IF EXISTS (SELECT 1 FROM extensions.marketplace_publisher_rotations) THEN
    RAISE EXCEPTION 'Preserve historical signing keys before downgrade';
  END IF;
END
$$;
DROP TABLE extensions.marketplace_publisher_rotations;
REVOKE UPDATE(public_key,key_revision) ON extensions.marketplace_publishers FROM openvietgis_runtime;
DROP POLICY publisher_key_update ON extensions.marketplace_publishers;
DROP TRIGGER snapshot_marketplace_signing_key ON extensions.marketplace_submissions;
DROP FUNCTION extensions.snapshot_marketplace_signing_key();
ALTER TABLE extensions.marketplace_submissions DROP COLUMN signing_public_key;
ALTER TABLE extensions.marketplace_publishers DROP COLUMN key_revision;
