-- revision: 0077_native_identity
-- down_revision: 0076_ogc_publications
-- SPEC 073/074/085: Desktop/Mobile native credentials (one-use PKCE grants,
-- sessions bound to a parent browser session, rotating refresh tokens), the
-- reviewed contracts/mobile candidate in its final lifecycle shape. Raw
-- credentials are never stored, only SHA-256 digests. Deleting a browser
-- session removes its grants and detaches (and revokes) its native sessions.
-- Fails closed when a hand-applied candidate schema already exists.
DO $guard$
BEGIN
    IF to_regclass('identity.mobile_grants') IS NOT NULL
       OR to_regclass('identity.mobile_sessions') IS NOT NULL
       OR to_regclass('identity.mobile_refresh') IS NOT NULL THEN
        RAISE EXCEPTION 'native identity candidate tables already exist; adopt them by review, not by this migration';
    END IF;
END
$guard$;

CREATE TABLE identity.mobile_grants (
    code_hash bytea PRIMARY KEY CHECK (octet_length(code_hash) = 32),
    web_session_id uuid NOT NULL REFERENCES identity.web_sessions (id) ON DELETE CASCADE,
    user_id uuid NOT NULL REFERENCES identity.users (id) ON DELETE CASCADE,
    issuer text NOT NULL,
    audience text NOT NULL,
    redirect_uri text NOT NULL,
    challenge text NOT NULL,
    device_id uuid NOT NULL,
    expires_at timestamptz NOT NULL,
    used_at timestamptz
);

CREATE TABLE identity.mobile_sessions (
    id uuid PRIMARY KEY,
    web_session_id uuid REFERENCES identity.web_sessions (id) ON DELETE SET NULL,
    user_id uuid NOT NULL REFERENCES identity.users (id) ON DELETE CASCADE,
    issuer text NOT NULL,
    audience text NOT NULL,
    device_id uuid NOT NULL,
    access_hash bytea UNIQUE NOT NULL CHECK (octet_length(access_hash) = 32),
    access_expires_at timestamptz NOT NULL,
    idle_expires_at timestamptz NOT NULL,
    absolute_expires_at timestamptz NOT NULL,
    revoked_at timestamptz,
    CONSTRAINT mobile_sessions_detached_revoked
        CHECK (web_session_id IS NOT NULL OR revoked_at IS NOT NULL)
);

CREATE TABLE identity.mobile_refresh (
    hash bytea PRIMARY KEY CHECK (octet_length(hash) = 32),
    session_id uuid NOT NULL REFERENCES identity.mobile_sessions (id) ON DELETE CASCADE,
    used_at timestamptz
);

CREATE INDEX mobile_refresh_session_idx ON identity.mobile_refresh (session_id);
CREATE INDEX mobile_grants_web_session_idx ON identity.mobile_grants (web_session_id);
CREATE INDEX mobile_sessions_web_session_idx ON identity.mobile_sessions (web_session_id);

-- A native session never moves to another browser session; detaching it
-- (parent deleted) always leaves it revoked.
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

REVOKE ALL ON identity.mobile_grants, identity.mobile_sessions, identity.mobile_refresh
    FROM PUBLIC;
-- The runtime issues, rotates and revokes; it never deletes credential rows.
GRANT SELECT, INSERT, UPDATE ON identity.mobile_grants, identity.mobile_sessions,
    identity.mobile_refresh TO openvietgis_runtime;
