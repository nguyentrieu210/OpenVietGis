-- revision: 0002_identity_tenant_core
-- down_revision: 0001_foundation_sample
-- Converted from versions/0002_identity_tenant_core.py upgrade(). UNVERIFIED.
CREATE SCHEMA IF NOT EXISTS identity;
CREATE SCHEMA IF NOT EXISTS org;
CREATE SCHEMA IF NOT EXISTS workspace;
CREATE SCHEMA IF NOT EXISTS audit;
CREATE SCHEMA IF NOT EXISTS platform;

CREATE TABLE identity.users (
  id UUID NOT NULL,
  display_name VARCHAR(200) NOT NULL,
  email_snapshot VARCHAR(320),
  status VARCHAR(32) NOT NULL,
  created_at TIMESTAMP WITH TIME ZONE NOT NULL,
  updated_at TIMESTAMP WITH TIME ZONE NOT NULL,
  PRIMARY KEY (id),
  CONSTRAINT ck_users_status CHECK (status IN ('active','disabled'))
);

CREATE TABLE identity.identity_links (
  id UUID NOT NULL,
  user_id UUID NOT NULL,
  issuer TEXT NOT NULL,
  subject TEXT NOT NULL,
  email_snapshot VARCHAR(320),
  email_verified BOOLEAN NOT NULL,
  display_name_snapshot VARCHAR(200),
  created_at TIMESTAMP WITH TIME ZONE NOT NULL,
  last_login_at TIMESTAMP WITH TIME ZONE,
  PRIMARY KEY (id),
  CONSTRAINT fk_identity_links_user FOREIGN KEY (user_id)
    REFERENCES identity.users (id) ON DELETE CASCADE,
  CONSTRAINT uq_identity_links_issuer_subject UNIQUE (issuer, subject)
);

CREATE TABLE identity.web_sessions (
  id UUID NOT NULL,
  user_id UUID NOT NULL,
  identity_link_id UUID NOT NULL,
  secret_hash BYTEA NOT NULL,
  issued_at TIMESTAMP WITH TIME ZONE NOT NULL,
  expires_at TIMESTAMP WITH TIME ZONE NOT NULL,
  last_seen_at TIMESTAMP WITH TIME ZONE,
  revoked_at TIMESTAMP WITH TIME ZONE,
  PRIMARY KEY (id),
  CONSTRAINT fk_web_sessions_user FOREIGN KEY (user_id)
    REFERENCES identity.users (id) ON DELETE CASCADE,
  CONSTRAINT fk_web_sessions_identity_link FOREIGN KEY (identity_link_id)
    REFERENCES identity.identity_links (id) ON DELETE CASCADE
);

CREATE TABLE org.organizations (
  id UUID NOT NULL,
  name VARCHAR(200) NOT NULL,
  slug VARCHAR(120) NOT NULL,
  status VARCHAR(32) NOT NULL,
  created_by_actor_type VARCHAR(32) NOT NULL,
  created_by_actor_id UUID,
  created_at TIMESTAMP WITH TIME ZONE NOT NULL,
  updated_at TIMESTAMP WITH TIME ZONE NOT NULL,
  deleted_at TIMESTAMP WITH TIME ZONE,
  PRIMARY KEY (id),
  CONSTRAINT ck_organizations_status CHECK (status IN ('active','suspended','deleted')),
  CONSTRAINT ck_organizations_actor_type
    CHECK (created_by_actor_type IN ('human','service_principal','system')),
  CONSTRAINT uq_organizations_slug UNIQUE (slug)
);

