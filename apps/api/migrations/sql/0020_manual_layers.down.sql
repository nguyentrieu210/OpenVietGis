-- revision: 0020_manual_layers
-- Draft converted from versions/0020_manual_layers.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
ALTER TABLE spatial.data_sources DROP CONSTRAINT ck_source_kind;

ALTER TABLE spatial.data_sources ADD CONSTRAINT ck_source_kind CHECK (
      (kind IN ('reference_fixture','derived_processing') AND source_asset_id IS NULL)
      OR (kind = 'imported_file' AND source_asset_id IS NOT NULL));
