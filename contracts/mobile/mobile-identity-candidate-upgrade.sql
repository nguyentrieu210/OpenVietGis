-- Run as the database owner on an existing native identity candidate schema.
-- Browser-session deletion must also invalidate its pending grants and native credentials.
BEGIN;

ALTER TABLE identity.mobile_grants
 DROP CONSTRAINT mobile_grants_web_session_id_fkey,
 ADD CONSTRAINT mobile_grants_web_session_id_fkey
 FOREIGN KEY (web_session_id) REFERENCES identity.web_sessions(id) ON DELETE CASCADE;

ALTER TABLE identity.mobile_sessions
 DROP CONSTRAINT mobile_sessions_web_session_id_fkey,
 ADD CONSTRAINT mobile_sessions_web_session_id_fkey
 FOREIGN KEY (web_session_id) REFERENCES identity.web_sessions(id) ON DELETE CASCADE;

CREATE INDEX IF NOT EXISTS mobile_grants_web_session_idx ON identity.mobile_grants(web_session_id);
CREATE INDEX IF NOT EXISTS mobile_sessions_web_session_idx ON identity.mobile_sessions(web_session_id);

COMMIT;
