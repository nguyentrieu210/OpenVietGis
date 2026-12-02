"""SPEC 085 §04A project publish, clone and lineage: staged lifecycle schema.

UNVERIFIED: not executed against PostgreSQL.

A published project is first created with the new `staged` status. Staged
projects are invisible to lists, reads and every normal write path; only the
publisher's open publication may stage layers and features into it. The commit
step verifies the staged inventory against the signed manifest and flips the
project to `active` in one transaction, so an interrupted publish never looks
like a finished one. Lineage rows are immutable provenance (publish from a local
store, clone from another project); they never grant access to the origin.
"""

from alembic import op

revision = "0069_project_publish_lineage"
down_revision = "0068_branch_review_lifecycle"
branch_labels = None
depends_on = None

TENANT = "organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid"


def upgrade():
    op.execute("""
      ALTER TABLE workspace.projects DROP CONSTRAINT ck_projects_status;
      ALTER TABLE workspace.projects
        ADD CONSTRAINT ck_projects_status
          CHECK (status IN ('active','archived','deleted','staged'));
      CREATE TABLE workspace.project_publications (
        organization_id uuid NOT NULL, id uuid NOT NULL, project_id uuid NOT NULL,
        operation_id uuid NOT NULL, requested_by uuid NOT NULL,
        origin_ref varchar(200) NOT NULL,
        manifest jsonb NOT NULL, manifest_sha256 varchar(64) NOT NULL,
        status varchar(16) NOT NULL DEFAULT 'staged',
        layer_map jsonb,
        expires_at timestamptz NOT NULL,
        created_at timestamptz NOT NULL DEFAULT now(),
        updated_at timestamptz NOT NULL DEFAULT now(),
        committed_at timestamptz, aborted_at timestamptz,
        PRIMARY KEY(organization_id,id),
        UNIQUE(organization_id,requested_by,operation_id),
        UNIQUE(organization_id,project_id),
        FOREIGN KEY(organization_id,project_id)
          REFERENCES workspace.projects(organization_id,id) ON DELETE RESTRICT,
        CHECK(status IN ('staged','committed','aborted')),
        CHECK(jsonb_typeof(manifest)='object'),
        CHECK(manifest_sha256 ~ '^[a-f0-9]{64}$'),
        CHECK((status='committed') = (committed_at IS NOT NULL)),
        CHECK((status='aborted') = (aborted_at IS NOT NULL)),
        CHECK((status='committed') = (layer_map IS NOT NULL))
      );
      CREATE INDEX ix_project_publications_actor
        ON workspace.project_publications(organization_id,requested_by,status);
      CREATE TABLE workspace.project_lineage (
        organization_id uuid NOT NULL, project_id uuid NOT NULL,
        relation varchar(16) NOT NULL, origin_kind varchar(16) NOT NULL,
        origin_ref varchar(200), origin_project_id uuid, origin_revision varchar(64),
        operation_id uuid NOT NULL, actor_id uuid NOT NULL,
        feature_id_policy varchar(16) NOT NULL DEFAULT 'preserve',
        layer_map jsonb NOT NULL DEFAULT '[]'::jsonb,
        completeness jsonb NOT NULL,
        created_at timestamptz NOT NULL DEFAULT now(),
        PRIMARY KEY(organization_id,project_id),
        UNIQUE(organization_id,actor_id,operation_id),
        FOREIGN KEY(organization_id,project_id)
          REFERENCES workspace.projects(organization_id,id) ON DELETE RESTRICT,
        FOREIGN KEY(organization_id,origin_project_id)
          REFERENCES workspace.projects(organization_id,id) ON DELETE RESTRICT,
        CHECK(relation IN ('publish','clone')),
        CHECK(origin_kind IN ('local','project')),
        CHECK((relation='publish') = (origin_kind='local')),
        CHECK((origin_kind='local' AND origin_ref IS NOT NULL AND origin_project_id IS NULL)
              OR (origin_kind='project' AND origin_project_id IS NOT NULL)),
        CHECK(feature_id_policy IN ('preserve')),
        CHECK(jsonb_typeof(layer_map)='array'),
        CHECK(jsonb_typeof(completeness)='object')
      );
      CREATE INDEX ix_project_lineage_origin
        ON workspace.project_lineage(organization_id,origin_project_id)
        WHERE origin_project_id IS NOT NULL;
    """)
    for table in ["project_publications", "project_lineage"]:
        op.execute(f"ALTER TABLE workspace.{table} ENABLE ROW LEVEL SECURITY")
        op.execute(f"ALTER TABLE workspace.{table} FORCE ROW LEVEL SECURITY")
        op.execute(
            f"CREATE POLICY {table}_tenant ON workspace.{table} FOR ALL TO openvietgis_runtime "
            f"USING({TENANT}) WITH CHECK({TENANT})"
        )
    op.execute("GRANT SELECT,INSERT,UPDATE ON workspace.project_publications TO openvietgis_runtime")
    op.execute("GRANT SELECT,INSERT ON workspace.project_lineage TO openvietgis_runtime")


def downgrade():
    op.execute("""
      DROP TABLE workspace.project_lineage;
      DROP TABLE workspace.project_publications;
      UPDATE workspace.projects
         SET status='deleted', deleted_at=COALESCE(deleted_at, now())
       WHERE status='staged';
      ALTER TABLE workspace.projects DROP CONSTRAINT ck_projects_status;
      ALTER TABLE workspace.projects
        ADD CONSTRAINT ck_projects_status CHECK (status IN ('active','archived','deleted'));
    """)
