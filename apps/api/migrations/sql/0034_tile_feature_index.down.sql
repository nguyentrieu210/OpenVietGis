-- revision: 0034_tile_feature_index
-- Draft converted from versions/0034_tile_feature_index.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
ALTER TABLE spatial.tileset_contents DROP COLUMN feature_index;

-- Assets with a removed index must not advertise picking on subsequent upgrade.

UPDATE spatial.tilesets SET provenance=provenance-'feature_picking'
        WHERE provenance ? 'feature_picking';
