-- revision: 0021_professional_tools
-- down_revision: 0020_manual_layers
-- Draft converted from versions/0021_professional_tools.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
CREATE INDEX ix_reference_features_geometry ON spatial.reference_features USING gist (geometry) WHERE geometry_state='present';

ALTER TABLE cartography.print_layouts DROP CONSTRAINT ck_layout_paper;

ALTER TABLE cartography.print_layouts ADD CONSTRAINT ck_layout_paper CHECK (paper_size IN ('A0','A1','A2','A3','A4'));
