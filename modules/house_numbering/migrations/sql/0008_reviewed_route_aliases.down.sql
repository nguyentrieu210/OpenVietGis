-- revision: hn_0008_reviewed_route_aliases
-- Draft converted from versions/0008_reviewed_route_aliases.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
ALTER TABLE house_numbering.routes DROP COLUMN reviewed_aliases;
