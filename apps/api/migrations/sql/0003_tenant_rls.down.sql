-- revision: 0003_tenant_rls
-- Converted from versions/0003_tenant_rls.py downgrade(). UNVERIFIED.
DROP POLICY IF EXISTS audit_events_insert ON audit.audit_events;
DROP POLICY IF EXISTS audit_events_tenant_select ON audit.audit_events;
DROP POLICY IF EXISTS invitations_tenant ON org.invitations;
DROP POLICY IF EXISTS resource_grants_tenant ON org.resource_grants;
DROP POLICY IF EXISTS projects_tenant ON workspace.projects;
DROP POLICY IF EXISTS workspaces_tenant ON workspace.workspaces;
DROP POLICY IF EXISTS memberships_tenant_write ON org.organization_memberships;
DROP POLICY IF EXISTS memberships_tenant_or_self ON org.organization_memberships;

ALTER TABLE "org"."organization_memberships" NO FORCE ROW LEVEL SECURITY;
ALTER TABLE "org"."organization_memberships" DISABLE ROW LEVEL SECURITY;
ALTER TABLE "workspace"."workspaces" NO FORCE ROW LEVEL SECURITY;
ALTER TABLE "workspace"."workspaces" DISABLE ROW LEVEL SECURITY;
ALTER TABLE "workspace"."projects" NO FORCE ROW LEVEL SECURITY;
ALTER TABLE "workspace"."projects" DISABLE ROW LEVEL SECURITY;
ALTER TABLE "org"."resource_grants" NO FORCE ROW LEVEL SECURITY;
ALTER TABLE "org"."resource_grants" DISABLE ROW LEVEL SECURITY;
ALTER TABLE "org"."invitations" NO FORCE ROW LEVEL SECURITY;
ALTER TABLE "org"."invitations" DISABLE ROW LEVEL SECURITY;
ALTER TABLE "audit"."audit_events" NO FORCE ROW LEVEL SECURITY;
ALTER TABLE "audit"."audit_events" DISABLE ROW LEVEL SECURITY;

REVOKE ALL PRIVILEGES ON ALL TABLES IN SCHEMA identity FROM openvietgis_runtime;
REVOKE ALL PRIVILEGES ON ALL TABLES IN SCHEMA org FROM openvietgis_runtime;
REVOKE ALL PRIVILEGES ON ALL TABLES IN SCHEMA workspace FROM openvietgis_runtime;
REVOKE ALL PRIVILEGES ON ALL TABLES IN SCHEMA audit FROM openvietgis_runtime;
REVOKE ALL PRIVILEGES ON ALL TABLES IN SCHEMA platform FROM openvietgis_runtime;
REVOKE ALL PRIVILEGES ON ALL TABLES IN SCHEMA foundation FROM openvietgis_runtime;
REVOKE USAGE ON SCHEMA identity, org, workspace, audit, platform, foundation
  FROM openvietgis_runtime;
