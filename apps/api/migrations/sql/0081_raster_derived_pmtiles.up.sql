-- revision: 0081_raster_derived_pmtiles
-- down_revision: 0080_raster_cloud_object_source
-- SPEC 103 FR-006: a cloud-backed layer may own one derived WebP PMTiles archive in the private
-- bucket at orgs/{org}/projects/{project}/artifacts/{layer}/v1/tiles.pmtiles. The database keeps
-- only its pin (size and ETag verified at completion), never the bytes: both or neither.
ALTER TABLE raster.layers
        ADD COLUMN derived_pmtiles_bytes bigint,
        ADD COLUMN derived_pmtiles_etag varchar(1024);

ALTER TABLE raster.layers ADD CONSTRAINT ck_raster_layer_derived_pmtiles CHECK (
        (derived_pmtiles_bytes IS NULL AND derived_pmtiles_etag IS NULL)
        OR (source_upload_id IS NOT NULL
            AND derived_pmtiles_bytes IS NOT NULL AND derived_pmtiles_etag IS NOT NULL
            AND derived_pmtiles_bytes > 0
            AND length(derived_pmtiles_etag) >= 1)
    );

-- The runtime had no UPDATE on raster.layers (0024). Pinning needs exactly these columns, still
-- within the scoped_raster row policy; every other column stays insert-only.
GRANT UPDATE (derived_pmtiles_bytes, derived_pmtiles_etag, byte_size, metadata)
    ON raster.layers TO openvietgis_runtime;
