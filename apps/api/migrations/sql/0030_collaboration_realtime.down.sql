-- revision: 0030_collaboration_realtime
-- Draft converted from versions/0030_collaboration_realtime.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
-- Refuse silent conversion of private chats into public messages.

-- A migration owner may be subject to FORCE RLS; temporarily remove FORCE

-- inside this transactional migration before inspecting for private rows.

ALTER TABLE collaboration.messages NO FORCE ROW LEVEL SECURITY;

DO $$ BEGIN IF EXISTS(SELECT 1 FROM collaboration.messages WHERE recipient_id
      IS NOT NULL) THEN
      RAISE EXCEPTION 'Private messages exist; backup and explicit migration plan required';
        END IF; END $$;

ALTER TABLE collaboration.messages FORCE ROW LEVEL SECURITY;

DROP POLICY tasks_create ON collaboration.tasks;

DROP TRIGGER reads_realtime ON collaboration.task_notification_reads;

DROP TRIGGER tasks_realtime ON collaboration.tasks;

DROP TRIGGER messages_realtime ON collaboration.messages;

DROP FUNCTION collaboration.publish_change();

DROP TABLE collaboration.task_notification_reads;

ALTER TABLE collaboration.tasks DROP COLUMN source_message_id;

DROP POLICY messages_read ON collaboration.messages;

CREATE POLICY messages_read ON collaboration.messages FOR SELECT TO openvietgis_runtime USING (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
      AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
      AND NOT gis_access.scoped(organization_id,project_id) AND NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid IS NOT NULL);

CREATE POLICY tasks_create ON collaboration.tasks FOR INSERT TO openvietgis_runtime WITH CHECK (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
      AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
      AND NOT gis_access.scoped(organization_id,project_id) AND creator_id=NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid);

ALTER TABLE collaboration.messages DROP COLUMN recipient_id;
