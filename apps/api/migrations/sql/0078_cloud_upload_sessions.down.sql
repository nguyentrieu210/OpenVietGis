-- revision: 0078_cloud_upload_sessions
-- Refuses to drop a ledger that holds any session or quota row (limits, reserved or
-- committed bytes). FORCE row security would hide rows from the owner, so lift it first;
-- a refusal rolls the whole run back, restoring it.
ALTER TABLE transfers.cloud_upload_sessions NO FORCE ROW LEVEL SECURITY;

ALTER TABLE transfers.cloud_quotas NO FORCE ROW LEVEL SECURITY;

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM transfers.cloud_upload_sessions)
       OR EXISTS (SELECT 1 FROM transfers.cloud_quotas) THEN
        RAISE EXCEPTION 'refusing to drop the cloud upload ledger: it is not empty';
    END IF;
END $$;

DROP TABLE transfers.cloud_upload_sessions;

DROP TABLE transfers.cloud_quotas;
