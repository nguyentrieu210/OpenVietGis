-- revision: 0002_identity_tenant_core
-- Converted from versions/0002_identity_tenant_core.py downgrade(). UNVERIFIED.
DROP TABLE platform.installation_state;
DROP TABLE audit.audit_events;
DROP TABLE org.invitations;
DROP INDEX IF EXISTS org.uq_resource_grants_active;
DROP TABLE org.resource_grants;
DROP TABLE workspace.projects;
DROP TABLE workspace.workspaces;
DROP TABLE org.organization_memberships;
DROP TABLE org.organizations;
DROP TABLE identity.web_sessions;
DROP TABLE identity.identity_links;
DROP TABLE identity.users;
DROP SCHEMA IF EXISTS platform;
DROP SCHEMA IF EXISTS audit;
DROP SCHEMA IF EXISTS workspace;
DROP SCHEMA IF EXISTS org;
DROP SCHEMA IF EXISTS identity;
