-- revision: 0030_model_vault
-- down_revision: 0029_cad_documents
-- Draft converted from versions/0030_model_vault.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
CREATE TABLE spatial.model_assets (
            organization_id uuid NOT NULL, project_id uuid NOT NULL, id uuid NOT NULL,
            filename varchar(180) NOT NULL,
            format varchar(4) NOT NULL CHECK(format IN ('glb','gltf')),
            sha256 char(64) NOT NULL CHECK(sha256 ~ '^[0-9a-f]{64}$'),
            byte_size integer NOT NULL CHECK(byte_size BETWEEN 1 AND 10485760),
            payload bytea NOT NULL CHECK(octet_length(payload)=byte_size),
            actor_id uuid NOT NULL, created_at timestamptz NOT NULL DEFAULT now(),
            PRIMARY KEY(organization_id,project_id,id),
            FOREIGN KEY(organization_id,project_id)
                REFERENCES workspace.projects(organization_id,id) ON DELETE CASCADE
        );
        CREATE TABLE spatial.model_placements (
            organization_id uuid NOT NULL, project_id uuid NOT NULL, model_id uuid NOT NULL,
            version integer NOT NULL CHECK(version BETWEEN 1 AND 50),
            profile jsonb NOT NULL CHECK(jsonb_typeof(profile)='object'),
            actor_id uuid NOT NULL, created_at timestamptz NOT NULL DEFAULT now(),
            PRIMARY KEY(organization_id,project_id,model_id,version),
            FOREIGN KEY(organization_id,project_id,model_id)
                REFERENCES spatial.model_assets(organization_id,project_id,id) ON DELETE CASCADE
        );

ALTER TABLE spatial.model_assets ENABLE ROW LEVEL SECURITY;

ALTER TABLE spatial.model_assets FORCE ROW LEVEL SECURITY;

CREATE POLICY model_scope ON spatial.model_assets FOR ALL TO openvietgis_runtime
          USING(organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
            AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
            AND NOT gis_access.scoped(organization_id,project_id))
          WITH CHECK(organization_id=
            NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
            AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
            AND NOT gis_access.scoped(organization_id,project_id));

GRANT SELECT,INSERT ON spatial.model_assets TO openvietgis_runtime;

ALTER TABLE spatial.model_placements ENABLE ROW LEVEL SECURITY;

ALTER TABLE spatial.model_placements FORCE ROW LEVEL SECURITY;

CREATE POLICY model_scope ON spatial.model_placements FOR ALL TO openvietgis_runtime
          USING(organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
            AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
            AND NOT gis_access.scoped(organization_id,project_id))
          WITH CHECK(organization_id=
            NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
            AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
            AND NOT gis_access.scoped(organization_id,project_id));

GRANT SELECT,INSERT ON spatial.model_placements TO openvietgis_runtime;
