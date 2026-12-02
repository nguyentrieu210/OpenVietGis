-- revision: 0031_spatial_presence_events
-- Draft converted from versions/0031_spatial_presence_events.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
DROP TRIGGER collaboration_spatial_changeset ON editing.changesets;

DROP FUNCTION collaboration.publish_spatial_change();
