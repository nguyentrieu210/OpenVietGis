-- revision: 0033_tileset_provenance
-- down_revision: 0032_tilesets
-- Draft converted from versions/0033_tileset_provenance.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
ALTER TABLE spatial.tilesets ADD COLUMN provenance jsonb NOT NULL DEFAULT '{}'::jsonb
          CHECK(jsonb_typeof(provenance)='object');
