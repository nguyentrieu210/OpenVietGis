# Tasks: SPEC 097 — Photogrammetry deliverables

**Input**: [spec.md](spec.md). Gaps re-checked on 2026-12-17 against OpenVietGis `main` at `a1466a6b`
and OpenViet-Framework `main` at `f54fefb`.

**Tests**: required by SC-001 to SC-004. Each task below names the test it adds.

**Host**: the OpenViet-Framework Flycam desktop, with the sparse root, run folders, boundaries, build
layout and Python-check rule described in [096 tasks.md, "Host after #248"](../096-photo-georef/tasks.md#host-after-248).
The Framework gate described there applies to every `OpenViet-Framework:` task.

**Format**: one line per task: the T id, optional `[P]` (no shared files, can run in parallel) and `[W#]`
(the spec workflow), the FR/SC ids, a description, the exact paths in backticks, then `| check:`.

## Checked state

Present and tested in `crates/ovg-processing/src/photogrammetry/`. Rust Platform CI passed at `42d8cb20`,
and no code has changed since.

- FR-001 to FR-005: `tiled_surface`, `tiled_dtm`, `cog.rs`, `contour_export.rs` and `ortho_mosaic.rs`.
- FR-006 without LAZ: `las14.rs` and the PLY writer.
- FR-007: `product_crs.rs`.
- FR-008: `products::Manifest`.
- FR-009: the read-back inside `products::build` (`verify_cog`, `las14::inspect`).
- SC-001: `float_cog_round_trip_with_overviews`, `rgba_cog_and_refusals`.
- SC-002: `las14_round_trip`.
- SC-003: `cone_is_one_closed_ring_across_bands`.
- SC-004: `occluded_view_is_replaced_and_seam_is_feathered`, `streamed_cog_reads_back`.

Missing:

- `products::build` (`products.rs:199`) has no caller and no end-to-end test. The only test in
  `products.rs` is `regrid_and_coarse_ground_test`.
- The GCP alignment that feeds `Georef::Gcp` was requalified by host code (`photo_workspace.rs`
  `qualify_gcp`). #248 deleted that code, so no host can obtain a `QualifiedAlignment` from a stored
  alignment.
- FR-006 LAZ: `compress()` (laz-rs) lived in the deleted `photo_products.rs`. `ovg-processing` has no
  `laz` dependency.
- FR-010: one job at a time, cancel on close, staging plus rename, no overwrite, no raw paths, and at most
  8 runs (`MAX_RUNS`). All of these were host code and were deleted.
- Workflows 1–3: there is no "Tạo sản phẩm đo đạc" dialog, run list, "Xuất thư mục" or contour layer.
  Framework Flycam writes its own DSM, DTM and ortho GeoTIFFs with rasterio (`tools/flycam/products.py`).
  These are not COGs, and Flycam has no LAS, contours or `products.json`.

Dropped after checking:

- "Publish to Web": the spec marks it as design only and out of scope.
- SC-005 "the desktop jobs are green": the Desktop was removed in #248. The "spec076 has not run" lead is
  explained in 096 tasks.md. The replacement evidence is the checks named below.
- Workflow 3, adding contours "to the project as a vector layer", is re-scoped. Framework 030 FR-008
  forbids Flycam from writing to a managed GIS project. The run keeps `Contours.geojson` (WGS 84, UTM
  runs only), and the user imports it through the GIS import on request (T005).

## Phase 1: Library (OpenVietGis)

- [ ] T001 FR-007 FR-010 Persist and reopen the GCP alignment (after 096 T002). A new `alignment_job.rs` uses `run_store` and does three things. First, `qualify` runs `flight::qualify_saved_model` on the sparse root: UTM only, at least 3 controls and 3 checks. Second, it publishes `photogrammetry-alignments/<id>/{request.json, receipt.json}`, holding the marks, EPSG, vertical datum, policy, `control_network::Report` and `model_sha256`. Third, `reopen(project, id, sparse_root, cancel)` requalifies from `request.json` and refuses another model (`PHOTO_MODEL_MISMATCH`). Port the logic from `git show f4b07bde^:apps/desktop/src-tauri/src/processing/photo_workspace.rs` (`qualify_gcp`). Tests: publish and reopen give the same transform; a changed `model-text` gives `PHOTO_MODEL_MISMATCH`; fewer than 3 checks is refused and no folder is created `crates/ovg-processing/src/photogrammetry/alignment_job.rs` `crates/ovg-processing/src/photogrammetry.rs` | check: `cargo test -p ovg-processing --lib photogrammetry::alignment_job`
- [ ] T002 FR-001 FR-002 FR-003 FR-004 FR-005 FR-008 FR-009 FR-010 SC-001 SC-002 SC-003 SC-004 Add the products job (`products_job.rs`), ported from the deleted `photo_products.rs`. `build` takes the project, the sparse root, an alignment id and a dense input: a cloud in the run dir in COLMAP fused-PLY schema, with its SHA-256, bytes, point count and grid. It stages `photogrammetry-products/<run>/` with a private scratch folder and calls `products::build`. It writes `products.json` and a receipt holding the run id, alignment id, `model_sha256` and cloud SHA-256, then publishes the run. At most 8 completed runs are kept (`PHOTO_RECONSTRUCTION_LIMIT`). Add `delete`, and `copy` into a fresh destination for "Xuất thư mục"; `copy` refuses a non-empty folder and re-checks every SHA-256. Lib test on a synthetic sparse root, COLMAP-schema cloud and two undistorted views: it gets `DSM.tif`, `DTM.tif`, `Contours.shp/.shx/.dbf/.prj/.cpg`, `Contours.geojson`, `Orthomosaic.tif`, `DenseCloud.las` and `DenseCloud.ply`. Each file is listed in `products.json` with a SHA-256 that matches it. A wrong cloud SHA-256 publishes nothing, and a 9th run is refused `crates/ovg-processing/src/photogrammetry/products_job.rs` `crates/ovg-processing/src/photogrammetry.rs` | check: `cargo test -p ovg-processing --lib photogrammetry::products_job`
- [ ] T003 [P] FR-006 SC-002 Write LAZ. Add `laz` (laz-rs, Apache-2.0, the version the deleted Desktop used) to `ovg-processing`. `las14::compress` streams `DenseCloud.las` into `DenseCloud.laz` (PF7, WKT VLR kept). The LAZ is read back by decompressing it and comparing the header counts, the bounds and every point with the LAS. Add `products::Options.laz` with `#[serde(default)]`, so older requests stay valid. `laz` requires `las`, and `products.json` lists the file. Test: `las14_laz_round_trip` `crates/ovg-processing/Cargo.toml` `Cargo.lock` `crates/ovg-processing/src/photogrammetry/las14.rs` `crates/ovg-processing/src/photogrammetry/products.rs` | check: `cargo test -p ovg-processing --lib photogrammetry::las14`; cargo-deny in Rust Platform CI (licence and advisories)

## Phase 2: Flycam desktop (OpenViet-Framework)

- [ ] T004 [W4] FR-007 FR-010 Store the GCP alignment from Flycam, after 096 T003 and T001. When the GCP set is UTM with at least 3 controls and 3 checks, "Căn chỉnh GCP" also calls kernel `qualify` (T001). The step shows the stored alignment id, EPSG and vertical datum, or the refusal in Vietnamese. Fewer checks keep today's similarity result and are labelled "chưa đủ điểm kiểm cho sản phẩm đo đạc". Framework anchor: 030 FR-004, FR-006 `OpenViet-Framework:tools/flycam/src/main.rs` `OpenViet-Framework:tools/flycam/flight.py` `OpenViet-Framework:apps/web/src/flycam/HostedFlycam.tsx` `OpenViet-Framework:apps/web/tests/gis-flycam.test.mjs` | check: `cargo test --manifest-path tools/flycam/Cargo.toml` (a synthetic root with 3 controls and 3 checks stores an alignment; 2 checks are refused without a folder); `node --test apps/web/tests/gis-flycam.test.mjs`
- [ ] T005 [W1] [W2] [W3] FR-001 FR-004 FR-006 FR-008 FR-010 Add "Tạo sản phẩm đo đạc". After "Tạo DEM", the driver writes the dense cloud in the sparse-root frame as a COLMAP-schema binary PLY, with its SHA-256 and grid. Kernel `products` calls the T002 job and streams progress. The dialog takes the DSM GSD (default: the dense GSD), the ortho GSD, the contour interval, and the outputs (DTM, contours, ortho, LAS, LAZ, PLY). The job can be cancelled, and closing the project cancels it. The run list shows files, EPSG, vertical datum, GSD and extent. "Xuất thư mục" opens a folder dialog and needs a fresh folder, and a run can be deleted. `Contours.geojson` carries the note "Nhập vào GIS bằng Nhập dữ liệu". Framework anchor: 030 FR-006, FR-007, FR-008, FR-017 `OpenViet-Framework:tools/flycam/src/main.rs` `OpenViet-Framework:tools/flycam/flight.py` `OpenViet-Framework:tools/flycam/products.py` `OpenViet-Framework:tools/flycam/desktop/main.cjs` `OpenViet-Framework:tools/flycam/desktop/preload.cjs` `OpenViet-Framework:apps/web/src/flycam/desktop.ts` `OpenViet-Framework:apps/web/src/flycam/Products.tsx` `OpenViet-Framework:apps/web/src/flycam/HostedFlycam.tsx` `OpenViet-Framework:apps/web/tests/gis-flycam.test.mjs` `OpenViet-Framework:e2e/flycam.desktop.mjs` | check: `cargo test --manifest-path tools/flycam/Cargo.toml` (a synthetic root and cloud make a products run; a 9th run is refused); `node --test apps/web/tests/gis-flycam.test.mjs` (run-list formatting; LAZ without LAS is refused); on the i7, independent readers check the published run: `$GISBIN/gdalinfo -json` shows `LAYOUT=COG`, the run EPSG and the nodata for `DSM.tif`, `DTM.tif` and `Orthomosaic.tif`; `$GISBIN/pdal info` reads the same point count and SRS from `DenseCloud.las` and `.laz`; `$GISBIN/ogrinfo -al -so` reads `Contours.shp` with `ELEV`; `node scripts/verify-flycam.mjs` where the Python env exists

## Dependencies

T001 needs 096 T002. T002 needs T001. T003 depends on nothing and can run in parallel. T004 needs 096 T003
and T001. T005 needs T002, T003 and T004. SPEC 098 and 099 read the alignment and products runs, and SPEC
100 T002 extends T002.
