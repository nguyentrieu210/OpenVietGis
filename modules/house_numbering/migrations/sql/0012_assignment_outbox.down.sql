-- revision: hn_0012_assignment_outbox

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM house_numbering.assignment_outbox) THEN
        RAISE EXCEPTION 'Cannot remove a nonempty House Numbering assignment outbox';
    END IF;
END;
$$;

DROP TABLE house_numbering.assignment_outbox;
