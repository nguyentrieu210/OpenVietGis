SELECT * FROM transfers.jobs
WHERE organization_id=$1 AND project_id=$2 AND kind='import'
AND attempt_count BETWEEN 0 AND 4
AND CASE
    WHEN status='queued' AND attempt_count=0 THEN
        CASE WHEN pg_input_is_valid(options_json->>'scheduled_at','timestamp with time zone')
             THEN (options_json->>'scheduled_at')::timestamptz <= $4
             ELSE false END
    WHEN status='recoverable_failed' AND attempt_count>=1 THEN true
    WHEN status='active' AND attempt_count>=1 THEN updated_at <= $4 - interval '15 minutes'
    ELSE false
END
ORDER BY updated_at ASC,id ASC
LIMIT $3
