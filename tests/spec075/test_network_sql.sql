EXECUTE network_budget('11000000-0000-0000-0000-000000000001','31000000-0000-0000-0000-000000000001','41000000-0000-0000-0000-000000000001',ARRAY[]::text[]) \gset
SELECT :'case'::bigint=5 AS budget_ok \gset
\if :budget_ok
\else
  \quit 1
\endif
EXECUTE network_lines('11000000-0000-0000-0000-000000000001','31000000-0000-0000-0000-000000000001','41000000-0000-0000-0000-000000000001',ARRAY['b']) \gset
SELECT (:'jsonb_build_object'::jsonb->>'feature_id'='b' AND NOT (:'jsonb_build_object'::jsonb ? 'attributes')) AS row_ok \gset
\if :row_ok
\else
  \quit 1
\endif
UPDATE spatial.reference_features SET geometry=ST_GeomFromText('LINESTRING Z (2 0 5,2 3 5)',3857) WHERE feature_id='b';
\unset case
EXECUTE network_budget('11000000-0000-0000-0000-000000000001','31000000-0000-0000-0000-000000000001','41000000-0000-0000-0000-000000000001',ARRAY[]::text[]) \gset
\if :{?case}
  \quit 1
\endif
SELECT 'SPEC075_NETWORK_SQL_PASS';
