-- revision: 0080_raster_cloud_object_source
-- down_revision: 0079_cloud_upload_list_index
-- ADR-010: a raster layer may reference a committed cloud object instead of holding COG bytes.
-- The reference pins the size and ETag verified at completion; the original object is never
-- copied into the database. Each committed upload is published at most once per project.
ALTER TABLE raster.layers ALTER COLUMN cog DROP NOT NULL;

ALTER TABLE raster.layers
        ADD COLUMN source_upload_id uuid,
        ADD COLUMN source_object_bytes bigint,
        ADD COLUMN source_object_etag varchar(1024);

ALTER TABLE raster.layers ADD CONSTRAINT ck_raster_layer_payload CHECK (
        (cog IS NOT NULL AND source_upload_id IS NULL
            AND source_object_bytes IS NULL AND source_object_etag IS NULL)
        OR (cog IS NULL AND source_upload_id IS NOT NULL
            AND source_object_bytes IS NOT NULL AND source_object_etag IS NOT NULL
            AND source_object_bytes > 0 AND length(source_object_etag) >= 1)
    );

-- Same organization and project as the layer; the ledger row is never deleted.
ALTER TABLE raster.layers ADD CONSTRAINT fk_raster_layer_cloud_object
        FOREIGN KEY (organization_id, project_id, source_upload_id)
        REFERENCES transfers.cloud_upload_sessions (organization_id, project_id, id)
        ON DELETE RESTRICT;

CREATE UNIQUE INDEX uq_raster_layer_cloud_object
        ON raster.layers (organization_id, project_id, source_upload_id)
        WHERE source_upload_id IS NOT NULL;
