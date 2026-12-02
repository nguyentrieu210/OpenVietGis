-- revision: 0021_professional_tools
-- Draft converted from versions/0021_professional_tools.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
ALTER TABLE cartography.print_layouts DROP CONSTRAINT ck_layout_paper;

ALTER TABLE cartography.print_layouts ADD CONSTRAINT ck_layout_paper CHECK (paper_size IN ('A3','A4'));

DROP INDEX spatial.ix_reference_features_geometry;
