-- revision: 0055_plugin_sandbox_commerce
-- down_revision: 0054_plugin_v2_dependency_lock
-- Draft converted from versions/0055_plugin_sandbox_commerce.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
CREATE TABLE extensions.plugin_sandbox_orders (
  organization_id uuid NOT NULL REFERENCES org.organizations(id) ON DELETE RESTRICT,
  id uuid NOT NULL, actor_id uuid NOT NULL,
  release_digest varchar(64) NOT NULL CHECK(release_digest ~ '^[a-f0-9]{64}$'),
  quote jsonb NOT NULL CHECK(jsonb_typeof(quote)='object' AND octet_length(quote::text)<=4096),
  created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
  PRIMARY KEY(organization_id,id)
);

CREATE TABLE extensions.plugin_sandbox_events (
  organization_id uuid NOT NULL, order_id uuid NOT NULL,
  sequence bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  provider_event_id varchar(128) NOT NULL,
  payload jsonb NOT NULL CHECK(jsonb_typeof(payload)='object' AND octet_length(payload::text)<=4096),
  signature varchar(88) NOT NULL CHECK(length(signature)=88),
  receipt jsonb NOT NULL CHECK(jsonb_typeof(receipt)='object' AND octet_length(receipt::text)<=4096),
  recorded_at timestamptz NOT NULL DEFAULT clock_timestamp(),
  UNIQUE(organization_id,provider_event_id),
  FOREIGN KEY(organization_id,order_id) REFERENCES extensions.plugin_sandbox_orders(organization_id,id) ON DELETE RESTRICT
);

CREATE INDEX plugin_sandbox_events_order ON extensions.plugin_sandbox_events(organization_id,order_id,sequence);

ALTER TABLE extensions.plugin_sandbox_orders ENABLE ROW LEVEL SECURITY;

ALTER TABLE extensions.plugin_sandbox_orders FORCE ROW LEVEL SECURITY;

CREATE POLICY sandbox_read ON extensions.plugin_sandbox_orders FOR SELECT TO openvietgis_runtime USING (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
AND NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid IS NOT NULL
AND NULLIF(current_setting('openvietgis.project_id',true),'') IS NULL);

CREATE POLICY sandbox_insert ON extensions.plugin_sandbox_orders FOR INSERT TO openvietgis_runtime WITH CHECK (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
AND NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid IS NOT NULL
AND NULLIF(current_setting('openvietgis.project_id',true),'') IS NULL AND actor_id=NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid);

GRANT SELECT,INSERT ON extensions.plugin_sandbox_orders TO openvietgis_runtime;

ALTER TABLE extensions.plugin_sandbox_events ENABLE ROW LEVEL SECURITY;

ALTER TABLE extensions.plugin_sandbox_events FORCE ROW LEVEL SECURITY;

CREATE POLICY sandbox_read ON extensions.plugin_sandbox_events FOR SELECT TO openvietgis_runtime USING (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
AND NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid IS NOT NULL
AND NULLIF(current_setting('openvietgis.project_id',true),'') IS NULL);

CREATE POLICY sandbox_insert ON extensions.plugin_sandbox_events FOR INSERT TO openvietgis_runtime WITH CHECK (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
AND NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid IS NOT NULL
AND NULLIF(current_setting('openvietgis.project_id',true),'') IS NULL);

GRANT SELECT,INSERT ON extensions.plugin_sandbox_events TO openvietgis_runtime;

GRANT USAGE ON SEQUENCE extensions.plugin_sandbox_events_sequence_seq TO openvietgis_runtime;
