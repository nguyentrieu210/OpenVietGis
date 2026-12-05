# 097 inventory — photogrammetry deliverables, before this branch (origin/main 275483d3f)

Grades: **A** works from the UI · **B** library + IPC, no UI · **C** library only · **D** missing.
Path traced: `PhotoPipeline.tsx` → `platform/desktop.ts` → `processing/photo_workspace.rs` → `ovg_processing::photogrammetry` → files.

| Capability | Grade | Evidence (code, not docs) |
|---|---|---|
| Dense cloud (fused PLY) + DSM raw at the dense grid | A (Linux + CUDA only) | `desktop_photo_dense` → `flight::reconstruct_dense` → `photogrammetry-dense/<id>/{worker/dense/fused.ply,dem.raw,product.json}`. Windows/macOS return `PHOTO_DENSE_UNSUPPORTED_PLATFORM`. |
| DSM GeoTIFF | A, not COG | `desktop_photo_export_products` → `geotiff::elevation`: one uncompressed strip, no tiles or overviews, whole raster in RAM, ≤16 M px, only the dense-job resolution. |
| DSM at a user resolution, out of core | C | `tiled_surface::build(Product::Dsm)` is not called by any IPC. |
| DTM (ground classification) | A, candidate | `flight::verified_cloud_dtm` (PMF on the lower envelope), whole grid in RAM, single-strip TIFF. Out-of-core `tiled_dtm.rs`: C. |
| Contours | C | `contours::extract` returns loose segments; no stitching, no file writer, no project layer. |
| Orthomosaic preview on the map | A | dense job renders `pipeline::run_controlled` tiles → `desktop_photo_xyz`. One best view per pixel by optical axis, no occlusion test, no blending. |
| Orthomosaic file | C | `mosaic_export::assemble_rgba` (in RAM, ≤128 MiB); `windows_cog.rs`/`export_worker.rs` need an external GDAL pack. |
| Occlusion handling | D | `ortho.rs`: "No occlusion handling or seam optimization yet". |
| Seamlines / blending | C | `seam.rs`, `seam_graph.rs`, `multiband.rs`: two-image kernels, unused by the dense route. |
| COG writer (pure Rust) | D | only GDAL-based (`windows_cog.rs`, `export_worker::cog`). |
| LAS | C | `las_export::write_fused`: LAS 1.2 PF2, UTM only, GeoKey VLR, no classification, no caller. |
| LAS 1.4 + WKT, classification | D | — |
| LAZ | D | desktop already links `las 0.9.5` + `laz 0.9.2` (Apache-2.0) for reading only. |
| PLY export | B | fused PLY in local frame, read by `desktop_photo_cloud_preview`; never exported. |
| Output CRS VN-2000 | D | `flight::qualify_model` and `tiled_dtm` accept only WGS 84 UTM (326xx/327xx). |
| Vertical datum in metadata | A (sidecar only) | `metadata.json` carries the user string; not in the GeoTIFF or LAS. |
| Product metadata for the report (GSD, extent) | C | `DenseReceipt` has the grid only. |
| Publish to Web | D | no Desktop→server upload path: the Tauri app has no HTTP client and CSP `connect-src 'self' ipc:`; managed sidecar sends JSON feature ops only. |
| 3D terrain view / 3D Tiles | A | `desktop_photo_terrain_scene`, `tileset::terrain_leaf`. |

## After this branch (`feat/097-photo-products`)

A\* = wired from the UI (**Tạo sản phẩm đo đạc**) and covered by unit tests and CI compile; not yet run on a real
flight here (the dense job needs Linux + CUDA).

| Capability | Before → after | Where |
|---|---|---|
| DSM COG at a user GSD, out of core | A not COG / C → A\* | `products::build` → `tiled_surface` → `cog::write` (`DSM.tif`) |
| DTM COG, out of core | A candidate / C → A\* | lower envelope + `tiled_dtm` (PMF) → `DTM.tif` |
| Contours: Shapefile + project layer | C → A\* | `contour_export` (`Contours.shp/.shx/.dbf/.prj/.cpg`), `Contours.geojson` → `desktop_photo_add_contours` |
| Orthomosaic COG with occlusion, seams, overviews | C / D → A\* | `ortho_mosaic::build` → `Orthomosaic.tif` |
| Pure-Rust COG writer | D → A\* | `cog.rs` (Deflate tiles, overviews, GeoKeys, GDAL metadata/nodata) |
| LAS 1.4 + WKT + RGB + ground class | D → A\* | `las14.rs` (`DenseCloud.las`), read by las-rs in a desktop test |
| LAZ | D → A\* | `photo_products::compress` (laz-rs), read back against the LAS |
| PLY in the product CRS | B → A\* | `DenseCloud.ply` |
| VN-2000 output | D → C | writers, WKT and `tiled_dtm` accept VN-2000; alignment is still UTM-only (096) |
| Vertical datum in metadata | A sidecar → A\* | `VERTICAL_DATUM` in COG metadata, PLY comment, `products.json` |
| Report metadata (GSD, extent, size, SHA-256) | C → A\* | `products.json` / `run.json` |
| Publish to Web | D → D (design in spec) | spec "Publish to Web" |
