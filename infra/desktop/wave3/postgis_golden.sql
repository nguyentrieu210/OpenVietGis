-- Independent PostGIS/GEOS oracle. No project tables or external data.
WITH fixture AS (
 SELECT ST_GeomFromText('POLYGON((0 0,4 0,4 4,0 4,0 0),(1 1,1 3,3 3,3 1,1 1))',4326) AS a,
 ST_GeomFromText('POLYGON((2 -1,5 -1,5 2,2 2,2 -1))',4326) AS b,
 ST_GeomFromText('LINESTRING(-1 2,5 2)',4326) AS l,
 ST_SetSRID(ST_MakePoint(106,11),4326) AS p
)
SELECT json_build_object(
 'oracle',PostGIS_Full_Version(),
 'a',ST_AsGeoJSON(a,15)::json,'b',ST_AsGeoJSON(b,15)::json,
 'line',ST_AsGeoJSON(l,15)::json,'point',ST_AsGeoJSON(p,15)::json,
 'union',ST_AsGeoJSON(ST_Union(a,b),15)::json,
 'dissolve',ST_AsGeoJSON(ST_UnaryUnion(ST_Collect(a,b)),15)::json,
 'intersect',ST_AsGeoJSON(ST_Intersection(a,b),15)::json,
 'clip',ST_AsGeoJSON(ST_Intersection(l,a),15)::json,
 'join',json_build_array(ST_Intersects(a,b),ST_Intersects(a,ST_SetSRID(ST_MakePoint(2,2),4326)),ST_Intersects(a,ST_SetSRID(ST_MakePoint(1,2),4326))),
 'buffer_area_3857',ST_Area(ST_Buffer(ST_Transform(p,3857),100,'quad_segs=32'))
) FROM fixture;
