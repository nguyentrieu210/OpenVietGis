-- revision: 0003a_identity_unlink_security
-- Draft converted from versions/0003a_identity_unlink_security.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
DROP FUNCTION IF EXISTS identity.unlink_identity(uuid, uuid);
