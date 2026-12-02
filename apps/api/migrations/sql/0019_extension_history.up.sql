-- revision: 0019_extension_history
-- down_revision: 0018_production_ops
-- Converted from versions/0019_extension_history.py upgrade(). UNVERIFIED.
-- Migration owner only: temporarily remove FORCE during the transactional
-- backfill. No runtime role, session or policy is permitted to bypass RLS.
ALTER TABLE extensions.manifests NO FORCE ROW LEVEL SECURITY;
ALTER TABLE extensions.project_activations NO FORCE ROW LEVEL SECURITY;
ALTER TABLE extensions.records NO FORCE ROW LEVEL SECURITY;

ALTER TABLE extensions.manifests
ADD COLUMN ui_contributions jsonb NOT NULL DEFAULT '[]'::jsonb,
ADD CONSTRAINT uq_ext_manifest_owner_id UNIQUE (organization_id, id);
ALTER TABLE extensions.records
ADD COLUMN manifest_id uuid,
ADD COLUMN revision integer NOT NULL DEFAULT 1,
ADD COLUMN link_context jsonb,
ADD COLUMN operation_id uuid NULL,
ADD COLUMN updated_by_actor_id uuid NULL,
ADD CONSTRAINT uq_ext_record_owner_id UNIQUE (organization_id, project_id, id),
ADD CONSTRAINT ck_ext_record_revision CHECK (revision >= 1);
UPDATE extensions.records
SET updated_by_actor_id = created_by_actor_id
WHERE updated_by_actor_id IS NULL;
ALTER TABLE extensions.records
ALTER COLUMN updated_by_actor_id SET NOT NULL;
CREATE UNIQUE INDEX uq_ext_record_operation
ON extensions.records (organization_id, project_id, extension_key, operation_id)
WHERE operation_id IS NOT NULL;
UPDATE extensions.records r
SET manifest_id = a.manifest_id,
    link_context = CASE WHEN r.linked_layer_id IS NOT NULL
      THEN '{"status":"legacy_unpinned"}'::jsonb ELSE NULL END
FROM extensions.project_activations a
WHERE r.organization_id = a.organization_id AND r.project_id = a.project_id
  AND r.extension_key = a.extension_key;
ALTER TABLE extensions.records
ALTER COLUMN manifest_id SET NOT NULL,
ADD CONSTRAINT fk_ext_record_manifest FOREIGN KEY (organization_id, manifest_id)
  REFERENCES extensions.manifests(organization_id, id) ON DELETE RESTRICT;
ALTER TABLE extensions.project_activations
ADD COLUMN revision bigint NOT NULL DEFAULT 1,
ADD COLUMN disabled_by_actor_id uuid NULL,
ADD COLUMN disabled_at timestamptz NULL,
ADD CONSTRAINT ck_ext_activation_revision CHECK (revision > 0),
ADD CONSTRAINT uq_ext_activation_owner_id UNIQUE (organization_id, project_id, id),
ADD CONSTRAINT fk_ext_activation_manifest_owner FOREIGN KEY (organization_id, manifest_id)
  REFERENCES extensions.manifests (organization_id, id) ON DELETE RESTRICT;

