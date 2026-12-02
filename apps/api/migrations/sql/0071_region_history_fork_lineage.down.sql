-- revision: 0071_region_history_fork_lineage
-- Draft converted from versions/0071_region_history_fork_lineage.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
-- Fails (by design) while a fork lineage row exists; retire those projects first.

ALTER TABLE workspace.project_lineage
        DROP CONSTRAINT ck_project_lineage_relation,
        ADD CONSTRAINT project_lineage_relation_check CHECK(relation IN ('publish','clone'));
      DROP TABLE gis_access.region_revisions;
