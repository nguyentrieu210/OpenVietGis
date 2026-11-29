-- Minimal synthetic PostGIS oracle only; not a production/RLS fixture.
CREATE SCHEMA spatial;
CREATE TABLE spatial.reference_features (
 organization_id uuid NOT NULL,project_id uuid NOT NULL,source_id uuid NOT NULL,
 feature_id text NOT NULL,content_revision text NOT NULL,schema_revision text NOT NULL,
 geometry_state text NOT NULL,geometry geometry
);
INSERT INTO spatial.reference_features VALUES
 ('11000000-0000-0000-0000-000000000001','31000000-0000-0000-0000-000000000001','41000000-0000-0000-0000-000000000001',
 'single',repeat('a',64),repeat('b',64),'present',
 ST_GeomFromText('POLYGON((0 0,4 0,4 4,0 4,0 0),(1 1,1 2,2 2,2 1,1 1),(1 1,1 2,2 2,2 1,1 1))',4326)),
 ('11000000-0000-0000-0000-000000000001','31000000-0000-0000-0000-000000000001','41000000-0000-0000-0000-000000000001',
 'bowtie',repeat('a',64),repeat('b',64),'present',ST_GeomFromText('POLYGON((0 0,2 2,0 2,2 0,0 0))',4326)),
 ('11000000-0000-0000-0000-000000000002','31000000-0000-0000-0000-000000000001','41000000-0000-0000-0000-000000000001',
 'single',repeat('a',64),repeat('b',64),'present',ST_GeomFromText('POLYGON((0 0,2 2,0 2,2 0,0 0))',4326));
