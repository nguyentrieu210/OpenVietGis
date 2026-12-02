-- Run with psql --single-transaction and ON_ERROR_STOP=1 after the core
-- identity/unlink migrations and native candidate schema. Keep fixture rows transient.
SAVEPOINT native_identity_lifecycle_fixture;

DO $fixture$
BEGIN
    IF left(current_database(), 15) <> 'ovg085_scratch_'
       OR inet_server_addr() IS DISTINCT FROM '127.0.0.1'::inet THEN
        RAISE EXCEPTION 'native identity lifecycle requires a loopback SPEC 085 scratch database';
    END IF;
END;
$fixture$;

INSERT INTO identity.users (id, display_name, status, created_at, updated_at)
VALUES
    ('85000000-0000-4000-8000-000000000001', 'Native rollback fixture', 'active', now(), now()),
    ('85000000-0000-4000-8000-000000000002', 'Other native fixture', 'active', now(), now());

INSERT INTO identity.identity_links (id, user_id, issuer, subject, email_verified, created_at)
VALUES
    ('85000000-0000-4000-8000-000000000011', '85000000-0000-4000-8000-000000000001',
     'https://keycloak.example.invalid', 'first-source', false, now()),
    ('85000000-0000-4000-8000-000000000012', '85000000-0000-4000-8000-000000000001',
     'https://kanidm.example.invalid', 'first-target', false, now()),
    ('85000000-0000-4000-8000-000000000013', '85000000-0000-4000-8000-000000000002',
     'https://kanidm.example.invalid', 'other-target', false, now());

INSERT INTO identity.web_sessions (id, user_id, identity_link_id, secret_hash, issued_at, expires_at)
VALUES
    ('85000000-0000-4000-8000-000000000021', '85000000-0000-4000-8000-000000000001',
     '85000000-0000-4000-8000-000000000011', decode(repeat('11', 32), 'hex'), now(), now() + interval '1 hour'),
    ('85000000-0000-4000-8000-000000000022', '85000000-0000-4000-8000-000000000001',
     '85000000-0000-4000-8000-000000000012', decode(repeat('22', 32), 'hex'), now(), now() + interval '1 hour'),
    ('85000000-0000-4000-8000-000000000023', '85000000-0000-4000-8000-000000000002',
     '85000000-0000-4000-8000-000000000013', decode(repeat('33', 32), 'hex'), now(), now() + interval '1 hour');

INSERT INTO identity.mobile_grants
    (code_hash, web_session_id, user_id, issuer, audience, redirect_uri, challenge, device_id, expires_at)
SELECT decode(repeat(secret, 32), 'hex'), id, user_id, 'https://app.example.invalid', 'fixture',
       'https://app.example.invalid/callback', 'fixture-challenge',
       '85000000-0000-4000-8000-000000000041', now() + interval '5 minutes'
FROM identity.web_sessions
JOIN (VALUES
    ('85000000-0000-4000-8000-000000000022'::uuid, '44'),
    ('85000000-0000-4000-8000-000000000023'::uuid, '55')
) AS seed(web_id, secret) ON web_id = id;

INSERT INTO identity.mobile_sessions
    (id, web_session_id, user_id, issuer, audience, device_id, access_hash,
     access_expires_at, idle_expires_at, absolute_expires_at, revoked_at)
SELECT native_id, web_id, user_id, 'https://app.example.invalid', 'fixture',
       '85000000-0000-4000-8000-000000000041', decode(repeat(secret, 32), 'hex'),
       now() + interval '10 minutes', now() + interval '1 day', now() + interval '1 day', seed.revoked_at
FROM identity.web_sessions
JOIN (VALUES
    ('85000000-0000-4000-8000-000000000031'::uuid, '85000000-0000-4000-8000-000000000022'::uuid,
     '66', NULL::timestamptz),
    ('85000000-0000-4000-8000-000000000032'::uuid, '85000000-0000-4000-8000-000000000022'::uuid,
     '77', '2026-01-01T00:00:00Z'::timestamptz),
    ('85000000-0000-4000-8000-000000000033'::uuid, '85000000-0000-4000-8000-000000000023'::uuid,
     '88', NULL::timestamptz),
    ('85000000-0000-4000-8000-000000000034'::uuid, '85000000-0000-4000-8000-000000000021'::uuid,
     '99', NULL::timestamptz)
) AS seed(native_id, web_id, secret, revoked_at) ON web_id = identity.web_sessions.id;

