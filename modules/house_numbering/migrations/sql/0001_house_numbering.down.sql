-- revision: hn_0001_house_numbering
-- Draft converted from versions/0001_house_numbering.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
DROP TABLE house_numbering.access_log;

DROP TABLE house_numbering.documents;

DROP TABLE house_numbering.restricted_households;

DROP TABLE house_numbering.assignments;

DROP TABLE house_numbering.surveys;

DROP TABLE house_numbering.reconcile_cases;

DROP TABLE house_numbering.import_batches;

DROP TABLE house_numbering.proposal_items;

DROP TABLE house_numbering.proposals;

DROP TABLE house_numbering.previews;

DROP TABLE house_numbering.address_numbers;

DROP TABLE house_numbering.evidence;

DROP TABLE house_numbering.buildings;

DROP TABLE house_numbering.routes;

DROP TABLE house_numbering.areas;

DROP TABLE house_numbering.rules;

DROP FUNCTION house_numbering.reject_mutation();

DROP SCHEMA house_numbering;
