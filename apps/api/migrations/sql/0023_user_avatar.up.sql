-- revision: 0023_user_avatar
-- down_revision: 0022_schema_change_evidence
-- Draft converted from versions/0023_user_avatar.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
CREATE TABLE identity.user_avatars (
      user_id uuid PRIMARY KEY REFERENCES identity.users(id) ON DELETE CASCADE,
      data_url text NOT NULL CHECK(length(data_url)<=150000 AND data_url LIKE 'data:image/jpeg;base64,%'),
      updated_at timestamptz NOT NULL DEFAULT now()
    );

ALTER TABLE identity.user_avatars ENABLE ROW LEVEL SECURITY;

ALTER TABLE identity.user_avatars FORCE ROW LEVEL SECURITY;

CREATE POLICY self_avatar ON identity.user_avatars FOR ALL TO openvietgis_runtime
      USING(user_id=NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid)
      WITH CHECK(user_id=NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid);

GRANT SELECT,INSERT,UPDATE,DELETE ON identity.user_avatars TO openvietgis_runtime;
