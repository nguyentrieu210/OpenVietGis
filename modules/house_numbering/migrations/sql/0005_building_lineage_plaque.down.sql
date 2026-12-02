-- revision: hn_0005_building_lineage_plaque
-- Draft converted from versions/0005_building_lineage_plaque.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
DROP TABLE IF EXISTS house_numbering.building_lineage;

ALTER TABLE house_numbering.buildings
        DROP CONSTRAINT IF EXISTS ck_hn_building_plaque_status,
        DROP COLUMN plaque_updated_at,
        DROP COLUMN plaque_status;
