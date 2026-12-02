-- revision: 0069_project_publish_lineage
-- Draft converted from versions/0069_project_publish_lineage.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
-- Order: policy and function first (they read the publications table), then the

-- lineage and publication tables, then staged rows are retired (never deleted: they

-- may own staged data) with a unique slug, and only then is the full slug constraint

-- restored. Committed projects are untouched.

DROP POLICY projects_staged_hidden ON workspace.projects;
      DROP FUNCTION workspace.staged_project_visible(uuid, uuid);
      DROP TABLE workspace.project_lineage;
      DROP TABLE workspace.project_publications;
      UPDATE workspace.projects
         SET status='deleted', deleted_at=COALESCE(deleted_at, now()),
             slug=left(slug,70) || '-staged-' || id::text
       WHERE status='staged';
      DROP INDEX workspace.uq_projects_organization_slug_settled;
      ALTER TABLE workspace.projects
        ADD CONSTRAINT uq_projects_organization_slug UNIQUE (organization_id, slug);
      ALTER TABLE workspace.projects DROP CONSTRAINT ck_projects_status;
      ALTER TABLE workspace.projects
        ADD CONSTRAINT ck_projects_status CHECK (status IN ('active','archived','deleted'));
