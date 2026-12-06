-- revision: 0077_native_identity
-- Removes native credentials: every Desktop/Mobile client must sign in again
-- after a later upgrade. Browser sessions, users and links are untouched.
DROP TABLE identity.mobile_refresh;
DROP TABLE identity.mobile_sessions;
DROP TABLE identity.mobile_grants;
DROP FUNCTION identity.enforce_mobile_session_detachment();
