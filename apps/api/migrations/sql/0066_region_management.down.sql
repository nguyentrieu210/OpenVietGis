-- revision: 0066_region_management
-- Draft converted from versions/0066_region_management.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
ALTER TABLE gis_access.rules DROP CONSTRAINT ck_gis_rules_region_link,
        DROP CONSTRAINT fk_gis_rules_region, DROP COLUMN region_revision, DROP COLUMN region_id;
      DROP TABLE gis_access.region_assignments;
      DROP TABLE gis_access.regions;
