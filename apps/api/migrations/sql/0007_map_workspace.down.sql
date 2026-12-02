-- revision: 0007_map_workspace
-- Draft converted from versions/0007_map_workspace.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
ALTER TABLE maps.project_maps DROP CONSTRAINT fk_map_current_revision;

ALTER TABLE maps.map_operations DROP CONSTRAINT fk_operation_revision;

DROP TABLE maps.map_revisions;

DROP TABLE maps.map_operations;

DROP TABLE maps.project_maps;

DROP FUNCTION maps.check_revision_evidence();

DROP FUNCTION maps.check_current_revision();

DROP FUNCTION maps.valid_configuration(jsonb);

DROP FUNCTION maps.valid_number(jsonb,numeric,numeric);

DROP SCHEMA maps;
