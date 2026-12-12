-- revision: hn_0013_assignment_relay

DO $$
BEGIN
    IF row_security_active('house_numbering.assignment_relay_delivery'::regclass) THEN
        RAISE EXCEPTION 'Cannot verify relay storage before downgrade under an RLS-restricted role';
    END IF;
    IF EXISTS (SELECT 1 FROM house_numbering.assignment_relay_bindings)
       OR EXISTS (SELECT 1 FROM house_numbering.assignment_relay_delivery) THEN
        RAISE EXCEPTION 'Cannot remove configured or used House Numbering relay storage';
    END IF;
END;
$$;

DROP TABLE house_numbering.assignment_relay_delivery;
DROP POLICY hn_assignment_outbox_relay_read ON house_numbering.assignment_outbox;
DROP INDEX house_numbering.hn_assignment_outbox_relay_order;
ALTER TABLE house_numbering.assignment_outbox DROP CONSTRAINT hn_assignment_outbox_tenant_event;
DROP FUNCTION house_numbering.assignment_relay_scope();
DROP TABLE house_numbering.assignment_relay_bindings;
