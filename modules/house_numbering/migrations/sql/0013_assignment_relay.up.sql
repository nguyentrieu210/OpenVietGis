-- revision: hn_0013_assignment_relay
-- down_revision: hn_0012_assignment_outbox

CREATE TABLE house_numbering.assignment_relay_bindings (
    organization_id uuid PRIMARY KEY REFERENCES org.organizations(id) ON DELETE RESTRICT,
    login_role name NOT NULL UNIQUE,
    binding_id text NOT NULL UNIQUE CHECK (binding_id ~ '^[a-z0-9-]{1,64}$'),
    enabled boolean NOT NULL DEFAULT false
);

-- Only the operator can enroll a database login. A relay login can ask for
-- its own scope, and neither a request setting nor SET ROLE can change it.
CREATE FUNCTION house_numbering.assignment_relay_scope()
    RETURNS TABLE(organization_id uuid, binding_id text)
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT b.organization_id, b.binding_id
    FROM house_numbering.assignment_relay_bindings AS b
    WHERE b.login_role = SESSION_USER AND b.enabled
$$;
REVOKE ALL ON FUNCTION house_numbering.assignment_relay_scope() FROM PUBLIC;

ALTER TABLE house_numbering.assignment_outbox
    ADD CONSTRAINT hn_assignment_outbox_tenant_event UNIQUE (organization_id, id);
CREATE INDEX hn_assignment_outbox_relay_order ON house_numbering.assignment_outbox
    (organization_id, occurred_at, id);
CREATE POLICY hn_assignment_outbox_relay_read ON house_numbering.assignment_outbox
    FOR SELECT USING (
        organization_id = (SELECT s.organization_id FROM house_numbering.assignment_relay_scope() s)
    );

CREATE TABLE house_numbering.assignment_relay_delivery (
    organization_id uuid NOT NULL,
    event_id uuid NOT NULL,
    attempts bigint NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    next_attempt_at timestamptz NOT NULL DEFAULT CURRENT_TIMESTAMP,
    lease_id uuid,
    lease_until timestamptz,
    received_at timestamptz,
    last_http_status smallint CHECK (last_http_status BETWEEN 100 AND 599),
    PRIMARY KEY (organization_id, event_id),
    FOREIGN KEY (organization_id, event_id)
        REFERENCES house_numbering.assignment_outbox(organization_id, id) ON DELETE RESTRICT,
    CHECK ((lease_id IS NULL) = (lease_until IS NULL)),
    CHECK (received_at IS NULL OR (
        lease_id IS NULL AND last_http_status IS NOT NULL AND last_http_status IN (200, 201)
    ))
);

ALTER TABLE house_numbering.assignment_relay_delivery ENABLE ROW LEVEL SECURITY;
ALTER TABLE house_numbering.assignment_relay_delivery FORCE ROW LEVEL SECURITY;
CREATE POLICY hn_assignment_relay_delivery_scope ON house_numbering.assignment_relay_delivery
    FOR ALL
    USING (organization_id = (SELECT s.organization_id FROM house_numbering.assignment_relay_scope() s))
    WITH CHECK (organization_id = (SELECT s.organization_id FROM house_numbering.assignment_relay_scope() s));
