-- revision: 0069_project_publish_lineage
-- Draft converted from versions/0069_project_publish_lineage.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
DROP TABLE workspace.project_lineage;
      DROP TABLE workspace.project_publications;
      UPDATE workspace.projects
         SET status='deleted', deleted_at=COALESCE(deleted_at, now())
       WHERE status='staged';
      ALTER TABLE workspace.projects DROP CONSTRAINT ck_projects_status;
      ALTER TABLE workspace.projects
        ADD CONSTRAINT ck_projects_status CHECK (status IN ('active','archived','deleted'));
