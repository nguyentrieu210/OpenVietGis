-- revision: 0050_native_vn2000_processing
-- down_revision: 0049_relation_constraints
-- Converted from versions/0050_native_vn2000_processing.py upgrade(). UNVERIFIED.
-- The Python helpers rewrite live catalog definitions with a regex; here they are
-- session-local PL/pgSQL functions (pg_temp) dropped again before the end.
CREATE FUNCTION pg_temp.ovg_vn2000_constraint(p_table text, p_name text, p_before int[], p_after int[])
RETURNS void LANGUAGE plpgsql AS $$
DECLARE
  def text;
  updated text;
  pattern text;
  replacement text;
BEGIN
  SELECT pg_get_constraintdef(oid) INTO STRICT def FROM pg_constraint
   WHERE conrelid = p_table::regclass AND conname = p_name;
  pattern := 'ARRAY\[\s*'
    || (SELECT string_agg(c::text, '\s*,\s*' ORDER BY n) FROM unnest(p_before) WITH ORDINALITY AS t(c, n))
    || '\s*\]';
  replacement := 'ARRAY['
    || (SELECT string_agg(c::text, ', ' ORDER BY n) FROM unnest(p_after) WITH ORDINALITY AS t(c, n))
    || ']';
  updated := regexp_replace(def, pattern, replacement, 'g');
  IF updated = def THEN
    RAISE EXCEPTION 'Unexpected CRS constraint: %', p_name;
  END IF;
  EXECUTE format('ALTER TABLE %s DROP CONSTRAINT %I', p_table, p_name);
  EXECUTE format('ALTER TABLE %s ADD CONSTRAINT %I %s', p_table, p_name, updated);
END
$$;

CREATE FUNCTION pg_temp.ovg_vn2000_extent(p_before int[], p_after int[])
RETURNS void LANGUAGE plpgsql AS $$
DECLARE
  def text;
  pattern text;
  replacement text;
  n integer;
BEGIN
  def := pg_get_functiondef('spatial.valid_extent(jsonb,integer)'::regprocedure);
  pattern := 'native_code\s+IN\s*\(\s*'
    || (SELECT string_agg(c::text, '\s*,\s*' ORDER BY k) FROM unnest(p_before) WITH ORDINALITY AS t(c, k))
    || '\s*\)';
  replacement := 'native_code IN ('
    || (SELECT string_agg(c::text, ', ' ORDER BY k) FROM unnest(p_after) WITH ORDINALITY AS t(c, k))
    || ')';
  SELECT count(*) INTO n FROM regexp_matches(def, pattern, 'gi');
  IF n <> 1 THEN
    RAISE EXCEPTION 'Unexpected spatial.valid_extent definition';
  END IF;
  EXECUTE regexp_replace(def, pattern, replacement, 'gi');
END
$$;

SELECT pg_temp.ovg_vn2000_extent(
  ARRAY[4326,3857,4756,5899],
  ARRAY[4326,3857,4756,5899,3405,3406,5896,5897,5898,9205,9206,9207,9208,9209,9210,9211,9212,9213,9214,9215,9216,9217,9218]);
SELECT pg_temp.ovg_vn2000_constraint('spatial.data_sources', 'ck_source_crs',
  ARRAY[4326,3857,4756,5899,3405,3406],
  ARRAY[4326,3857,4756,5899,3405,3406,5896,5897,5898,9205,9206,9207,9208,9209,9210,9211,9212,9213,9214,9215,9216,9217,9218]);
SELECT pg_temp.ovg_vn2000_constraint('spatial.data_sources', 'ck_stored_crs',
  ARRAY[4326,3857,4756,5899,3405,3406],
  ARRAY[4326,3857,4756,5899,3405,3406,5896,5897,5898,9205,9206,9207,9208,9209,9210,9211,9212,9213,9214,9215,9216,9217,9218]);
SELECT pg_temp.ovg_vn2000_constraint('spatial.data_sources', 'ck_source_ready_metadata',
  ARRAY[4326,3857,4756,5899],
  ARRAY[4326,3857,4756,5899,3405,3406,5896,5897,5898,9205,9206,9207,9208,9209,9210,9211,9212,9213,9214,9215,9216,9217,9218]);
SELECT pg_temp.ovg_vn2000_constraint('processing.jobs', 'ck_processing_crs',
  ARRAY[4326,3857,4756,5899],
  ARRAY[4326,3857,4756,5899,3405,3406,5896,5897,5898,9205,9206,9207,9208,9209,9210,9211,9212,9213,9214,9215,9216,9217,9218]);

ALTER TABLE spatial.data_sources ADD CONSTRAINT ck_native_vn2000_processing_only
        CHECK (validation_state<>'ready' OR (COALESCE(source_crs NOT IN (3405, 3406, 5896, 5897, 5898, 9205, 9206, 9207, 9208, 9209, 9210, 9211, 9212, 9213, 9214, 9215, 9216, 9217, 9218),false)
        AND COALESCE(stored_crs NOT IN (3405, 3406, 5896, 5897, 5898, 9205, 9206, 9207, 9208, 9209, 9210, 9211, 9212, 9213, 9214, 9215, 9216, 9217, 9218),false))
        OR (kind='derived_processing' AND source_crs=stored_crs));

DROP FUNCTION pg_temp.ovg_vn2000_constraint(text, text, int[], int[]);
DROP FUNCTION pg_temp.ovg_vn2000_extent(int[], int[]);
