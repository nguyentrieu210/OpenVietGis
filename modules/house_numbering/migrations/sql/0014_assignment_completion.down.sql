-- revision: hn_0014_assignment_completion

DO $$
BEGIN
    IF row_security_active('house_numbering.assignment_completions'::regclass)
       OR row_security_active('house_numbering.assignment_survey_links'::regclass) THEN
        RAISE EXCEPTION 'Cannot verify assignment evidence under an RLS-restricted role';
    END IF;
    IF EXISTS (SELECT 1 FROM house_numbering.assignment_completions)
       OR EXISTS (SELECT 1 FROM house_numbering.assignment_survey_links)
       OR EXISTS (SELECT 1 FROM house_numbering.assignment_outbox WHERE kind='survey_completed') THEN
        RAISE EXCEPTION 'Cannot remove stored survey assignment completion evidence';
    END IF;
END;
$$;

ALTER TABLE house_numbering.assignment_outbox DROP CONSTRAINT assignment_outbox_kind_check;
ALTER TABLE house_numbering.assignment_outbox ADD CONSTRAINT assignment_outbox_kind_check
    CHECK (kind = 'survey_assigned');
DROP POLICY hn_assignment_relay_completion_opt_in ON house_numbering.assignment_outbox;
DROP FUNCTION house_numbering.assignment_relay_allows_completion();
ALTER TABLE house_numbering.assignment_relay_bindings DROP COLUMN allow_completion;
DROP TRIGGER hn_guard_completed_assignment ON house_numbering.assignments;
DROP FUNCTION house_numbering.guard_completed_assignment();
DROP TABLE house_numbering.assignment_completions;
DROP TABLE house_numbering.assignment_survey_links;
