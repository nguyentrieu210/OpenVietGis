-- revision: 0027_partner_platform
-- Draft converted from versions/0027_partner_platform.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
DROP TRIGGER integration_review_event ON collaboration.activities;
      DROP TRIGGER integration_changeset_event ON editing.changesets;
      DROP FUNCTION extensions.capture_review_event();
      DROP FUNCTION extensions.capture_changeset_event();
      DROP TABLE extensions.integration_events;
      DROP TABLE extensions.partner_contributions;
