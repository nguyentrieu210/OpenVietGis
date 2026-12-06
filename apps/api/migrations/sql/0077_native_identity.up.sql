-- revision: 0077_native_identity
-- down_revision: 0076_ogc_publications
-- SPEC 073/074/085: Desktop/Mobile native credentials (one-use PKCE grants,
-- sessions bound to a parent browser session, rotating refresh tokens), the
-- reviewed contracts/mobile candidate in its final lifecycle shape. Raw
-- credentials are never stored, only SHA-256 digests. Deleting a browser
-- session removes its grants and detaches (and revokes) its native sessions.
-- A database where that candidate was applied by hand (with or without its
-- lifecycle upgrade) is adopted in place, rows kept, only when nothing about
-- it could hide rows or undo a revocation; any other pre-existing shape is
-- refused. Adoption leaves privileges to the owner and the runtime grants below.
DO $adopt$
DECLARE
    native oid[] := ARRAY[to_regclass('identity.mobile_grants')::oid,
        to_regclass('identity.mobile_sessions')::oid, to_regclass('identity.mobile_refresh')::oid];
    present integer := cardinality(array_remove(native, NULL));
    grantee text;
BEGIN
    IF present = 0 THEN
        RETURN;
    END IF;
    IF present <> 3 THEN
        RAISE EXCEPTION 'native identity tables exist but are not the reviewed contracts/mobile candidate; adopt them by review';
    END IF;
    IF (
        SELECT count(*) FILTER (WHERE (c.table_name::text, c.column_name::text, c.data_type::text) IN (
            ('mobile_grants', 'code_hash', 'bytea'), ('mobile_grants', 'web_session_id', 'uuid'),
            ('mobile_grants', 'user_id', 'uuid'), ('mobile_grants', 'issuer', 'text'),
            ('mobile_grants', 'audience', 'text'), ('mobile_grants', 'redirect_uri', 'text'),
            ('mobile_grants', 'challenge', 'text'), ('mobile_grants', 'device_id', 'uuid'),
            ('mobile_grants', 'expires_at', 'timestamp with time zone'),
            ('mobile_grants', 'used_at', 'timestamp with time zone'),
            ('mobile_sessions', 'id', 'uuid'), ('mobile_sessions', 'web_session_id', 'uuid'),
            ('mobile_sessions', 'user_id', 'uuid'), ('mobile_sessions', 'issuer', 'text'),
            ('mobile_sessions', 'audience', 'text'), ('mobile_sessions', 'device_id', 'uuid'),
            ('mobile_sessions', 'access_hash', 'bytea'),
            ('mobile_sessions', 'access_expires_at', 'timestamp with time zone'),
            ('mobile_sessions', 'idle_expires_at', 'timestamp with time zone'),
            ('mobile_sessions', 'absolute_expires_at', 'timestamp with time zone'),
            ('mobile_sessions', 'revoked_at', 'timestamp with time zone'),
            ('mobile_refresh', 'hash', 'bytea'), ('mobile_refresh', 'session_id', 'uuid'),
            ('mobile_refresh', 'used_at', 'timestamp with time zone')
        )) <> 24 OR count(*) <> 24
            -- Required columns stay NOT NULL (the lifecycle upgrade already relaxed web_session_id).
            OR count(*) FILTER (WHERE c.is_nullable = 'YES' AND (c.table_name::text, c.column_name::text) NOT IN (
                ('mobile_grants', 'used_at'), ('mobile_sessions', 'web_session_id'),
                ('mobile_sessions', 'revoked_at'), ('mobile_refresh', 'used_at'))) > 0
        FROM information_schema.columns AS c
        WHERE c.table_schema = 'identity'
          AND c.table_name IN ('mobile_grants', 'mobile_sessions', 'mobile_refresh')
    )
    -- Plain tables of the identity owner, without row security, rules, inheritance or
    -- extra triggers, any of which could hide rows or undo a revocation.
    OR EXISTS (
        SELECT 1 FROM pg_catalog.pg_class AS r
        WHERE r.oid = ANY (native)
          AND (r.relkind <> 'r' OR r.relrowsecurity OR r.relowner <> (
              SELECT relowner FROM pg_catalog.pg_class WHERE oid = 'identity.web_sessions'::regclass))
    )
    OR EXISTS (SELECT 1 FROM pg_catalog.pg_rewrite WHERE ev_class = ANY (native))
    OR EXISTS (SELECT 1 FROM pg_catalog.pg_policy WHERE polrelid = ANY (native))
    OR EXISTS (
        SELECT 1 FROM pg_catalog.pg_inherits WHERE inhrelid = ANY (native) OR inhparent = ANY (native)
    )
    OR EXISTS (
        SELECT 1 FROM pg_catalog.pg_trigger
        WHERE tgrelid = ANY (native) AND NOT tgisinternal
          AND tgname <> 'enforce_mobile_session_detachment'
    )
    -- Exactly the reviewed primary keys and the access-hash unique key.
    OR (
        SELECT count(*) FILTER (WHERE (k.conrelid, k.contype::text, a.attname::text) IN (
            (native[1], 'p', 'code_hash'), (native[2], 'p', 'id'),
            (native[2], 'u', 'access_hash'), (native[3], 'p', 'hash')
        )) <> 4 OR count(*) <> 4
        FROM pg_catalog.pg_constraint AS k
        LEFT JOIN pg_catalog.pg_attribute AS a
          ON a.attrelid = k.conrelid AND k.conkey = ARRAY[a.attnum]
        WHERE k.conrelid = ANY (native) AND k.contype IN ('p', 'u', 'x')
    )
    -- Only the candidate's checks and foreign keys, all re-created below: any other one
    -- could block a revocation or detachment, or cascade rows away.
    OR EXISTS (
        SELECT 1 FROM pg_catalog.pg_constraint AS k
        WHERE k.conrelid = ANY (native) AND k.contype IN ('c', 'f')
          AND k.conname::text NOT IN (
              'mobile_grants_code_hash_check', 'mobile_grants_web_session_id_fkey',
              'mobile_grants_user_id_fkey', 'mobile_sessions_access_hash_check',
              'mobile_sessions_web_session_id_fkey', 'mobile_sessions_user_id_fkey',
              'mobile_sessions_detached_revoked', 'mobile_refresh_hash_check',
              'mobile_refresh_session_id_fkey')
    ) THEN
        RAISE EXCEPTION 'native identity tables exist but are not the reviewed contracts/mobile candidate; adopt them by review';
    END IF;
    -- Revoking a table privilege also revokes that role's column privileges.
    FOR grantee IN
        SELECT DISTINCT CASE WHEN g.grantee = 0 THEN 'PUBLIC' ELSE g.grantee::regrole::text END
        FROM pg_catalog.pg_class AS r
        LEFT JOIN pg_catalog.pg_attribute AS col ON col.attrelid = r.oid
        CROSS JOIN LATERAL (
            SELECT e.grantee FROM aclexplode(r.relacl) AS e
            UNION SELECT e.grantee FROM aclexplode(col.attacl) AS e
        ) AS g
        WHERE r.oid = ANY (native) AND g.grantee <> r.relowner
    LOOP
        EXECUTE format(
            'REVOKE ALL ON identity.mobile_grants, identity.mobile_sessions, identity.mobile_refresh FROM %s',
            grantee);
    END LOOP;
