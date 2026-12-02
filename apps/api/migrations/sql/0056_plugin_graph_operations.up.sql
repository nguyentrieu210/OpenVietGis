-- revision: 0056_plugin_graph_operations
-- down_revision: 0055_plugin_sandbox_commerce
-- Draft converted from versions/0056_plugin_graph_operations.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
CREATE TABLE extensions.plugin_graph_installs (
  organization_id uuid NOT NULL REFERENCES org.organizations(id) ON DELETE RESTRICT,
  request_id uuid NOT NULL, actor_id uuid NOT NULL,
  plan_digest varchar(64) NOT NULL CHECK(plan_digest ~ '^[a-f0-9]{64}$'),
  catalog_epoch bigint NOT NULL CHECK(catalog_epoch BETWEEN 1 AND 9007199254740991),
  receipt jsonb NOT NULL CHECK(jsonb_typeof(receipt)='object' AND octet_length(receipt::text)<=262144),
  created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
  PRIMARY KEY(organization_id,request_id)
);

CREATE TABLE extensions.plugin_graph_switches (
  organization_id uuid NOT NULL, project_id uuid NOT NULL, request_id uuid NOT NULL,
  actor_id uuid NOT NULL, plan_digest varchar(64) NOT NULL CHECK(plan_digest ~ '^[a-f0-9]{64}$'),
  catalog_epoch bigint NOT NULL CHECK(catalog_epoch BETWEEN 1 AND 9007199254740991),
  receipt jsonb NOT NULL CHECK(jsonb_typeof(receipt)='object' AND octet_length(receipt::text)<=262144),
  created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
  PRIMARY KEY(organization_id,project_id,request_id),
  FOREIGN KEY(organization_id,project_id) REFERENCES workspace.projects(organization_id,id) ON DELETE RESTRICT
);

ALTER TABLE extensions.plugin_graph_installs ENABLE ROW LEVEL SECURITY;
ALTER TABLE extensions.plugin_graph_installs FORCE ROW LEVEL SECURITY;
CREATE POLICY graph_read ON extensions.plugin_graph_installs FOR SELECT TO openvietgis_runtime USING (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid AND NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid IS NOT NULL AND NULLIF(current_setting('openvietgis.project_id',true),'') IS NULL);
CREATE POLICY graph_insert ON extensions.plugin_graph_installs FOR INSERT TO openvietgis_runtime WITH CHECK (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid AND NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid IS NOT NULL AND NULLIF(current_setting('openvietgis.project_id',true),'') IS NULL AND actor_id=NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid);
GRANT SELECT,INSERT ON extensions.plugin_graph_installs TO openvietgis_runtime;

ALTER TABLE extensions.plugin_graph_switches ENABLE ROW LEVEL SECURITY;
ALTER TABLE extensions.plugin_graph_switches FORCE ROW LEVEL SECURITY;
CREATE POLICY graph_read ON extensions.plugin_graph_switches FOR SELECT TO openvietgis_runtime USING (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid AND NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid IS NOT NULL AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid AND NOT gis_access.scoped(organization_id,project_id));
CREATE POLICY graph_insert ON extensions.plugin_graph_switches FOR INSERT TO openvietgis_runtime WITH CHECK (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid AND NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid IS NOT NULL AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid AND NOT gis_access.scoped(organization_id,project_id) AND actor_id=NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid);
GRANT SELECT,INSERT ON extensions.plugin_graph_switches TO openvietgis_runtime;

CREATE INDEX plugin_graph_installs_epoch ON extensions.plugin_graph_installs(organization_id,catalog_epoch DESC);

CREATE INDEX plugin_graph_switches_epoch ON extensions.plugin_graph_switches(organization_id,project_id,catalog_epoch DESC);
