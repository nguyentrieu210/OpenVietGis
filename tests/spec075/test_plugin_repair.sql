-- Run only on a disposable PostGIS fixture after preparing plugin_repair(text).
EXECUTE plugin_repair('{"type":"Polygon","coordinates":[[[0,0],[2,2],[0,2],[2,0],[0,0]]]}') \gset
CREATE TEMP TABLE repair_result (result jsonb);
INSERT INTO repair_result VALUES (:'jsonb_build_object'::jsonb);
DO $$
DECLARE r jsonb;
BEGIN
 SELECT result INTO r FROM repair_result;
 IF r->>'was_valid' <> 'false' OR r->>'valid' <> 'true' OR r->>'type' <> 'MULTIPOLYGON'
 OR abs(ST_Area(ST_GeomFromGeoJSON((r->'repaired')::text))-2.0)>1e-10 THEN
 RAISE EXCEPTION 'bow-tie repair oracle failed: %', r;
 END IF;
END $$;
SELECT 'SPEC075_BOWTIE_SQL_PASS';
