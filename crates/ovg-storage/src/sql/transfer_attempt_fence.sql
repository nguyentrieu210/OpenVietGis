SELECT status, attempt_count FROM transfers.jobs
WHERE organization_id=$1 AND project_id=$2 AND id=$3
FOR UPDATE
