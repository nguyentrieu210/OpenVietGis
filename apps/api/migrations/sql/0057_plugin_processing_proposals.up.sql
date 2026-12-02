-- revision: 0057_plugin_processing_proposals
-- down_revision: 0056_plugin_graph_operations
-- Draft converted from versions/0057_plugin_processing_proposals.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
CREATE TABLE extensions.plugin_processing_proposals (
  id uuid PRIMARY KEY,
  organization_id uuid NOT NULL, project_id uuid NOT NULL, actor_id uuid NOT NULL,
  manifest_id uuid NOT NULL, activation_id uuid NOT NULL, activation_revision bigint NOT NULL CHECK(activation_revision>0),
  release_digest varchar(64) NOT NULL CHECK(release_digest ~ '^[a-f0-9]{64}$'),
  lock_digest varchar(64) NOT NULL CHECK(lock_digest ~ '^[a-f0-9]{64}$'),
  grant_revision bigint NOT NULL CHECK(grant_revision>0), catalog_epoch bigint NOT NULL CHECK(catalog_epoch>0),
  plan jsonb NOT NULL CHECK(jsonb_typeof(plan)='object' AND octet_length(plan::text)<=16384),
  plan_digest varchar(64) NOT NULL CHECK(plan_digest ~ '^[a-f0-9]{64}$'),
  created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
  UNIQUE(organization_id,project_id,id),
  FOREIGN KEY(organization_id,project_id,activation_id) REFERENCES extensions.project_activations(organization_id,project_id,id) ON DELETE RESTRICT,
  FOREIGN KEY(organization_id,manifest_id) REFERENCES extensions.manifests(organization_id,id) ON DELETE RESTRICT
);

CREATE TABLE extensions.plugin_processing_approvals (
  organization_id uuid NOT NULL, project_id uuid NOT NULL, proposal_id uuid NOT NULL,
  actor_id uuid NOT NULL, job_id uuid NOT NULL, approved_at timestamptz NOT NULL DEFAULT clock_timestamp(),
  PRIMARY KEY(organization_id,project_id,proposal_id),
  FOREIGN KEY(organization_id,project_id,proposal_id) REFERENCES extensions.plugin_processing_proposals(organization_id,project_id,id) ON DELETE RESTRICT
);

ALTER TABLE extensions.plugin_processing_proposals ENABLE ROW LEVEL SECURITY;

ALTER TABLE extensions.plugin_processing_proposals FORCE ROW LEVEL SECURITY;

CREATE POLICY processing_read ON extensions.plugin_processing_proposals FOR SELECT TO openvietgis_runtime USING (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
AND actor_id=NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid
AND NOT gis_access.scoped(organization_id,project_id));

CREATE POLICY processing_insert ON extensions.plugin_processing_proposals FOR INSERT TO openvietgis_runtime WITH CHECK (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
AND actor_id=NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid
AND NOT gis_access.scoped(organization_id,project_id));

GRANT SELECT,INSERT ON extensions.plugin_processing_proposals TO openvietgis_runtime;

ALTER TABLE extensions.plugin_processing_approvals ENABLE ROW LEVEL SECURITY;

ALTER TABLE extensions.plugin_processing_approvals FORCE ROW LEVEL SECURITY;

CREATE POLICY processing_read ON extensions.plugin_processing_approvals FOR SELECT TO openvietgis_runtime USING (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
AND actor_id=NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid
AND NOT gis_access.scoped(organization_id,project_id));

CREATE POLICY processing_insert ON extensions.plugin_processing_approvals FOR INSERT TO openvietgis_runtime WITH CHECK (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
AND actor_id=NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid
AND NOT gis_access.scoped(organization_id,project_id));

GRANT SELECT,INSERT ON extensions.plugin_processing_approvals TO openvietgis_runtime;
