SELECT CASE WHEN count(*) > 0 AND bool_and(
    geometry IS NOT NULL AND geometry_state='present'
    AND ST_SRID(geometry)=3857 AND ST_NDims(geometry)=2
    AND GeometryType(geometry)='LINESTRING' AND NOT ST_IsEmpty(geometry)
) THEN sum(ST_NPoints(geometry))::bigint ELSE NULL END
FROM spatial.reference_features
WHERE organization_id=$1 AND project_id=$2 AND source_id=$3
AND (cardinality($4::text[])=0 OR feature_id=ANY($4))
