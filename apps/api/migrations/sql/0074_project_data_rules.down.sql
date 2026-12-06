-- revision: 0074_project_data_rules
-- Refuses while any project still has data rules: remove them explicitly first.
DO $$ BEGIN
          IF EXISTS (SELECT 1 FROM editing.project_rules) THEN
            RAISE EXCEPTION 'Remove project data rules explicitly before downgrade';
          END IF;
        END $$;

DROP TABLE editing.project_rules;
