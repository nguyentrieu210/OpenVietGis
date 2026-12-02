-- revision: 0003a_identity_unlink_security
-- down_revision: 0003_tenant_rls
-- Draft converted from versions/0003a_identity_unlink_security.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
-- Keep raw DELETE denied to the runtime role. This narrowly scoped function

-- is the only runtime unlink path and serializes all removals for one user.

CREATE FUNCTION identity.unlink_identity(p_user_id uuid, p_identity_link_id uuid)
        RETURNS text
        LANGUAGE plpgsql
        SECURITY DEFINER
        SET search_path = pg_catalog
        AS $$
        BEGIN
            IF p_user_id IS NULL OR p_identity_link_id IS NULL
               OR p_user_id IS DISTINCT FROM NULLIF(
                    current_setting('openvietgis.actor_user_id', true), ''
               )::uuid THEN
                RETURN 'not_found';
            END IF;

            PERFORM id FROM identity.users
                WHERE id = p_user_id AND status = 'active'
                FOR NO KEY UPDATE;
            IF NOT FOUND THEN
                RETURN 'not_found';
            END IF;

            IF NOT EXISTS (
                SELECT 1 FROM identity.identity_links
                WHERE id = p_identity_link_id AND user_id = p_user_id
            ) THEN
                RETURN 'not_found';
            END IF;
            IF (SELECT count(*) FROM identity.identity_links WHERE user_id = p_user_id) <= 1 THEN
                RETURN 'last_identity';
            END IF;

            DELETE FROM identity.identity_links
                WHERE id = p_identity_link_id AND user_id = p_user_id;
            -- Existing FK CASCADE invalidates all sessions of the removed identity.
            RETURN 'unlinked';
        END;
        $$;

REVOKE ALL ON FUNCTION identity.unlink_identity(uuid, uuid) FROM PUBLIC;

GRANT EXECUTE ON FUNCTION identity.unlink_identity(uuid, uuid) TO openvietgis_runtime;
