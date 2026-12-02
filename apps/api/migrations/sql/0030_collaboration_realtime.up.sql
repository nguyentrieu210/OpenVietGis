-- revision: 0030_collaboration_realtime
-- down_revision: 0029_team_chat_tasks
-- Draft converted from versions/0030_collaboration_realtime.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
ALTER TABLE collaboration.messages ADD COLUMN recipient_id uuid REFERENCES identity.users(id);
      ALTER TABLE collaboration.messages ADD CONSTRAINT distinct_dm_participants
        CHECK(recipient_id IS NULL OR recipient_id<>author_id);
      CREATE INDEX direct_messages_recent ON
        collaboration.messages(organization_id,project_id,recipient_id,author_id,created_at DESC);
      ALTER TABLE collaboration.tasks ADD COLUMN source_message_id uuid;
      ALTER TABLE collaboration.tasks ADD CONSTRAINT task_source_message_fk FOREIGN
        KEY(organization_id,project_id,source_message_id)
        REFERENCES collaboration.messages(organization_id,project_id,id);
      CREATE TABLE collaboration.task_notification_reads (
        organization_id uuid NOT NULL, project_id uuid NOT NULL, task_id uuid NOT NULL, user_id
          uuid NOT NULL,
        read_at timestamptz NOT NULL DEFAULT now(),
        PRIMARY KEY(organization_id,project_id,task_id,user_id),
        FOREIGN KEY(organization_id,project_id,task_id) REFERENCES
          collaboration.tasks(organization_id,project_id,id)
      );

DROP POLICY messages_read ON collaboration.messages;

CREATE POLICY messages_read ON collaboration.messages FOR SELECT TO
      openvietgis_runtime
      USING (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
      AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
      AND NOT gis_access.scoped(organization_id,project_id) AND NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid IS NOT NULL AND (recipient_id IS NULL OR NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid IN
        (author_id,recipient_id)));

DROP POLICY tasks_create ON collaboration.tasks;

CREATE POLICY tasks_create ON collaboration.tasks FOR INSERT TO
      openvietgis_runtime WITH CHECK
      (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
      AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
      AND NOT gis_access.scoped(organization_id,project_id) AND creator_id=NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid AND (source_message_id IS NULL OR EXISTS(
        SELECT 1 FROM collaboration.messages m WHERE m.organization_id=tasks.organization_id
          AND m.project_id=tasks.project_id
        AND m.id=tasks.source_message_id AND m.recipient_id IS NULL)));

ALTER TABLE collaboration.task_notification_reads ENABLE ROW LEVEL SECURITY;

ALTER TABLE collaboration.task_notification_reads FORCE ROW LEVEL SECURITY;

CREATE POLICY notification_own_read ON collaboration.task_notification_reads
      FOR SELECT TO openvietgis_runtime
      USING (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
      AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
      AND NOT gis_access.scoped(organization_id,project_id) AND user_id=NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid);

CREATE POLICY notification_own_create ON
      collaboration.task_notification_reads FOR INSERT TO openvietgis_runtime
      WITH CHECK (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
      AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
      AND NOT gis_access.scoped(organization_id,project_id) AND user_id=NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid AND EXISTS (
        SELECT 1 FROM collaboration.tasks t WHERE
          t.organization_id=task_notification_reads.organization_id
        AND t.project_id=task_notification_reads.project_id AND t.id=task_notification_reads.task_id
        AND t.assignee_id=NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid AND t.creator_id<>NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid));

GRANT SELECT,INSERT ON collaboration.task_notification_reads TO openvietgis_runtime;

CREATE FUNCTION collaboration.publish_change() RETURNS trigger LANGUAGE plpgsql AS $$
      DECLARE a uuid; b uuid;
      BEGIN
        IF TG_TABLE_NAME='messages' THEN
          IF NEW.recipient_id IS NOT NULL THEN a:=NEW.author_id; b:=NEW.recipient_id; END IF;
        ELSIF TG_TABLE_NAME='task_notification_reads' THEN
          a:=NEW.user_id;
        END IF;
        PERFORM pg_notify('ovg_team_collaboration',json_build_object(
          'o',NEW.organization_id,'p',NEW.project_id,'a',a,'b',b)::text);
        RETURN NEW;
      END;
      $$;
      CREATE TRIGGER messages_realtime AFTER INSERT ON collaboration.messages FOR EACH ROW
        EXECUTE FUNCTION collaboration.publish_change();
      CREATE TRIGGER tasks_realtime AFTER INSERT OR UPDATE ON collaboration.tasks FOR EACH ROW
        EXECUTE FUNCTION collaboration.publish_change();
      CREATE TRIGGER reads_realtime AFTER INSERT ON collaboration.task_notification_reads FOR
        EACH ROW EXECUTE FUNCTION collaboration.publish_change();
