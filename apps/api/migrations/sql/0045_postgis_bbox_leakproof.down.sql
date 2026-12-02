-- revision: 0045_postgis_bbox_leakproof
-- Draft converted from versions/0045_postgis_bbox_leakproof.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
ALTER FUNCTION geometry_overlaps(geometry, geometry) NOT LEAKPROOF;
