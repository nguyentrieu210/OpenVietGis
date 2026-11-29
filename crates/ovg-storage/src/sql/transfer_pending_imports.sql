SELECT * FROM transfers.jobs
WHERE organization_id=$1 AND project_id=$2 AND kind='import'
  AND status IN ('queued','active','recoverable_failed')
ORDER BY CASE WHEN status='recoverable_failed' THEN 0
              WHEN status='queued' THEN 1 ELSE 2 END,
         updated_at ASC,id ASC
LIMIT $3
