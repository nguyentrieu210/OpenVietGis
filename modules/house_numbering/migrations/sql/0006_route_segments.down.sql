-- revision: hn_0006_route_segments
-- Draft converted from versions/0006_route_segments.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
-- Refuse lossy downgrade while grouped routes exist.

DO $$ BEGIN
        IF EXISTS (SELECT 1 FROM house_numbering.routes WHERE jsonb_array_length(segments)>0) THEN
          RAISE EXCEPTION 'Cannot downgrade while routes have segment links';
        END IF;
      END $$;

DROP VIEW house_numbering.route_lines;

DROP FUNCTION house_numbering.resolve_route_line(geometry[]);

ALTER TABLE house_numbering.routes DROP COLUMN segments;
