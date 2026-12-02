-- revision: 0045_postgis_bbox_leakproof
-- down_revision: 0044_gis_acl_statement_scope
-- Draft converted from versions/0045_postgis_bbox_leakproof.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
ALTER FUNCTION geometry_overlaps(geometry, geometry) LEAKPROOF;
