-- revision: 0004_machine_identity
-- down_revision: 0003a_identity_unlink_security
-- Converted from versions/0004_machine_identity.py upgrade(). UNVERIFIED.
-- The permission vocabulary below is the frozen Spec 002 list of the Python file.
CREATE TABLE org.service_principals (
  id UUID NOT NULL,
  organization_id UUID NOT NULL,
  name VARCHAR(200) NOT NULL,
  description TEXT,
  status VARCHAR(32) NOT NULL,
  created_at TIMESTAMP WITH TIME ZONE NOT NULL,
  created_by_actor_type VARCHAR(32) NOT NULL,
  created_by_actor_id UUID,
  revoked_at TIMESTAMP WITH TIME ZONE,
  PRIMARY KEY (id),
  CONSTRAINT fk_service_principals_organization FOREIGN KEY (organization_id)
    REFERENCES org.organizations (id) ON DELETE CASCADE,
  CONSTRAINT uq_service_principals_organization_id_id UNIQUE (organization_id, id),
  CONSTRAINT uq_service_principals_organization_name UNIQUE (organization_id, name),
  CONSTRAINT ck_service_principals_status CHECK (status IN ('active','revoked')),
  CONSTRAINT ck_service_principals_revoked_state
    CHECK ((status = 'revoked') = (revoked_at IS NOT NULL)),
  CONSTRAINT ck_service_principals_actor_type
    CHECK (created_by_actor_type IN ('human','service_principal','system')),
  CONSTRAINT ck_service_principals_actor_id
    CHECK (created_by_actor_type = 'system' OR created_by_actor_id IS NOT NULL)
);

CREATE TABLE org.service_credentials (
  id UUID NOT NULL,
  organization_id UUID NOT NULL,
  service_principal_id UUID NOT NULL,
  name VARCHAR(200) NOT NULL,
  prefix VARCHAR(64) NOT NULL,
  secret_hash BYTEA NOT NULL,
  permission_ceiling TEXT[],
  created_at TIMESTAMP WITH TIME ZONE NOT NULL,
  expires_at TIMESTAMP WITH TIME ZONE,
  last_used_at TIMESTAMP WITH TIME ZONE,
  revoked_at TIMESTAMP WITH TIME ZONE,
  PRIMARY KEY (id),
  CONSTRAINT fk_service_credentials_principal_same_org
    FOREIGN KEY (organization_id, service_principal_id)
    REFERENCES org.service_principals (organization_id, id) ON DELETE CASCADE,
  CONSTRAINT uq_service_credentials_organization_id_id UNIQUE (organization_id, id),
  CONSTRAINT uq_service_credentials_prefix UNIQUE (prefix),
  CONSTRAINT ck_service_credentials_hash_length CHECK (octet_length(secret_hash) = 32),
  CONSTRAINT ck_service_credentials_prefix_length CHECK (length(prefix) >= 8),
  CONSTRAINT ck_service_credentials_expiry CHECK (expires_at IS NULL OR expires_at > created_at),
  CONSTRAINT ck_service_credentials_permission_ceiling CHECK (
    permission_ceiling IS NULL OR permission_ceiling <@ ARRAY[
      'organization.read','organization.manage_members','organization.manage_settings',
      'organization.lifecycle','organization.owner.transfer','organization.delete',
      'authorization.manage_grants','invitation.manage','service_principal.manage',
      'audit.read','workspace.read','workspace.manage','project.read','project.edit',
      'project.manage','project.move_workspace','project.archive','project.delete',
      'project.share']::text[])
);

ALTER TABLE org.resource_grants
  ADD CONSTRAINT fk_resource_grants_service_principal_same_org
  FOREIGN KEY (organization_id, service_principal_id)
  REFERENCES org.service_principals (organization_id, id) ON DELETE CASCADE;

GRANT SELECT, INSERT, UPDATE ON org.service_principals TO openvietgis_runtime;
ALTER TABLE org.service_principals ENABLE ROW LEVEL SECURITY;
ALTER TABLE org.service_principals FORCE ROW LEVEL SECURITY;
CREATE POLICY service_principals_tenant ON org.service_principals
FOR ALL TO openvietgis_runtime
USING (organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid)
WITH CHECK (organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid);

GRANT SELECT, INSERT, UPDATE ON org.service_credentials TO openvietgis_runtime;
ALTER TABLE org.service_credentials ENABLE ROW LEVEL SECURITY;
ALTER TABLE org.service_credentials FORCE ROW LEVEL SECURITY;
CREATE POLICY service_credentials_tenant ON org.service_credentials
FOR ALL TO openvietgis_runtime
USING (organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid)
WITH CHECK (organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid);
