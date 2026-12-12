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
