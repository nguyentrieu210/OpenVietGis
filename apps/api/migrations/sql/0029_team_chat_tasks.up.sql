-- revision: 0029_team_chat_tasks
-- down_revision: 0028_marketplace_developers
-- Draft converted from versions/0029_team_chat_tasks.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
CREATE TABLE collaboration.messages (
        organization_id uuid NOT NULL, project_id uuid NOT NULL, id uuid NOT NULL,
        author_id uuid NOT NULL REFERENCES identity.users(id),
        author_name varchar(200) NOT NULL,
        body varchar(4000) NOT NULL CHECK(length(trim(body))>0),
        created_at timestamptz NOT NULL DEFAULT now(),
        PRIMARY KEY(organization_id,project_id,id),
        FOREIGN KEY(organization_id,project_id) REFERENCES workspace.projects(organization_id,id)
      );
      CREATE TABLE collaboration.tasks (
        organization_id uuid NOT NULL, project_id uuid NOT NULL, id uuid NOT NULL,
        creator_id uuid NOT NULL REFERENCES identity.users(id),
        creator_name varchar(200) NOT NULL,
        assignee_id uuid NOT NULL REFERENCES identity.users(id),
        assignee_name varchar(200) NOT NULL,
        title varchar(200) NOT NULL CHECK(length(trim(title))>0),
        description varchar(2000) NOT NULL DEFAULT '',
        status varchar(16) NOT NULL DEFAULT 'todo' CHECK(status IN ('todo','in_progress','done')),
        priority varchar(16) NOT NULL CHECK(priority IN ('low','normal','high')),
        due_date date, longitude double precision, latitude double precision,
        CHECK ((longitude IS NULL AND latitude IS NULL) OR
               (longitude IS NOT NULL AND latitude IS NOT NULL AND longitude BETWEEN -180 AND
                 180 AND latitude BETWEEN -90 AND 90)),
        revision integer NOT NULL DEFAULT 1 CHECK(revision>=1),
        created_at timestamptz NOT NULL DEFAULT now(), updated_at timestamptz NOT NULL DEFAULT
          now(),
        PRIMARY KEY(organization_id,project_id,id),
        FOREIGN KEY(organization_id,project_id) REFERENCES workspace.projects(organization_id,id)
      );
      CREATE INDEX messages_recent ON
        collaboration.messages(organization_id,project_id,created_at DESC,id);
      CREATE INDEX tasks_recent ON collaboration.tasks(organization_id,project_id,updated_at
        DESC,id);
      CREATE INDEX tasks_assignee ON
        collaboration.tasks(organization_id,project_id,assignee_id,status);

ALTER TABLE collaboration.messages ENABLE ROW LEVEL SECURITY;

ALTER TABLE collaboration.messages FORCE ROW LEVEL SECURITY;

CREATE POLICY messages_read ON collaboration.messages FOR SELECT TO openvietgis_runtime USING (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
      AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
      AND NOT gis_access.scoped(organization_id,project_id) AND NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid IS NOT NULL);

CREATE POLICY messages_create ON collaboration.messages FOR INSERT TO openvietgis_runtime WITH CHECK (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
      AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
      AND NOT gis_access.scoped(organization_id,project_id) AND author_id=NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid);

GRANT SELECT,INSERT ON collaboration.messages TO openvietgis_runtime;

ALTER TABLE collaboration.tasks ENABLE ROW LEVEL SECURITY;

ALTER TABLE collaboration.tasks FORCE ROW LEVEL SECURITY;

CREATE POLICY tasks_read ON collaboration.tasks FOR SELECT TO openvietgis_runtime USING (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
      AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
      AND NOT gis_access.scoped(organization_id,project_id) AND NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid IS NOT NULL);

CREATE POLICY tasks_create ON collaboration.tasks FOR INSERT TO openvietgis_runtime WITH CHECK (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
      AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
      AND NOT gis_access.scoped(organization_id,project_id) AND creator_id=NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid);

GRANT SELECT,INSERT ON collaboration.tasks TO openvietgis_runtime;

CREATE POLICY tasks_update ON collaboration.tasks FOR UPDATE TO
      openvietgis_runtime
      USING (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
      AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
      AND NOT gis_access.scoped(organization_id,project_id) AND NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid IN (creator_id,assignee_id))
      WITH CHECK (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
      AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid
      AND NOT gis_access.scoped(organization_id,project_id) AND NULLIF(current_setting('openvietgis.actor_user_id',true),'')::uuid IN (creator_id,assignee_id));

GRANT UPDATE(status,revision,updated_at) ON collaboration.tasks TO openvietgis_runtime;
