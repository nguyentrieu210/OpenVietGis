-- revision: hn_0012_assignment_outbox
-- down_revision: hn_0011_survey_signoffs

CREATE TABLE house_numbering.assignment_outbox (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    assignment_id uuid NOT NULL,
    assignment_revision bigint NOT NULL CHECK (assignment_revision > 0),
    version smallint NOT NULL DEFAULT 1 CHECK (version = 1),
    kind text NOT NULL DEFAULT 'survey_assigned' CHECK (kind = 'survey_assigned'),
    occurred_at timestamptz NOT NULL,
    UNIQUE (organization_id, project_id, assignment_id, assignment_revision),
    FOREIGN KEY (organization_id, project_id, assignment_id)
        REFERENCES house_numbering.assignments(organization_id, project_id, id) ON DELETE RESTRICT
);

ALTER TABLE house_numbering.assignment_outbox ENABLE ROW LEVEL SECURITY;
ALTER TABLE house_numbering.assignment_outbox FORCE ROW LEVEL SECURITY;
CREATE POLICY hn_assignment_outbox_insert ON house_numbering.assignment_outbox
    FOR INSERT TO openvietgis_runtime
    WITH CHECK (
        organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid
        AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
        AND NULLIF(current_setting('openvietgis.actor_user_id', true), '') IS NOT NULL
        AND NOT gis_access.scoped(organization_id, project_id)
    );
GRANT INSERT ON house_numbering.assignment_outbox TO openvietgis_runtime;

CREATE FUNCTION house_numbering.record_assignment_event() RETURNS trigger
    LANGUAGE plpgsql SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'UPDATE' THEN
        IF OLD.assignee_actor_id IS NOT DISTINCT FROM NEW.assignee_actor_id THEN
            RETURN NEW;
        END IF;
    END IF;
    INSERT INTO house_numbering.assignment_outbox (
        organization_id, project_id, assignment_id, assignment_revision, occurred_at
    ) VALUES (NEW.organization_id, NEW.project_id, NEW.id, NEW.revision, NEW.updated_at);
    RETURN NEW;
END;
$$;

CREATE TRIGGER hn_assignment_outbox_record
    AFTER INSERT OR UPDATE OF assignee_actor_id ON house_numbering.assignments
    FOR EACH ROW EXECUTE FUNCTION house_numbering.record_assignment_event();
