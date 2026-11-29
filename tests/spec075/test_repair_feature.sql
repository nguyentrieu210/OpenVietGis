-- Prepare repair_feature(uuid,uuid,uuid,text,text,text) from exact storage SQL first.
EXECUTE repair_feature('11000000-0000-0000-0000-000000000001','31000000-0000-0000-0000-000000000001','41000000-0000-0000-0000-000000000001','single',repeat('a',64),repeat('b',64)) \gset
CREATE TEMP TABLE repair_review_oracle(result jsonb);
INSERT INTO repair_review_oracle VALUES (:'jsonb_build_object'::jsonb);
DO $$
DECLARE r jsonb;
BEGIN
 SELECT result INTO r FROM repair_review_oracle;
 IF r->>'type'<>'POLYGON' OR r->>'valid'<>'true' OR
    abs(ST_Area(ST_GeomFromGeoJSON((r->'repaired')::text))-15)>1e-10 THEN
    RAISE EXCEPTION 'single polygon repair oracle failed: %',r;
 END IF;
END $$;
EXECUTE repair_feature('11000000-0000-0000-0000-000000000001','31000000-0000-0000-0000-000000000001','41000000-0000-0000-0000-000000000001','bowtie',repeat('a',64),repeat('b',64)) \gset
SELECT (:'jsonb_build_object'::jsonb->>'type'='MULTIPOLYGON') AS multipart_ok \gset
\if :multipart_ok
\else
  \quit 1
\endif
-- A stale pin must not select a row. Use a PL/pgSQL cursor over the prepared
-- statement by executing it dynamically, and verify no preview side effects.
DO $$
DECLARE r jsonb; n integer;
BEGIN
 EXECUTE format('EXECUTE repair_feature(%L,%L,%L,%L,%L,%L)',
  '11000000-0000-0000-0000-000000000001','31000000-0000-0000-0000-000000000001',
  '41000000-0000-0000-0000-000000000001','single',repeat('c',64),repeat('b',64)) INTO r;
 IF r IS NOT NULL THEN RAISE EXCEPTION 'stale pin selected'; END IF;
 SELECT count(*) INTO n FROM spatial.reference_features WHERE NOT ST_IsValid(geometry);
 IF n<>3 THEN RAISE EXCEPTION 'preview changed original'; END IF;
END $$;
SELECT 'SPEC075_REPAIR_FEATURE_SQL_PASS';
