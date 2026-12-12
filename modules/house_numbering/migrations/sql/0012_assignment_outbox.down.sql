-- revision: hn_0012_assignment_outbox

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM house_numbering.assignment_outbox) THEN
        RAISE EXCEPTION 'Cannot remove a nonempty House Numbering assignment outbox';
    END IF;
END;
$$;

DROP TRIGGER hn_assignment_outbox_record ON house_numbering.assignments;
DROP FUNCTION house_numbering.record_assignment_event();
DROP TABLE house_numbering.assignment_outbox;
