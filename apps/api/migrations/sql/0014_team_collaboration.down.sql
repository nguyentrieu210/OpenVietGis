-- revision: 0014_team_collaboration
-- Draft converted from versions/0014_team_collaboration.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
DROP TABLE collaboration.review_comments;

DROP TABLE collaboration.change_reviews;

DROP TABLE collaboration.activities;

DROP FUNCTION collaboration.reject_activity_mutation();

DROP SCHEMA collaboration;
