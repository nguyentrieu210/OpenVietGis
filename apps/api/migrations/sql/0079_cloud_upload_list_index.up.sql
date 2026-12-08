-- revision: 0079_cloud_upload_list_index
-- down_revision: 0078_cloud_upload_sessions
-- Additive: serves an actor's own session listing in one project, newest first, with keyset
-- pagination on (created_at, id). No data is changed.
CREATE INDEX ix_cloud_upload_actor_list
        ON transfers.cloud_upload_sessions
        (organization_id, project_id, actor_type, actor_id, created_at DESC, id DESC);
