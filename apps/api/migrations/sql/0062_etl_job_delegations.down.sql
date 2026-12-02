-- revision: 0062_etl_job_delegations
-- Converted from versions/0062_etl_job_delegations.py downgrade(). UNVERIFIED.
ALTER TABLE transfers.import_delegations NO FORCE ROW LEVEL SECURITY;
ALTER TABLE transfers.import_delegation_revocations NO FORCE ROW LEVEL SECURITY;
DO $$
BEGIN
  IF EXISTS (SELECT 1 FROM transfers.import_delegations) THEN
    RAISE EXCEPTION 'Archive ETL delegation history before downgrade';
  END IF;
END
$$;
DROP TABLE transfers.import_delegation_revocations;
DROP TABLE transfers.import_delegations;
