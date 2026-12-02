-- revision: 0034_tile_feature_index
-- down_revision: 0033_tileset_provenance
-- Draft converted from versions/0034_tile_feature_index.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
ALTER TABLE spatial.tileset_contents ADD COLUMN feature_index jsonb NOT NULL
          DEFAULT '[]'::jsonb CHECK(jsonb_typeof(feature_index)='array');