INSERT INTO identity.mobile_refresh (hash, session_id)
VALUES (decode(repeat('aa', 32), 'hex'), '85000000-0000-4000-8000-000000000031');

SET LOCAL ROLE openvietgis_runtime;
SELECT set_config('openvietgis.actor_user_id', '85000000-0000-4000-8000-000000000001', true);
DO $unlink$
BEGIN
    IF identity.unlink_identity('85000000-0000-4000-8000-000000000001',
                                '85000000-0000-4000-8000-000000000013') <> 'not_found' THEN
        RAISE EXCEPTION 'per-user unlink allowed a different actor';
    END IF;
    IF identity.unlink_identity('85000000-0000-4000-8000-000000000001',
                                '85000000-0000-4000-8000-000000000012') <> 'unlinked' THEN
        RAISE EXCEPTION 'first actor could not unlink the target provider';
    END IF;
END;
$unlink$;
RESET ROLE;

DO $checks$
BEGIN
    IF EXISTS (SELECT 1 FROM identity.mobile_grants WHERE code_hash = decode(repeat('44', 32), 'hex'))
       OR NOT EXISTS (SELECT 1 FROM identity.mobile_grants WHERE code_hash = decode(repeat('55', 32), 'hex')) THEN
        RAISE EXCEPTION 'unlink must delete only grants tied to the removed web session';
    END IF;
    IF NOT EXISTS (
        SELECT 1 FROM identity.mobile_sessions
        WHERE id = '85000000-0000-4000-8000-000000000031'
          AND user_id = '85000000-0000-4000-8000-000000000001'
          AND device_id = '85000000-0000-4000-8000-000000000041'
          AND web_session_id IS NULL AND revoked_at IS NOT NULL
    ) OR NOT EXISTS (
        SELECT 1 FROM identity.mobile_sessions
        WHERE id = '85000000-0000-4000-8000-000000000032'
          AND web_session_id IS NULL AND revoked_at = '2026-01-01T00:00:00Z'::timestamptz
    ) OR NOT EXISTS (
        SELECT 1 FROM identity.mobile_refresh
        WHERE session_id = '85000000-0000-4000-8000-000000000031'
    ) THEN
        RAISE EXCEPTION 'native authority history was removed or not revoked in place';
    END IF;
    IF (
        SELECT count(*) FROM identity.mobile_sessions m
        JOIN identity.web_sessions w ON w.id = m.web_session_id AND w.user_id = m.user_id
        WHERE m.id IN ('85000000-0000-4000-8000-000000000031',
                       '85000000-0000-4000-8000-000000000032',
                       '85000000-0000-4000-8000-000000000033',
                       '85000000-0000-4000-8000-000000000034')
          AND m.revoked_at IS NULL AND w.revoked_at IS NULL
    ) <> 2 THEN
        RAISE EXCEPTION 'native authentication parent join must accept only the surviving sessions';
    END IF;
END;
$checks$;

SET LOCAL ROLE openvietgis_runtime;
DO $immutability$
BEGIN
    BEGIN
        UPDATE identity.mobile_sessions
        SET web_session_id = '85000000-0000-4000-8000-000000000021'
        WHERE id = '85000000-0000-4000-8000-000000000031';
        RAISE EXCEPTION 'detached session could be reattached';
    EXCEPTION WHEN check_violation THEN
        NULL;
    END;
    BEGIN
        UPDATE identity.mobile_sessions
        SET web_session_id = '85000000-0000-4000-8000-000000000021'
        WHERE id = '85000000-0000-4000-8000-000000000033';
        RAISE EXCEPTION 'issued session could change parent';
    EXCEPTION WHEN check_violation THEN
        NULL;
    END;
    BEGIN
        UPDATE identity.mobile_sessions
        SET revoked_at = NULL
        WHERE id = '85000000-0000-4000-8000-000000000031';
        RAISE EXCEPTION 'detached session could clear revocation';
    EXCEPTION WHEN check_violation THEN
        NULL;
    END;
END;
$immutability$;
RESET ROLE;

ROLLBACK TO SAVEPOINT native_identity_lifecycle_fixture;
SELECT 'candidate native identity unlink lifecycle passed' AS verification;
