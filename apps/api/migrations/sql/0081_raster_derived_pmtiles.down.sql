-- revision: 0081_raster_derived_pmtiles
-- Refuses while any layer pins a derived archive: dropping the pin would leave its object in
-- the bucket without a reference. Delete those layers first (the API deletes their archives).
-- FORCE row security would hide rows from the owner, so lift it for the check and restore it.
ALTER TABLE raster.layers NO FORCE ROW LEVEL SECURITY;

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM raster.layers WHERE derived_pmtiles_etag IS NOT NULL) THEN
        RAISE EXCEPTION 'raster layers still pin derived archives; delete them before downgrading';
    END IF;
END
$$;

REVOKE UPDATE (derived_pmtiles_bytes, derived_pmtiles_etag, byte_size, metadata)
    ON raster.layers FROM openvietgis_runtime;

ALTER TABLE raster.layers
        DROP CONSTRAINT ck_raster_layer_derived_pmtiles,
        DROP COLUMN derived_pmtiles_bytes,
        DROP COLUMN derived_pmtiles_etag;

ALTER TABLE raster.layers FORCE ROW LEVEL SECURITY;