END
$adopt$;

CREATE TABLE IF NOT EXISTS identity.mobile_grants (
    code_hash bytea PRIMARY KEY CHECK (octet_length(code_hash) = 32),
    web_session_id uuid NOT NULL,
    user_id uuid NOT NULL,
    issuer text NOT NULL,
    audience text NOT NULL,
    redirect_uri text NOT NULL,
    challenge text NOT NULL,
    device_id uuid NOT NULL,
    expires_at timestamptz NOT NULL,
    used_at timestamptz
);

CREATE TABLE IF NOT EXISTS identity.mobile_sessions (
    id uuid PRIMARY KEY,
    web_session_id uuid,
    user_id uuid NOT NULL,
    issuer text NOT NULL,
    audience text NOT NULL,
    device_id uuid NOT NULL,
    access_hash bytea UNIQUE NOT NULL CHECK (octet_length(access_hash) = 32),
    access_expires_at timestamptz NOT NULL,
    idle_expires_at timestamptz NOT NULL,
    absolute_expires_at timestamptz NOT NULL,
    revoked_at timestamptz
);

CREATE TABLE IF NOT EXISTS identity.mobile_refresh (
    hash bytea PRIMARY KEY CHECK (octet_length(hash) = 32),
    session_id uuid NOT NULL,
    used_at timestamptz
);

