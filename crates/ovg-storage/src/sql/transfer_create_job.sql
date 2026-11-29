INSERT INTO transfers.jobs (
                 id, organization_id, project_id, operation_id, kind, request_fingerprint, status,
                 actor_type, actor_id, actor_display_snapshot, credential_id, source_asset_id,
                 target_source_id, target_layer_id, source_content_revision,
                 source_schema_revision, artifact_id, attempt_count, options_json,
                 inspection_report, result_report, error_code, error_message, created_at,
                 updated_at, completed_at
             ) VALUES (
                 $1, $2, $3, $4, $5, $6, CASE WHEN $17 THEN 'queued' ELSE 'active' END, 'human', $7, $8, NULL, $9, $10, $11, $12, $13,
                 NULL, CASE WHEN $17 THEN 0 ELSE 1 END, $14, $15, NULL, NULL, NULL, $16, $16, NULL
             )
