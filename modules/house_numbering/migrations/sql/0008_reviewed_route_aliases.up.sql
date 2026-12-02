-- revision: hn_0008_reviewed_route_aliases
-- down_revision: hn_0007_route_lines_fast_path
-- Draft converted from versions/0008_reviewed_route_aliases.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
ALTER TABLE house_numbering.routes ADD COLUMN reviewed_aliases jsonb NOT NULL DEFAULT '[]'::jsonb CHECK (jsonb_typeof(reviewed_aliases)='array');
