-- revision: 0019_extension_history
-- Converted from versions/0019_extension_history.py downgrade(). UNVERIFIED.
-- Never discard attributable post-upgrade data/history during ordinary
-- rollback. An operator must restore a verified pre-upgrade backup instead.
ALTER TABLE extensions.record_revisions NO FORCE ROW LEVEL SECURITY;
ALTER TABLE extensions.activation_events NO FORCE ROW LEVEL SECURITY;
ALTER TABLE extensions.import_receipts NO FORCE ROW LEVEL SECURITY;
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM extensions.record_revisions WHERE event <> 'legacy_baseline')
       OR EXISTS (SELECT 1 FROM extensions.activation_events
                  WHERE event <> 'legacy_baseline')
       OR EXISTS (SELECT 1 FROM extensions.import_receipts)
    THEN RAISE EXCEPTION 'R014 history exists; restore pre-upgrade backup for rollback';
    END IF;
END $$;
DROP TABLE extensions.import_receipts;
DROP TABLE extensions.activation_events;
DROP TABLE extensions.record_revisions;

DROP INDEX IF EXISTS extensions.uq_ext_record_operation;
ALTER TABLE extensions.project_activations
  DROP CONSTRAINT IF EXISTS ck_ext_activation_revision,
  DROP CONSTRAINT fk_ext_activation_manifest_owner,
  DROP CONSTRAINT uq_ext_activation_owner_id,
  DROP COLUMN disabled_at,
  DROP COLUMN disabled_by_actor_id,
  DROP COLUMN revision;
ALTER TABLE extensions.records
  DROP CONSTRAINT fk_ext_record_manifest,
  DROP CONSTRAINT uq_ext_record_owner_id,
  DROP CONSTRAINT IF EXISTS ck_ext_record_revision,
  DROP COLUMN updated_by_actor_id,
  DROP COLUMN operation_id,
  DROP COLUMN manifest_id,
  DROP COLUMN revision,
  DROP COLUMN link_context;
ALTER TABLE extensions.manifests
  DROP CONSTRAINT uq_ext_manifest_owner_id,
  DROP COLUMN ui_contributions;

GRANT UPDATE ON extensions.manifests TO openvietgis_runtime;
GRANT UPDATE, DELETE ON extensions.records TO openvietgis_runtime;