CREATE TABLE org.organization_memberships (
  id UUID NOT NULL,
  organization_id UUID NOT NULL,
  user_id UUID NOT NULL,
  role VARCHAR(32) NOT NULL,
  status VARCHAR(32) NOT NULL,
  created_at TIMESTAMP WITH TIME ZONE NOT NULL,
  activated_at TIMESTAMP WITH TIME ZONE,
  suspended_at TIMESTAMP WITH TIME ZONE,
  revoked_at TIMESTAMP WITH TIME ZONE,
  PRIMARY KEY (id),
  CONSTRAINT fk_memberships_organization FOREIGN KEY (organization_id)
    REFERENCES org.organizations (id) ON DELETE CASCADE,
  CONSTRAINT fk_memberships_user FOREIGN KEY (user_id)
    REFERENCES identity.users (id) ON DELETE CASCADE,
  CONSTRAINT ck_memberships_role CHECK (role IN ('owner','admin','member','guest')),
  CONSTRAINT ck_memberships_status CHECK (status IN ('active','suspended','revoked')),
  CONSTRAINT uq_memberships_organization_user UNIQUE (organization_id, user_id),
  CONSTRAINT uq_memberships_organization_id_id UNIQUE (organization_id, id)
);

CREATE TABLE workspace.workspaces (
  id UUID NOT NULL,
  organization_id UUID NOT NULL,
  name VARCHAR(200) NOT NULL,
  slug VARCHAR(120) NOT NULL,
  status VARCHAR(32) NOT NULL,
  created_by_actor_type VARCHAR(32) NOT NULL,
  created_by_actor_id UUID,
  created_at TIMESTAMP WITH TIME ZONE NOT NULL,
  updated_at TIMESTAMP WITH TIME ZONE NOT NULL,
  archived_at TIMESTAMP WITH TIME ZONE,
  deleted_at TIMESTAMP WITH TIME ZONE,
  PRIMARY KEY (id),
  CONSTRAINT fk_workspaces_organization FOREIGN KEY (organization_id)
    REFERENCES org.organizations (id) ON DELETE CASCADE,
  CONSTRAINT ck_workspaces_status CHECK (status IN ('active','archived','deleted')),
  CONSTRAINT ck_workspaces_actor_type
    CHECK (created_by_actor_type IN ('human','service_principal','system')),
  CONSTRAINT uq_workspaces_organization_slug UNIQUE (organization_id, slug),
  CONSTRAINT uq_workspaces_organization_id_id UNIQUE (organization_id, id)
);

CREATE TABLE workspace.projects (
  id UUID NOT NULL,
  organization_id UUID NOT NULL,
  workspace_id UUID,
  name VARCHAR(200) NOT NULL,
  slug VARCHAR(120) NOT NULL,
  status VARCHAR(32) NOT NULL,
  created_by_actor_type VARCHAR(32) NOT NULL,
  created_by_actor_id UUID,
  created_at TIMESTAMP WITH TIME ZONE NOT NULL,
  updated_at TIMESTAMP WITH TIME ZONE NOT NULL,
  archived_at TIMESTAMP WITH TIME ZONE,
  deleted_at TIMESTAMP WITH TIME ZONE,
  PRIMARY KEY (id),
  CONSTRAINT fk_projects_organization FOREIGN KEY (organization_id)
    REFERENCES org.organizations (id) ON DELETE CASCADE,
  CONSTRAINT fk_projects_workspace_same_org FOREIGN KEY (organization_id, workspace_id)
    REFERENCES workspace.workspaces (organization_id, id) ON DELETE RESTRICT,
  CONSTRAINT ck_projects_status CHECK (status IN ('active','archived','deleted')),
  CONSTRAINT ck_projects_actor_type
    CHECK (created_by_actor_type IN ('human','service_principal','system')),
  CONSTRAINT uq_projects_organization_slug UNIQUE (organization_id, slug),
  CONSTRAINT uq_projects_organization_id_id UNIQUE (organization_id, id)
);

