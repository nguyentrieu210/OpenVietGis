SELECT jsonb_build_object('feature_id',feature_id,
    'geometry',ST_AsGeoJSON(geometry,15,0)::jsonb)
FROM spatial.reference_features
WHERE organization_id=$1 AND project_id=$2 AND source_id=$3
AND (cardinality($4::text[])=0 OR feature_id=ANY($4))
ORDER BY feature_id
