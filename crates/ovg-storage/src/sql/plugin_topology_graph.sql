WITH selected AS MATERIALIZED (
 SELECT feature_id COLLATE "C" AS feature_id, geometry AS g
 FROM spatial.reference_features
 WHERE organization_id=$1 AND project_id=$2 AND source_id=$3
 AND (cardinality($4::text[])=0 OR feature_id=ANY($4))
), budget AS MATERIALIZED (
 SELECT count(*) AS n, coalesce(sum(ST_NPoints(g)),0) AS positions,
 coalesce(bool_and(g IS NOT NULL AND NOT ST_IsEmpty(g) AND ST_IsValid(g)
 AND ST_NDims(g)=2 AND ST_SRID(g)=4326 AND GeometryType(g)=$5),false) AS valid
 FROM selected
), a AS MATERIALIZED (
 SELECT s.* FROM selected s CROSS JOIN budget b
 WHERE b.valid AND b.n BETWEEN 1 AND 128 AND b.positions<=8192
), edges AS (
 SELECT a.feature_id AS u,b.feature_id AS v
 FROM a JOIN a b ON a.feature_id<b.feature_id AND a.g && b.g
 WHERE CASE WHEN $5='POLYGON' THEN ST_Relate(a.g,b.g,'F***1****')
 ELSE ST_Equals(ST_StartPoint(a.g),ST_StartPoint(b.g))
 OR ST_Equals(ST_StartPoint(a.g),ST_EndPoint(b.g))
 OR ST_Equals(ST_EndPoint(a.g),ST_StartPoint(b.g))
 OR ST_Equals(ST_EndPoint(a.g),ST_EndPoint(b.g)) END
)
SELECT CASE WHEN (SELECT count(*) FROM a)>0 THEN jsonb_build_object(
 'nodes',(SELECT jsonb_agg(feature_id ORDER BY feature_id) FROM a),
 'edges',coalesce((SELECT jsonb_agg(jsonb_build_array(u,v) ORDER BY u,v) FROM edges),'[]'::jsonb)
) ELSE NULL END
