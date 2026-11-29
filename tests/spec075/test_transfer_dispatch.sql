-- Synthetic minimal fixture for exact Core SQL statements, not RLS qualification.
CREATE SCHEMA transfers;
CREATE TABLE transfers.jobs (
 id uuid PRIMARY KEY, organization_id uuid NOT NULL, project_id uuid NOT NULL,
 operation_id uuid NOT NULL, kind text NOT NULL, request_fingerprint text NOT NULL,
 status text NOT NULL, actor_type text NOT NULL, actor_id uuid NOT NULL,
 actor_display_snapshot text NOT NULL, credential_id uuid, source_asset_id uuid,
 target_source_id uuid, target_layer_id uuid, source_content_revision text,
 source_schema_revision text, artifact_id uuid, attempt_count int NOT NULL,
 options_json jsonb, inspection_report jsonb,result_report jsonb,
 error_code text,error_message text,created_at timestamptz,updated_at timestamptz,completed_at timestamptz,
 UNIQUE(organization_id,project_id,operation_id)
);
