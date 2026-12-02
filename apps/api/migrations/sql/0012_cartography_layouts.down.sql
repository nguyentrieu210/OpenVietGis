-- revision: 0012_cartography_layouts
-- Draft converted from versions/0012_cartography_layouts.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
DROP TABLE cartography.print_exports;

DROP TABLE cartography.print_layouts;

DROP TABLE cartography.layer_styles;

DROP FUNCTION cartography.reject_export_mutation();

DROP SCHEMA cartography;
