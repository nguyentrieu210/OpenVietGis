# SPEC 097 — Photogrammetry deliverables (DSM, DTM, ortho, contours, point cloud)
**Status:** the library was merged in #199, with tests for SC-001 to SC-004. #248 (`f4b07bde`) removed the Desktop job, the panel and the LAZ writer, and `products::build` now has no caller. Open work: [tasks.md](tasks.md). Inventory before work: [inventory.md](inventory.md).
**Goal:** from a qualified dense job, Desktop produces the Metashape-style deliverables as valid,
georeferenced files that open in QGIS, inside bounded memory, and records the metadata the report
(099) needs. Web users of the same project then see them (design below; server work is out of this PR).

## Workflows
1. After "Tạo sản phẩm" (dense job), the surveyor opens **Tạo sản phẩm đo đạc**, picks DSM resolution, ortho
   resolution, contour interval and the outputs, and runs one product job (cancellable, with progress).
2. The job writes into the project (`photogrammetry-products/<run>/`); the run list shows files, CRS,
   vertical datum, GSD and extent. "Xuất thư mục" copies a run to a folder the user picks.
3. Contours are added to the project as a vector layer when the CRS is WGS 84 / UTM.
4. The products are in the job's projected CRS (WGS 84 / UTM or a VN-2000 zone from the GCP alignment);
   the vertical datum string from the alignment is written into every product's metadata.

## Functional requirements
- **FR-001** DSM: out-of-core max-Z rasterisation of the fused cloud (`tiled_surface`, Product::Dsm) at a user
  GSD; default = dense-grid GSD. Output `DSM.tif`.
- **FR-002** Pure-Rust COG writer: tiled (256 px), Deflate, internal 2× overviews down to one tile, IFDs at the
  start, overview data before full resolution, ProjectedCSType = job EPSG, metre units, PixelIsArea, nodata.
  Float32 1-band (NaN nodata) and RGBA (unassociated alpha). Memory ≤ one tile row per level.
- **FR-003** DTM: lower envelope (`tiled_surface`) + progressive morphological filter (`tiled_dtm`) → `DTM.tif`.
- **FR-004** Contours at a user interval on the DTM (or DSM if no DTM), processed in row bands, segments stitched
  into polylines, written as Shapefile (`.shp/.shx/.dbf/.prj/.cpg`, field `ELEV`) in the product CRS, plus
  `Contours.geojson` (WGS 84, one MultiLineString per level, ≤250k vertices) for the project layer.
- **FR-005** Orthomosaic on the DSM: per pixel, every undistorted view that sees the ground point is tested for
  occlusion by marching the DSM toward the camera; the most nadir visible view wins; views within a small
  score band are feather-blended (seamlines follow equal-nadir lines), image borders are feathered, small DSM
  holes are filled. Output tiled RGBA COG `Orthomosaic.tif` with overviews, one tile row in RAM plus a bounded
  image cache; image footprints restrict candidates per tile.
- **FR-006** Point cloud: LAS 1.4 point format 7 (`DenseCloud.las`) with RGB, classification (2 ground within a
  tolerance of the DTM, else 1), OGC WKT CRS VLR, scale 1 mm, offset at the cloud minimum; streamed.
  `DenseCloud.ply` (binary, double XYZ in the product CRS, RGB). LAZ through the desktop `las`/`laz` crates.
- **FR-007** CRS: WGS 84 / UTM (EPSG 32601–32660, 32701–32760) and VN-2000 (3405, 3406, 5896–5899, 9205–9218).
  WKT1 with EPSG authority for LAS and `.prj`. No datum transformation is performed.
- **FR-008** `products.json`: run id, dense id, EPSG, vertical datum, per product GSD, width, height, extent,
  nodata, file name, bytes and SHA-256, point count. Stable, additive schema for 099.
- **FR-009** Every file is read back before the run is published (COG structure, georeferencing, one tile
  decoded; LAS header counts and bounds); any failure discards the staging directory.
- **FR-010** Bounds as in the rest of the photo workspace: one photo job at a time, cancel on project close,
  staging + atomic rename, no overwrite, no raw paths over IPC, at most 8 retained runs per project.

## Success criteria
- **SC-001** Unit tests write and read back Float32 and RGBA COGs: geotransform, EPSG, overview count and order,
  tile bytes, nodata.
- **SC-002** LAS 1.4 test: header size, version, point format, counts, scale/offset, bounds, WKT VLR, RGB/class.
- **SC-003** Contour test: segments stitched into one closed ring for a cone; `.shp/.shx/.dbf` sizes agree.
- **SC-004** Ortho test: a block occludes one camera; the occluded ground pixel takes the other camera; blend
  weights are continuous across the seam.
- **SC-005** Focused CI (`targeted-development.yml`) and the desktop jobs are green.

## Publish to Web (design; not in this PR)
No Desktop→server upload path exists (no HTTP client in Tauri, CSP `connect-src 'self' ipc:`; the managed
sidecar sends ≤64 KiB JSON feature ops). Server routes that accept files require a browser session + CSRF or
an `ovgsvc` service credential, and point clouds have no server table or Web viewer. Smallest safe path:
1. Server: desktop-scoped routes beside `identity/desktop.rs` commit, authenticated by the `ovg_ma_` token,
   project scope via `ProjectRead::begin_mobile_offline_edit` (UnrestrictedEdit), own body limit:
   `POST …/managed/rasters` → existing `raster_compute::store` (≤64 MiB, ≤20 M px, re-encoded COG + PNG pyramid);
   `POST …/managed/imports` → existing upload/inspect/confirm for contours (GeoJSON WGS 84 / GeoPackage).
2. Point clouds: migration 0081 `raster.point_clouds` with forced RLS like 0024, bytes on the
   artifact filesystem store with Range reads, `GET/POST/DELETE …/pointclouds`, COPC conversion on upload, and
   `remote-copc.ts` allowed to read same-origin URLs with credentials.
3. Desktop: a `Route` variant + binary send in the managed sidecar; the UI publishes a run, downsampling rasters
   to the server limits. Estimated 600–900 lines across server, sidecar and frontend.

## Out of scope
COPC writing, GPU paths, mesh/texture (098), PDF report (099), GCP/geoid/bundle adjustment (096), datum
transformation between WGS 84 and VN-2000, global radiometric equalisation, the server work above.
