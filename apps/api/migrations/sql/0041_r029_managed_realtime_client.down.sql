-- revision: 0041_r029_managed_realtime
-- Draft converted from versions/0041_r029_managed_realtime_client.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
DROP TRIGGER IF EXISTS trg_r029_record_changeset_event ON editing.changesets;

DROP FUNCTION IF EXISTS integration_hub.r029_record_changeset_event();

DROP TABLE IF EXISTS integration_hub.desktop_commands;

DROP TABLE IF EXISTS integration_hub.project_events;

DROP TABLE IF EXISTS integration_hub.project_event_counters;

DROP TABLE IF EXISTS integration_hub.managed_sessions;
