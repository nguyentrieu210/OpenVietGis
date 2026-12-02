-- revision: hn_0003_performance_indexes
-- Draft converted from versions/0003_performance_indexes.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
DROP INDEX IF EXISTS house_numbering.ix_hn_evidence_number;

DROP INDEX IF EXISTS house_numbering.ix_hn_evidence_building_recent;

DROP INDEX IF EXISTS house_numbering.ix_hn_numbers_text_current;

DROP INDEX IF EXISTS house_numbering.ix_hn_numbers_building_current;

DROP INDEX IF EXISTS house_numbering.ix_hn_buildings_parcel_active;

DROP INDEX IF EXISTS house_numbering.ix_hn_buildings_route_active;
