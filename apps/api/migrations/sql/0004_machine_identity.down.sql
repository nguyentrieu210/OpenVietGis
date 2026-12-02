-- revision: 0004_machine_identity
-- Converted from versions/0004_machine_identity.py downgrade(). UNVERIFIED.
-- Destructive rollback of P2 service identity: service grants are deleted before
-- the principals they reference; human grants are retained.
DELETE FROM org.resource_grants WHERE subject_kind = 'service_principal';
ALTER TABLE org.resource_grants DROP CONSTRAINT fk_resource_grants_service_principal_same_org;
DROP POLICY IF EXISTS service_credentials_tenant ON org.service_credentials;
ALTER TABLE org.service_credentials NO FORCE ROW LEVEL SECURITY;
ALTER TABLE org.service_credentials DISABLE ROW LEVEL SECURITY;
REVOKE ALL PRIVILEGES ON org.service_credentials FROM openvietgis_runtime;
DROP POLICY IF EXISTS service_principals_tenant ON org.service_principals;
ALTER TABLE org.service_principals NO FORCE ROW LEVEL SECURITY;
ALTER TABLE org.service_principals DISABLE ROW LEVEL SECURITY;
REVOKE ALL PRIVILEGES ON org.service_principals FROM openvietgis_runtime;
DROP TABLE org.service_credentials;
DROP TABLE org.service_principals;
