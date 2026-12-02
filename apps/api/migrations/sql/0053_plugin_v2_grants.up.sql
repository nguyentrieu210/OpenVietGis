-- revision: 0053_plugin_v2_grants
-- down_revision: 0052_plugin_v2_receipts
-- Draft converted from versions/0053_plugin_v2_grants.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
CREATE TABLE extensions.plugin_v2_grant_events (
  sequence bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  organization_id uuid NOT NULL, project_id uuid NOT NULL,
  activation_id uuid NOT NULL, activation_revision bigint NOT NULL CHECK (activation_revision > 0),
  manifest_id uuid NOT NULL, actor_id uuid NOT NULL,
  release_digest varchar(64) NOT NULL CHECK (release_digest ~ '^[a-f0-9]{64}$'),
  enabled boolean NOT NULL, created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
  FOREIGN KEY (organization_id,project_id,activation_id)
    REFERENCES extensions.project_activations(organization_id,project_id,id) ON DELETE RESTRICT,
  FOREIGN KEY (organization_id,manifest_id)
    REFERENCES extensions.manifests(organization_id,id) ON DELETE RESTRICT
);

CREATE INDEX plugin_v2_grants_latest ON extensions.plugin_v2_grant_events (organization_id,project_id,activation_id,sequence DESC);

ALTER TABLE extensions.plugin_v2_grant_events ENABLE ROW LEVEL SECURITY;

ALTER TABLE extensions.plugin_v2_grant_events FORCE ROW LEVEL SECURITY;

CREATE POLICY plugin_v2_grant_read ON extensions.plugin_v2_grant_events FOR SELECT TO openvietgis_runtime USING (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
AND NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid IS NOT NULL
AND NOT gis_access.scoped(organization_id,project_id));

CREATE POLICY plugin_v2_grant_insert ON extensions.plugin_v2_grant_events
  FOR INSERT TO openvietgis_runtime
  WITH CHECK (
    organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
AND NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid IS NOT NULL
AND NOT gis_access.scoped(organization_id,project_id) AND actor_id=NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid
  );

GRANT SELECT,INSERT ON extensions.plugin_v2_grant_events TO openvietgis_runtime;

GRANT USAGE ON SEQUENCE extensions.plugin_v2_grant_events_sequence_seq TO openvietgis_runtime;
