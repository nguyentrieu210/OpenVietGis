-- revision: 0003_tenant_rls
-- down_revision: 0002_identity_tenant_core
-- Converted from versions/0003_tenant_rls.py upgrade(). UNVERIFIED.
-- The role-exists probe of the Python version is a PL/pgSQL guard here.
DO $$
BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'openvietgis_runtime') THEN
    CREATE ROLE openvietgis_runtime LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE
      NOINHERIT NOBYPASSRLS;
  END IF;
END
$$;
ALTER ROLE openvietgis_runtime LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE
  NOINHERIT NOBYPASSRLS;

GRANT USAGE ON SCHEMA identity, org, workspace, audit, platform, foundation
  TO openvietgis_runtime;
GRANT SELECT, INSERT, UPDATE ON identity.users, identity.identity_links,
  identity.web_sessions TO openvietgis_runtime;
GRANT SELECT, INSERT, UPDATE ON org.organizations, org.organization_memberships,
  org.resource_grants, org.invitations TO openvietgis_runtime;
GRANT SELECT, INSERT, UPDATE ON workspace.workspaces, workspace.projects
  TO openvietgis_runtime;
GRANT SELECT, INSERT ON audit.audit_events TO openvietgis_runtime;
GRANT SELECT, UPDATE ON platform.installation_state TO openvietgis_runtime;
GRANT SELECT, INSERT, UPDATE ON foundation.sample_records TO openvietgis_runtime;

ALTER TABLE "org"."organization_memberships" ENABLE ROW LEVEL SECURITY;
ALTER TABLE "org"."organization_memberships" FORCE ROW LEVEL SECURITY;
ALTER TABLE "workspace"."workspaces" ENABLE ROW LEVEL SECURITY;
ALTER TABLE "workspace"."workspaces" FORCE ROW LEVEL SECURITY;
ALTER TABLE "workspace"."projects" ENABLE ROW LEVEL SECURITY;
ALTER TABLE "workspace"."projects" FORCE ROW LEVEL SECURITY;
ALTER TABLE "org"."resource_grants" ENABLE ROW LEVEL SECURITY;
ALTER TABLE "org"."resource_grants" FORCE ROW LEVEL SECURITY;
ALTER TABLE "org"."invitations" ENABLE ROW LEVEL SECURITY;
ALTER TABLE "org"."invitations" FORCE ROW LEVEL SECURITY;
ALTER TABLE "audit"."audit_events" ENABLE ROW LEVEL SECURITY;
ALTER TABLE "audit"."audit_events" FORCE ROW LEVEL SECURITY;

CREATE POLICY memberships_tenant_or_self ON org.organization_memberships
FOR SELECT TO openvietgis_runtime
USING (
    organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid
    OR (
        NULLIF(current_setting('openvietgis.organization_id', true), '') IS NULL
        AND user_id = NULLIF(
            current_setting('openvietgis.actor_user_id', true), ''
        )::uuid
    )
);
CREATE POLICY memberships_tenant_write ON org.organization_memberships
FOR ALL TO openvietgis_runtime
USING (organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid)
WITH CHECK (organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid);

CREATE POLICY workspaces_tenant ON workspace.workspaces
FOR ALL TO openvietgis_runtime
USING (organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid)
WITH CHECK (organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid);
CREATE POLICY projects_tenant ON workspace.projects
FOR ALL TO openvietgis_runtime
USING (organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid)
WITH CHECK (organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid);
CREATE POLICY resource_grants_tenant ON org.resource_grants
FOR ALL TO openvietgis_runtime
USING (organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid)
WITH CHECK (organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid);
CREATE POLICY invitations_tenant ON org.invitations
FOR ALL TO openvietgis_runtime
USING (organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid)
WITH CHECK (organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid);

CREATE POLICY audit_events_tenant_select ON audit.audit_events
FOR SELECT TO openvietgis_runtime
USING (organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid);
CREATE POLICY audit_events_insert ON audit.audit_events
FOR INSERT TO openvietgis_runtime
WITH CHECK (
    organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid
    OR (
        organization_id IS NULL
        AND actor_type = 'human'
        AND actor_id = NULLIF(
            current_setting('openvietgis.actor_user_id', true), ''
        )::uuid
    )
);
