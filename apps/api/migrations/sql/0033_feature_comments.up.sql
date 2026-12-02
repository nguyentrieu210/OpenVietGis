-- revision: 0033_feature_comments
-- down_revision: 0032_feature_edit_leases
-- Draft converted from versions/0033_feature_comments.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
ALTER TABLE collaboration.messages ADD COLUMN source_id uuid, ADD COLUMN feature_id
    varchar(128),
      ADD COLUMN longitude double precision, ADD COLUMN latitude double precision,
      ADD COLUMN mentions jsonb NOT NULL DEFAULT '[]'::jsonb;
    ALTER TABLE collaboration.messages ADD CONSTRAINT message_feature_pair CHECK (
      (source_id IS NULL AND feature_id IS NULL) OR (source_id IS NOT NULL AND feature_id IS NOT
      NULL AND recipient_id IS NULL));
    ALTER TABLE collaboration.messages ADD CONSTRAINT message_source_fk FOREIGN
    KEY(organization_id,project_id,source_id)
      REFERENCES spatial.data_sources(organization_id,project_id,id);
    CREATE INDEX feature_comments_recent ON collaboration.messages(organization_id,project_id,
    source_id,feature_id,created_at DESC);
    ALTER TABLE collaboration.tasks ADD COLUMN source_id uuid, ADD COLUMN feature_id varchar(128);
    ALTER TABLE collaboration.tasks ADD CONSTRAINT task_feature_pair CHECK ((source_id IS
    NULL)=(feature_id IS NULL));
    ALTER TABLE collaboration.tasks ADD CONSTRAINT task_spatial_source_fk FOREIGN
    KEY(organization_id,project_id,source_id)
      REFERENCES spatial.data_sources(organization_id,project_id,id);
    CREATE TABLE collaboration.comment_mentions (
      organization_id uuid NOT NULL, project_id uuid NOT NULL, message_id uuid NOT NULL,
      user_id uuid NOT NULL REFERENCES identity.users(id), read_at timestamptz,
      PRIMARY KEY(organization_id,project_id,message_id,user_id),
      FOREIGN KEY(organization_id,project_id,message_id) REFERENCES
      collaboration.messages(organization_id,project_id,id)
    );
    CREATE INDEX comment_mentions_inbox ON collaboration.comment_mentions(organization_id,
    project_id,user_id,read_at);
    ALTER TABLE collaboration.comment_mentions ENABLE ROW LEVEL SECURITY;
    ALTER TABLE collaboration.comment_mentions FORCE ROW LEVEL SECURITY;

CREATE POLICY mentions_read ON collaboration.comment_mentions FOR SELECT TO openvietgis_runtime USING (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
      AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
      AND NOT gis_access.scoped(organization_id,project_id) AND user_id=NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid);

CREATE POLICY mentions_create ON collaboration.comment_mentions FOR INSERT TO
    openvietgis_runtime WITH CHECK (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
      AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
      AND NOT gis_access.scoped(organization_id,project_id)
      AND user_id<>NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid AND EXISTS(SELECT 1 FROM collaboration.messages m WHERE
      m.organization_id=comment_mentions.organization_id
      AND m.project_id=comment_mentions.project_id AND m.id=comment_mentions.message_id AND
      m.source_id IS NOT NULL AND m.author_id=NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid));

CREATE POLICY mentions_update ON collaboration.comment_mentions FOR UPDATE TO openvietgis_runtime USING (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
      AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
      AND NOT gis_access.scoped(organization_id,project_id) AND user_id=NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid) WITH CHECK (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
      AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
      AND NOT gis_access.scoped(organization_id,project_id) AND user_id=NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid);

GRANT SELECT,INSERT,UPDATE(read_at) ON collaboration.comment_mentions TO openvietgis_runtime;

CREATE FUNCTION collaboration.publish_mention_read() RETURNS trigger LANGUAGE plpgsql AS $$
    BEGIN
      PERFORM pg_notify('ovg_team_collaboration',json_build_object('o',NEW.organization_id,'p',
      NEW.project_id,'a',NEW.user_id,'b',NULL)::text);
      RETURN NEW;
    END $$;
    CREATE TRIGGER mention_read_event AFTER UPDATE OF read_at ON collaboration.comment_mentions
      FOR EACH ROW EXECUTE FUNCTION collaboration.publish_mention_read();