CREATE TABLE org.resource_grants (
  id UUID NOT NULL,
  organization_id UUID NOT NULL,
  subject_kind VARCHAR(32) NOT NULL,
  membership_id UUID,
  service_principal_id UUID,
  scope_kind VARCHAR(32) NOT NULL,
  workspace_id UUID,
  project_id UUID,
  role VARCHAR(32) NOT NULL,
  created_at TIMESTAMP WITH TIME ZONE NOT NULL,
  created_by_actor_type VARCHAR(32) NOT NULL,
  created_by_actor_id UUID,
  revoked_at TIMESTAMP WITH TIME ZONE,
  PRIMARY KEY (id),
  CONSTRAINT fk_resource_grants_organization FOREIGN KEY (organization_id)
    REFERENCES org.organizations (id) ON DELETE CASCADE,
  CONSTRAINT fk_resource_grants_membership_same_org FOREIGN KEY (organization_id, membership_id)
    REFERENCES org.organization_memberships (organization_id, id) ON DELETE CASCADE,
  CONSTRAINT fk_resource_grants_workspace_same_org FOREIGN KEY (organization_id, workspace_id)
    REFERENCES workspace.workspaces (organization_id, id) ON DELETE CASCADE,
  CONSTRAINT fk_resource_grants_project_same_org FOREIGN KEY (organization_id, project_id)
    REFERENCES workspace.projects (organization_id, id) ON DELETE CASCADE,
  CONSTRAINT ck_resource_grants_subject CHECK ((
      subject_kind = 'membership'
      AND membership_id IS NOT NULL
      AND service_principal_id IS NULL
    ) OR (
      subject_kind = 'service_principal'
      AND membership_id IS NULL
      AND service_principal_id IS NOT NULL
    )),
  CONSTRAINT ck_resource_grants_scope CHECK ((
      scope_kind = 'organization'
      AND workspace_id IS NULL
      AND project_id IS NULL
    ) OR (
      scope_kind = 'workspace'
      AND workspace_id IS NOT NULL
      AND project_id IS NULL
    ) OR (
      scope_kind = 'project'
      AND workspace_id IS NULL
      AND project_id IS NOT NULL
    )),
  CONSTRAINT ck_resource_grants_role CHECK (role IN ('manager','editor','contributor','viewer')),
  CONSTRAINT ck_resource_grants_actor_type
    CHECK (created_by_actor_type IN ('human','service_principal','system'))
);
CREATE UNIQUE INDEX uq_resource_grants_active
ON org.resource_grants (
    organization_id,
    subject_kind,
    membership_id,
    service_principal_id,
    scope_kind,
    workspace_id,
    project_id,
    role
) NULLS NOT DISTINCT
WHERE revoked_at IS NULL;

