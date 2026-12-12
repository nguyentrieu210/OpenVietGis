-- revision: hn_0014_assignment_completion
-- down_revision: hn_0013_assignment_relay

CREATE TABLE house_numbering.assignment_survey_links (
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    assignment_id uuid NOT NULL,
    assignment_revision bigint NOT NULL CHECK (assignment_revision > 0),
    survey_id uuid NOT NULL,
    survey_revision bigint NOT NULL CHECK (survey_revision > 0),
    building_id uuid NOT NULL,
    assignee_actor_id uuid NOT NULL,
    linked_by_actor_id uuid NOT NULL,
    linked_at timestamptz NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (organization_id, project_id, survey_id),
    UNIQUE (organization_id, project_id, assignment_id, assignment_revision, building_id),
    FOREIGN KEY (organization_id, project_id, assignment_id)
        REFERENCES house_numbering.assignments(organization_id, project_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (organization_id, project_id, survey_id)
        REFERENCES house_numbering.surveys(organization_id, project_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (organization_id, project_id, building_id)
        REFERENCES house_numbering.buildings(organization_id, project_id, id) ON DELETE RESTRICT
);

CREATE TABLE house_numbering.assignment_completions (
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    assignment_id uuid NOT NULL,
    request_id uuid NOT NULL,
    assignment_revision bigint NOT NULL CHECK (assignment_revision > 0),
    completion_revision bigint NOT NULL CHECK (completion_revision = assignment_revision + 1),
    assignee_actor_id uuid NOT NULL,
    target_count integer NOT NULL CHECK (target_count > 0),
    accepted_buildings bigint NOT NULL CHECK (accepted_buildings >= target_count),
    completed_by_actor_id uuid NOT NULL,
    completed_at timestamptz NOT NULL,
    PRIMARY KEY (organization_id, project_id, assignment_id),
    UNIQUE (organization_id, project_id, request_id),
    FOREIGN KEY (organization_id, project_id, assignment_id)
        REFERENCES house_numbering.assignments(organization_id, project_id, id) ON DELETE RESTRICT
);

ALTER TABLE house_numbering.assignment_survey_links ENABLE ROW LEVEL SECURITY;
ALTER TABLE house_numbering.assignment_survey_links FORCE ROW LEVEL SECURITY;
CREATE POLICY hn_assignment_survey_link_scope ON house_numbering.assignment_survey_links
    FOR ALL TO openvietgis_runtime
    USING (
        organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid
        AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
        AND NULLIF(current_setting('openvietgis.actor_user_id', true), '') IS NOT NULL
        AND NOT gis_access.scoped(organization_id, project_id)
    )
    WITH CHECK (
        organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid
        AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
        AND NULLIF(current_setting('openvietgis.actor_user_id', true), '') IS NOT NULL
        AND NOT gis_access.scoped(organization_id, project_id)
    );
GRANT SELECT, INSERT ON house_numbering.assignment_survey_links TO openvietgis_runtime;

ALTER TABLE house_numbering.assignment_completions ENABLE ROW LEVEL SECURITY;
ALTER TABLE house_numbering.assignment_completions FORCE ROW LEVEL SECURITY;
CREATE POLICY hn_assignment_completion_scope ON house_numbering.assignment_completions
    FOR ALL TO openvietgis_runtime
    USING (
        organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid
        AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
        AND NULLIF(current_setting('openvietgis.actor_user_id', true), '') IS NOT NULL
        AND NOT gis_access.scoped(organization_id, project_id)
    )
    WITH CHECK (
        organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid
        AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
        AND NULLIF(current_setting('openvietgis.actor_user_id', true), '') IS NOT NULL
        AND NOT gis_access.scoped(organization_id, project_id)
    );
GRANT SELECT, INSERT ON house_numbering.assignment_completions TO openvietgis_runtime;

-- Protect the terminal state even if an older API binary serves a reassign request.
CREATE FUNCTION house_numbering.guard_completed_assignment() RETURNS trigger
    LANGUAGE plpgsql SET search_path = pg_catalog AS $$
BEGIN
    IF EXISTS (
        SELECT 1 FROM house_numbering.assignment_completions
        WHERE organization_id=OLD.organization_id AND project_id=OLD.project_id
          AND assignment_id=OLD.id
    ) THEN
        RAISE EXCEPTION 'Completed assignment cannot be reassigned' USING ERRCODE='OV409';
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER hn_guard_completed_assignment
    BEFORE UPDATE OF assignee_actor_id ON house_numbering.assignments
    FOR EACH ROW EXECUTE FUNCTION house_numbering.guard_completed_assignment();

ALTER TABLE house_numbering.assignment_outbox DROP CONSTRAINT assignment_outbox_kind_check;
ALTER TABLE house_numbering.assignment_outbox ADD CONSTRAINT assignment_outbox_kind_check
    CHECK (kind IN ('survey_assigned','survey_completed'));

ALTER TABLE house_numbering.assignment_relay_bindings
    ADD COLUMN allow_completion boolean NOT NULL DEFAULT false;

CREATE FUNCTION house_numbering.assignment_relay_allows_completion() RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (
        SELECT 1 FROM house_numbering.assignment_relay_bindings
        WHERE login_role=SESSION_USER AND enabled AND allow_completion
    )
$$;

CREATE POLICY hn_assignment_relay_completion_opt_in ON house_numbering.assignment_outbox
    AS RESTRICTIVE FOR SELECT
    USING (kind = 'survey_assigned' OR (SELECT house_numbering.assignment_relay_allows_completion()));
