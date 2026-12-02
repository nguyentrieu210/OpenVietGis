-- revision: 0014_team_collaboration
-- down_revision: 0013_external_sources
-- Draft converted from versions/0014_team_collaboration.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
CREATE SCHEMA collaboration;

GRANT USAGE ON SCHEMA collaboration TO openvietgis_runtime;

CREATE OR REPLACE FUNCTION collaboration.reject_activity_mutation() RETURNS trigger
        LANGUAGE plpgsql AS $$
        BEGIN
            RAISE EXCEPTION 'project activity rows are append-only';
        END;
        $$;

CREATE TABLE collaboration.activities (
            id uuid PRIMARY KEY,
            organization_id uuid NOT NULL,
            project_id uuid NOT NULL,
            actor_type varchar(32) NOT NULL,
            actor_id uuid NOT NULL,
            actor_display varchar(200) NOT NULL,
            event_kind varchar(64) NOT NULL,
            resource_type varchar(64) NOT NULL,
            resource_id uuid NOT NULL,
            revision_ref varchar(64) NULL,
            summary varchar(500) NOT NULL,
            metadata jsonb NOT NULL DEFAULT '{}'::jsonb,
            created_at timestamptz NOT NULL,
            CONSTRAINT fk_collab_act_project
                FOREIGN KEY (organization_id, project_id)
                REFERENCES workspace.projects(organization_id, id)
                ON DELETE RESTRICT
        );

CREATE TABLE collaboration.change_reviews (
            id uuid PRIMARY KEY,
            organization_id uuid NOT NULL,
            project_id uuid NOT NULL,
            source_id uuid NOT NULL,
            changeset_id uuid NOT NULL,
            content_revision varchar(64) NOT NULL,
            requested_by_actor_id uuid NOT NULL,
            assignee_user_id uuid NOT NULL,
            status varchar(32) NOT NULL DEFAULT 'pending',
            decision_note varchar(500) NOT NULL DEFAULT '',
            decided_by_actor_id uuid NULL,
            created_at timestamptz NOT NULL,
            updated_at timestamptz NOT NULL,
            decided_at timestamptz NULL,
            CONSTRAINT ck_collab_review_status CHECK (
                status IN ('pending', 'approved', 'changes_requested')
            ),
            CONSTRAINT fk_collab_rev_changeset
                FOREIGN KEY (organization_id, project_id, changeset_id)
                REFERENCES editing.changesets(organization_id, project_id, id)
                ON DELETE RESTRICT
        );

CREATE TABLE collaboration.review_comments (
            id uuid PRIMARY KEY,
            organization_id uuid NOT NULL,
            project_id uuid NOT NULL,
            review_id uuid NOT NULL,
            changeset_id uuid NOT NULL,
            content_revision varchar(64) NOT NULL,
            feature_id varchar(128) NULL,
            body varchar(2000) NOT NULL,
            author_actor_id uuid NOT NULL,
            author_display varchar(200) NOT NULL,
            created_at timestamptz NOT NULL,
            CONSTRAINT fk_collab_comment_review
                FOREIGN KEY (review_id)
                REFERENCES collaboration.change_reviews(id)
                ON DELETE RESTRICT
        );

ALTER TABLE collaboration.activities ENABLE ROW LEVEL SECURITY;

ALTER TABLE collaboration.activities FORCE ROW LEVEL SECURITY;

CREATE POLICY collab_activities_project_scope ON collaboration.activities
            FOR ALL TO openvietgis_runtime
            USING (
                organization_id = NULLIF(
                    current_setting('openvietgis.organization_id', true), ''
                )::uuid
                AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
            )
            WITH CHECK (
                organization_id = NULLIF(
                    current_setting('openvietgis.organization_id', true), ''
                )::uuid
                AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
            );

ALTER TABLE collaboration.change_reviews ENABLE ROW LEVEL SECURITY;

ALTER TABLE collaboration.change_reviews FORCE ROW LEVEL SECURITY;

CREATE POLICY collab_change_reviews_project_scope ON collaboration.change_reviews
            FOR ALL TO openvietgis_runtime
            USING (
                organization_id = NULLIF(
                    current_setting('openvietgis.organization_id', true), ''
                )::uuid
                AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
            )
            WITH CHECK (
                organization_id = NULLIF(
                    current_setting('openvietgis.organization_id', true), ''
                )::uuid
                AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
            );

ALTER TABLE collaboration.review_comments ENABLE ROW LEVEL SECURITY;

ALTER TABLE collaboration.review_comments FORCE ROW LEVEL SECURITY;

CREATE POLICY collab_review_comments_project_scope ON collaboration.review_comments
            FOR ALL TO openvietgis_runtime
            USING (
                organization_id = NULLIF(
                    current_setting('openvietgis.organization_id', true), ''
                )::uuid
                AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
            )
            WITH CHECK (
                organization_id = NULLIF(
                    current_setting('openvietgis.organization_id', true), ''
                )::uuid
                AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
            );

CREATE TRIGGER trg_collab_activities_immutable
        BEFORE UPDATE OR DELETE ON collaboration.activities
        FOR EACH ROW EXECUTE FUNCTION collaboration.reject_activity_mutation();

GRANT SELECT, INSERT ON collaboration.activities TO openvietgis_runtime;

GRANT SELECT, INSERT, UPDATE ON collaboration.change_reviews TO openvietgis_runtime;

GRANT SELECT, INSERT ON collaboration.review_comments TO openvietgis_runtime;