CREATE TABLE org.invitations (
  id UUID NOT NULL,
  organization_id UUID NOT NULL,
  status VARCHAR(32) NOT NULL,
  target_kind VARCHAR(32) NOT NULL,
  target_email_normalized VARCHAR(320),
  target_user_id UUID,
  target_issuer TEXT,
  target_subject TEXT,
  organization_role VARCHAR(32) NOT NULL,
  resource_scope_kind VARCHAR(32),
  resource_workspace_id UUID,
  resource_project_id UUID,
  resource_role VARCHAR(32),
  token_hash BYTEA NOT NULL,
  token_prefix VARCHAR(32) NOT NULL,
  expires_at TIMESTAMP WITH TIME ZONE NOT NULL,
  created_at TIMESTAMP WITH TIME ZONE NOT NULL,
  created_by_actor_type VARCHAR(32) NOT NULL,
  created_by_actor_id UUID,
  accepted_at TIMESTAMP WITH TIME ZONE,
  accepted_by_user_id UUID,
  revoked_at TIMESTAMP WITH TIME ZONE,
  PRIMARY KEY (id),
  CONSTRAINT fk_invitations_organization FOREIGN KEY (organization_id)
    REFERENCES org.organizations (id) ON DELETE CASCADE,
  CONSTRAINT fk_invitations_target_user FOREIGN KEY (target_user_id)
    REFERENCES identity.users (id) ON DELETE CASCADE,
  CONSTRAINT fk_invitations_accepted_user FOREIGN KEY (accepted_by_user_id)
    REFERENCES identity.users (id) ON DELETE SET NULL,
  CONSTRAINT fk_invitations_workspace_same_org FOREIGN KEY (organization_id, resource_workspace_id)
    REFERENCES workspace.workspaces (organization_id, id) ON DELETE CASCADE,
  CONSTRAINT fk_invitations_project_same_org FOREIGN KEY (organization_id, resource_project_id)
    REFERENCES workspace.projects (organization_id, id) ON DELETE CASCADE,
  CONSTRAINT ck_invitations_status CHECK (status IN ('pending','accepted','revoked','expired')),
  CONSTRAINT ck_invitations_organization_role
    CHECK (organization_role IN ('owner','admin','member','guest')),
  CONSTRAINT ck_invitations_target CHECK ((
      target_kind = 'email'
      AND target_email_normalized IS NOT NULL
      AND target_user_id IS NULL
      AND target_issuer IS NULL
      AND target_subject IS NULL
    ) OR (
      target_kind = 'user'
      AND target_email_normalized IS NULL
      AND target_user_id IS NOT NULL
      AND target_issuer IS NULL
      AND target_subject IS NULL
    ) OR (
      target_kind = 'external_identity'
      AND target_email_normalized IS NULL
      AND target_user_id IS NULL
      AND target_issuer IS NOT NULL
      AND target_subject IS NOT NULL
    )),
  CONSTRAINT ck_invitations_resource_scope CHECK ((
      resource_scope_kind IS NULL
      AND resource_workspace_id IS NULL
      AND resource_project_id IS NULL
      AND resource_role IS NULL
    ) OR (
      resource_scope_kind = 'organization'
      AND resource_workspace_id IS NULL
      AND resource_project_id IS NULL
      AND resource_role IS NOT NULL
    ) OR (
      resource_scope_kind = 'workspace'
      AND resource_workspace_id IS NOT NULL
      AND resource_project_id IS NULL
      AND resource_role IS NOT NULL
    ) OR (
      resource_scope_kind = 'project'
      AND resource_workspace_id IS NULL
      AND resource_project_id IS NOT NULL
      AND resource_role IS NOT NULL
    )),
  CONSTRAINT ck_invitations_resource_role
    CHECK (resource_role IS NULL OR resource_role IN ('manager','editor','contributor','viewer')),
  CONSTRAINT ck_invitations_actor_type
    CHECK (created_by_actor_type IN ('human','service_principal','system'))
);

CREATE TABLE audit.audit_events (
  id UUID NOT NULL,
  organization_id UUID,
  actor_type VARCHAR(32) NOT NULL,
  actor_id UUID,
  actor_display_snapshot VARCHAR(200) NOT NULL,
  action VARCHAR(160) NOT NULL,
  resource_type VARCHAR(120),
  resource_id UUID,
  outcome VARCHAR(32) NOT NULL,
  metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
  created_at TIMESTAMP WITH TIME ZONE NOT NULL,
  PRIMARY KEY (id),
  CONSTRAINT fk_audit_events_organization FOREIGN KEY (organization_id)
    REFERENCES org.organizations (id) ON DELETE SET NULL,
  CONSTRAINT ck_audit_events_actor_type
    CHECK (actor_type IN ('human','service_principal','system')),
  CONSTRAINT ck_audit_events_outcome CHECK (outcome IN ('success','denied','failure'))
);

CREATE TABLE platform.installation_state (
  singleton_key VARCHAR(32) NOT NULL,
  initialized_at TIMESTAMP WITH TIME ZONE,
  initial_organization_id UUID,
  initialized_by_user_id UUID,
  updated_at TIMESTAMP WITH TIME ZONE NOT NULL,
  PRIMARY KEY (singleton_key),
  CONSTRAINT fk_installation_state_organization FOREIGN KEY (initial_organization_id)
    REFERENCES org.organizations (id) ON DELETE SET NULL,
  CONSTRAINT fk_installation_state_user FOREIGN KEY (initialized_by_user_id)
    REFERENCES identity.users (id) ON DELETE SET NULL,
  CONSTRAINT ck_installation_state_singleton CHECK (singleton_key = 'installation')
);
INSERT INTO platform.installation_state (
    singleton_key,
    initialized_at,
    initial_organization_id,
    initialized_by_user_id,
    updated_at
)
VALUES ('installation', NULL, NULL, NULL, now())
ON CONFLICT (singleton_key) DO NOTHING;
