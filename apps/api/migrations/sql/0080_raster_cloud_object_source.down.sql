-- revision: 0080_raster_cloud_object_source
-- Refuses while any layer references a cloud object: dropping the reference would leave a
-- layer without its data. Delete those layers first (their cloud originals are kept).
-- FORCE row security would hide rows from the owner, so lift it for the check and restore
-- it at the end; a refusal rolls the whole run back, restoring it.
ALTER TABLE raster.layers NO FORCE ROW LEVEL SECURITY;

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM raster.layers WHERE source_upload_id IS NOT NULL) THEN
        RAISE EXCEPTION 'raster layers still reference cloud objects; delete them before downgrading';
    END IF;
END
$$;

DROP INDEX raster.uq_raster_layer_cloud_object;

ALTER TABLE raster.layers
        DROP CONSTRAINT fk_raster_layer_cloud_object,
        DROP CONSTRAINT ck_raster_layer_payload,
        DROP COLUMN source_upload_id,
        DROP COLUMN source_object_bytes,
        DROP COLUMN source_object_etag;

ALTER TABLE raster.layers ALTER COLUMN cog SET NOT NULL;

ALTER TABLE raster.layers FORCE ROW LEVEL SECURITY;