-- One set of checks and relationship rules for a fresh and an adopted schema (the
-- candidate's inline constraints carry the same default names).
ALTER TABLE identity.mobile_grants
    DROP CONSTRAINT IF EXISTS mobile_grants_code_hash_check,
    DROP CONSTRAINT IF EXISTS mobile_grants_web_session_id_fkey,
    DROP CONSTRAINT IF EXISTS mobile_grants_user_id_fkey,
    ADD CONSTRAINT mobile_grants_code_hash_check CHECK (octet_length(code_hash) = 32),
    ADD CONSTRAINT mobile_grants_web_session_id_fkey
        FOREIGN KEY (web_session_id) REFERENCES identity.web_sessions (id) ON DELETE CASCADE,
    ADD CONSTRAINT mobile_grants_user_id_fkey
        FOREIGN KEY (user_id) REFERENCES identity.users (id) ON DELETE CASCADE;

ALTER TABLE identity.mobile_sessions
    ALTER COLUMN web_session_id DROP NOT NULL,
    DROP CONSTRAINT IF EXISTS mobile_sessions_access_hash_check,
    ADD CONSTRAINT mobile_sessions_access_hash_check CHECK (octet_length(access_hash) = 32),
    DROP CONSTRAINT IF EXISTS mobile_sessions_web_session_id_fkey,
    DROP CONSTRAINT IF EXISTS mobile_sessions_user_id_fkey,
    DROP CONSTRAINT IF EXISTS mobile_sessions_detached_revoked,
    ADD CONSTRAINT mobile_sessions_web_session_id_fkey
        FOREIGN KEY (web_session_id) REFERENCES identity.web_sessions (id) ON DELETE SET NULL,
    ADD CONSTRAINT mobile_sessions_user_id_fkey
        FOREIGN KEY (user_id) REFERENCES identity.users (id) ON DELETE CASCADE,
    ADD CONSTRAINT mobile_sessions_detached_revoked
        CHECK (web_session_id IS NOT NULL OR revoked_at IS NOT NULL);

ALTER TABLE identity.mobile_refresh
    DROP CONSTRAINT IF EXISTS mobile_refresh_hash_check,
    ADD CONSTRAINT mobile_refresh_hash_check CHECK (octet_length(hash) = 32),
    DROP CONSTRAINT IF EXISTS mobile_refresh_session_id_fkey,
    ADD CONSTRAINT mobile_refresh_session_id_fkey
        FOREIGN KEY (session_id) REFERENCES identity.mobile_sessions (id) ON DELETE CASCADE;

CREATE INDEX IF NOT EXISTS mobile_refresh_session_idx ON identity.mobile_refresh (session_id);
CREATE INDEX IF NOT EXISTS mobile_grants_web_session_idx ON identity.mobile_grants (web_session_id);
CREATE INDEX IF NOT EXISTS mobile_sessions_web_session_idx ON identity.mobile_sessions (web_session_id);

-- A native session never moves to another browser session; detaching it
-- (parent deleted) always leaves it revoked.
CREATE OR REPLACE FUNCTION identity.enforce_mobile_session_detachment()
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

DROP TRIGGER IF EXISTS enforce_mobile_session_detachment ON identity.mobile_sessions;
CREATE TRIGGER enforce_mobile_session_detachment
BEFORE UPDATE OF web_session_id ON identity.mobile_sessions
FOR EACH ROW
WHEN (OLD.web_session_id IS DISTINCT FROM NEW.web_session_id)
EXECUTE FUNCTION identity.enforce_mobile_session_detachment();

-- The runtime issues, rotates and revokes; it never deletes credential rows
-- (also when a hand-applied candidate had granted more).
REVOKE ALL ON identity.mobile_grants, identity.mobile_sessions, identity.mobile_refresh
    FROM PUBLIC, openvietgis_runtime;
GRANT SELECT, INSERT, UPDATE ON identity.mobile_grants, identity.mobile_sessions,
    identity.mobile_refresh TO openvietgis_runtime;
