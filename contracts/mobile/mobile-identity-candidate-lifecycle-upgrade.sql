-- SUPERSEDED by apps/api/migrations/sql/0077_native_identity (final lifecycle shape; native rows also cascade with their user). Kept for history.
-- Migration 0077 adopts a database where this candidate was hand-applied (rows kept).
-- Optional forward upgrade for the native identity candidate. Apply once as
-- the schema owner, with psql --single-transaction and ON_ERROR_STOP=1.
-- Accept the original NO ACTION constraints and PR #169's CASCADE constraints.
-- Older authentication code fails closed on a detached parent via its inner
-- joins. Keep this schema when reverting binaries after any parent is detached.
DO $lifecycle$
BEGIN
    IF NOT (
        SELECT count(*) = 2 AND count(DISTINCT c.confdeltype) = 1
        FROM (VALUES
            ('identity.mobile_grants'::regclass, 'mobile_grants_web_session_id_fkey'),
            ('identity.mobile_sessions'::regclass, 'mobile_sessions_web_session_id_fkey')
        ) AS expected(table_id, constraint_name)
        JOIN pg_catalog.pg_constraint c
          ON c.conrelid = expected.table_id AND c.conname = expected.constraint_name
        JOIN pg_catalog.pg_attribute child
          ON child.attrelid = c.conrelid AND child.attname = 'web_session_id'
        JOIN pg_catalog.pg_attribute parent
          ON parent.attrelid = c.confrelid AND parent.attname = 'id'
        WHERE c.contype = 'f' AND c.convalidated
          AND c.confrelid = 'identity.web_sessions'::regclass
          AND c.confdeltype IN ('a', 'c') AND c.confupdtype = 'a'
          AND c.conkey = ARRAY[child.attnum] AND c.confkey = ARRAY[parent.attnum]
    ) THEN
        RAISE EXCEPTION 'expected original or cascading candidate native parent foreign keys';
    END IF;
END;
$lifecycle$;

CREATE FUNCTION identity.enforce_mobile_session_detachment()
RETURNS trigger
LANGUAGE plpgsql
SET search_path = pg_catalog
AS $detachment$
BEGIN
    IF NEW.web_session_id IS NOT NULL THEN
        RAISE EXCEPTION USING
            ERRCODE = '23514',
            MESSAGE = 'an issued native session cannot change its web session';
    END IF;

    NEW.revoked_at := COALESCE(OLD.revoked_at, NEW.revoked_at, clock_timestamp());
    RETURN NEW;
END;
$detachment$;

REVOKE ALL ON FUNCTION identity.enforce_mobile_session_detachment() FROM PUBLIC;

CREATE TRIGGER enforce_mobile_session_detachment
BEFORE UPDATE OF web_session_id ON identity.mobile_sessions
FOR EACH ROW
WHEN (OLD.web_session_id IS DISTINCT FROM NEW.web_session_id)
EXECUTE FUNCTION identity.enforce_mobile_session_detachment();

ALTER TABLE identity.mobile_grants
    DROP CONSTRAINT mobile_grants_web_session_id_fkey,
    ADD CONSTRAINT mobile_grants_web_session_id_fkey
        FOREIGN KEY (web_session_id) REFERENCES identity.web_sessions(id) ON DELETE CASCADE;

ALTER TABLE identity.mobile_sessions
    ALTER COLUMN web_session_id DROP NOT NULL,
    DROP CONSTRAINT mobile_sessions_web_session_id_fkey,
    ADD CONSTRAINT mobile_sessions_web_session_id_fkey
        FOREIGN KEY (web_session_id) REFERENCES identity.web_sessions(id) ON DELETE SET NULL,
    ADD CONSTRAINT mobile_sessions_detached_revoked
        CHECK (web_session_id IS NOT NULL OR revoked_at IS NOT NULL);

CREATE INDEX IF NOT EXISTS mobile_grants_web_session_idx ON identity.mobile_grants(web_session_id);
CREATE INDEX IF NOT EXISTS mobile_sessions_web_session_idx ON identity.mobile_sessions(web_session_id);