CREATE TABLE extensions.record_revisions (
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    record_id uuid NOT NULL,
    revision integer NOT NULL CHECK (revision >= 1),
    manifest_id uuid NOT NULL,
    entity_name varchar(64) NOT NULL,
    payload jsonb NOT NULL,
    linked_layer_id uuid,
    linked_feature_id varchar(128),
    link_context jsonb,
    actor_id uuid NOT NULL,
    event varchar(32) NOT NULL CHECK (
        event IN ('legacy_baseline','create','update','import')
    ),
    occurred_at timestamptz NOT NULL,
    import_origin jsonb,
    PRIMARY KEY (organization_id, project_id, record_id, revision),
    FOREIGN KEY (organization_id, project_id, record_id)
      REFERENCES extensions.records(organization_id, project_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (organization_id, manifest_id)
      REFERENCES extensions.manifests(organization_id, id) ON DELETE RESTRICT
);
INSERT INTO extensions.record_revisions (
    organization_id, project_id, record_id, revision, manifest_id,
    entity_name, payload, linked_layer_id, linked_feature_id, link_context,
    actor_id, event, occurred_at
)
SELECT organization_id, project_id, id, revision, manifest_id,
    entity_name, payload, linked_layer_id, linked_feature_id, link_context,
    created_by_actor_id, 'legacy_baseline', created_at
FROM extensions.records;

CREATE TABLE extensions.activation_events (
    id uuid PRIMARY KEY,
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    activation_id uuid NOT NULL,
    event varchar(32) NOT NULL CHECK (
      event IN ('legacy_baseline','activate','deactivate','transition')
    ),
    previous_manifest_id uuid,
    manifest_id uuid NOT NULL,
    status varchar(32) NOT NULL CHECK (status IN ('active','disabled')),
    actor_id uuid NOT NULL,
    occurred_at timestamptz NOT NULL,
    FOREIGN KEY (organization_id, project_id, activation_id)
      REFERENCES extensions.project_activations(organization_id, project_id, id)
      ON DELETE RESTRICT,
    FOREIGN KEY (organization_id, previous_manifest_id)
      REFERENCES extensions.manifests(organization_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (organization_id, manifest_id)
      REFERENCES extensions.manifests(organization_id, id) ON DELETE RESTRICT
);
INSERT INTO extensions.activation_events (
    id, organization_id, project_id, activation_id, event,
    manifest_id, status, actor_id, occurred_at
)
SELECT id, organization_id, project_id, id, 'legacy_baseline',
    manifest_id, status, activated_by_actor_id, updated_at
FROM extensions.project_activations;

CREATE TABLE extensions.import_receipts (
    id uuid PRIMARY KEY,
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    extension_key varchar(100) NOT NULL,
    manifest_id uuid NOT NULL,
    bundle_sha256 varchar(64) NOT NULL CHECK (bundle_sha256 ~ '^[0-9a-f]{64}$'),
    mappings jsonb NOT NULL,
    actor_id uuid NOT NULL,
    created_at timestamptz NOT NULL,
    UNIQUE (organization_id, project_id, extension_key, bundle_sha256),
    FOREIGN KEY (organization_id, project_id)
      REFERENCES workspace.projects(organization_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (organization_id, manifest_id)
      REFERENCES extensions.manifests(organization_id, id) ON DELETE RESTRICT
);

ALTER TABLE extensions.record_revisions ENABLE ROW LEVEL SECURITY;
ALTER TABLE extensions.record_revisions FORCE ROW LEVEL SECURITY;
CREATE POLICY ext_record_revisions_project_scope ON extensions.record_revisions
FOR ALL TO openvietgis_runtime
USING (
    organization_id = NULLIF(
        current_setting('openvietgis.organization_id', true), '')::uuid
    AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
)
WITH CHECK (
    organization_id = NULLIF(
        current_setting('openvietgis.organization_id', true), '')::uuid
    AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
);
GRANT SELECT, INSERT ON extensions.record_revisions TO openvietgis_runtime;

ALTER TABLE extensions.activation_events ENABLE ROW LEVEL SECURITY;
ALTER TABLE extensions.activation_events FORCE ROW LEVEL SECURITY;
CREATE POLICY ext_activation_events_project_scope ON extensions.activation_events
FOR ALL TO openvietgis_runtime
USING (
    organization_id = NULLIF(
        current_setting('openvietgis.organization_id', true), '')::uuid
    AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
)
WITH CHECK (
    organization_id = NULLIF(
        current_setting('openvietgis.organization_id', true), '')::uuid
    AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
);
GRANT SELECT, INSERT ON extensions.activation_events TO openvietgis_runtime;

ALTER TABLE extensions.import_receipts ENABLE ROW LEVEL SECURITY;
ALTER TABLE extensions.import_receipts FORCE ROW LEVEL SECURITY;
CREATE POLICY ext_import_receipts_project_scope ON extensions.import_receipts
FOR ALL TO openvietgis_runtime
USING (
    organization_id = NULLIF(
        current_setting('openvietgis.organization_id', true), '')::uuid
    AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
)
WITH CHECK (
    organization_id = NULLIF(
        current_setting('openvietgis.organization_id', true), '')::uuid
    AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
);
GRANT SELECT, INSERT ON extensions.import_receipts TO openvietgis_runtime;

ALTER TABLE extensions.manifests FORCE ROW LEVEL SECURITY;
ALTER TABLE extensions.project_activations FORCE ROW LEVEL SECURITY;
ALTER TABLE extensions.records FORCE ROW LEVEL SECURITY;
REVOKE UPDATE ON extensions.manifests FROM openvietgis_runtime;
REVOKE UPDATE, DELETE ON extensions.records FROM openvietgis_runtime;
GRANT UPDATE (
    payload, updated_at, revision, manifest_id, link_context,
    operation_id, updated_by_actor_id
)
  ON extensions.records TO openvietgis_runtime;
