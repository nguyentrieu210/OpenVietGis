WITH input AS MATERIALIZED (
    SELECT geometry g
    FROM spatial.reference_features
    WHERE organization_id=$1 AND project_id=$2 AND source_id=$3
      AND feature_id=$4 AND content_revision=$5 AND schema_revision=$6
      AND geometry_state='present' AND geometry IS NOT NULL
      AND ST_SRID(geometry)=4326 AND ST_NDims(geometry)=2
      AND GeometryType(geometry)='POLYGON' AND NOT ST_IsEmpty(geometry)
      AND ST_NPoints(geometry) BETWEEN 4 AND 512
      AND NOT ST_IsValid(geometry)
), repaired AS MATERIALIZED (
    SELECT g,ST_MakeValid(g) fixed FROM input
)
SELECT jsonb_build_object('original',ST_AsGeoJSON(g,15,0)::jsonb,
    'repaired',ST_AsGeoJSON(fixed,15,0)::jsonb,
    'reason',ST_IsValidReason(g),'valid',ST_IsValid(fixed),
    'empty',ST_IsEmpty(fixed),'type',GeometryType(fixed))
FROM repaired
