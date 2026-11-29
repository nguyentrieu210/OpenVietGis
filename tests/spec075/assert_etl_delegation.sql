BEGIN;
SET LOCAL ROLE openvietgis_runtime;
SELECT set_config('openvietgis.organization_id','10000000-0000-0000-0000-000000000001',true);
SELECT set_config('openvietgis.project_id','20000000-0000-0000-0000-000000000001',true);
SELECT set_config('openvietgis.actor_user_id','90000000-0000-0000-0000-000000000001',true);
INSERT INTO transfers.import_delegations VALUES(
 '10000000-0000-0000-0000-000000000001','20000000-0000-0000-0000-000000000001','70000000-0000-0000-0000-000000000001',
 '30000000-0000-0000-0000-000000000001','80000000-0000-0000-0000-000000000001','60000000-0000-0000-0000-000000000001',
 repeat('a',64),repeat('b',64),repeat('c',64),'90000000-0000-0000-0000-000000000001',
 '40000000-0000-0000-0000-000000000001','50000000-0000-0000-0000-000000000001',
 '2026-11-29T00:00:00Z','2026-11-30T00:00:00Z','2026-12-01T00:00:00Z',3);
DO $$
BEGIN
 IF (SELECT count(*) FROM transfers.import_delegations)<>1 THEN RAISE EXCEPTION 'own grant missing'; END IF;
 IF has_table_privilege(current_user,'transfers.import_delegations','UPDATE') OR has_table_privilege(current_user,'transfers.import_delegations','DELETE') THEN RAISE EXCEPTION 'mutable grant'; END IF;
 IF NOT row_security_active('transfers.import_delegations'::regclass) THEN RAISE EXCEPTION 'RLS inactive'; END IF;
END $$;
INSERT INTO transfers.import_delegation_revocations(organization_id,project_id,grant_id,revoked_by)
 VALUES('10000000-0000-0000-0000-000000000001','20000000-0000-0000-0000-000000000001','70000000-0000-0000-0000-000000000001','90000000-0000-0000-0000-000000000001');
DO $$
BEGIN
 IF (SELECT count(*) FROM transfers.import_delegation_revocations)<>1 THEN RAISE EXCEPTION 'revocation missing'; END IF;
 IF has_table_privilege(current_user,'transfers.import_delegation_revocations','UPDATE') OR has_table_privilege(current_user,'transfers.import_delegation_revocations','DELETE') THEN RAISE EXCEPTION 'mutable revocation'; END IF;
END $$;
SELECT set_config('openvietgis.actor_user_id','',true);
DO $$
BEGIN
 IF EXISTS(SELECT 1 FROM transfers.import_delegations) OR EXISTS(SELECT 1 FROM transfers.import_delegation_revocations) THEN RAISE EXCEPTION 'unqualified service can read staged grant'; END IF;
 BEGIN
 INSERT INTO transfers.import_delegation_revocations(organization_id,project_id,grant_id,revoked_by)
 VALUES('10000000-0000-0000-0000-000000000001','20000000-0000-0000-0000-000000000001','70000000-0000-0000-0000-000000000001','90000000-0000-0000-0000-000000000001');
 RAISE EXCEPTION 'service wrote grant revocation';
 EXCEPTION WHEN insufficient_privilege THEN NULL;
 END;
END $$;
SELECT set_config('openvietgis.actor_user_id','90000000-0000-0000-0000-000000000009',true);
DO $$ BEGIN IF EXISTS(SELECT 1 FROM transfers.import_delegations) THEN RAISE EXCEPTION 'scoped account read'; END IF; END $$;
SELECT set_config('openvietgis.actor_user_id','90000000-0000-0000-0000-000000000001',true);
SELECT set_config('openvietgis.project_id','20000000-0000-0000-0000-000000000002',true);
DO $$ BEGIN IF EXISTS(SELECT 1 FROM transfers.import_delegations) THEN RAISE EXCEPTION 'cross project read'; END IF; END $$;
SELECT set_config('openvietgis.organization_id','10000000-0000-0000-0000-000000000002',true);
DO $$ BEGIN IF EXISTS(SELECT 1 FROM transfers.import_delegations) OR EXISTS(SELECT 1 FROM transfers.import_delegation_revocations) THEN RAISE EXCEPTION 'cross org read'; END IF; END $$;
ROLLBACK;
SELECT 'SPEC075_ETL_DELEGATION_RLS_PASS';
