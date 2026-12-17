# Tasks: SPEC 100 — Use the "Tối ưu camera" result downstream

**Input**: [spec.md](spec.md) and [plan.md](plan.md). Gaps were re-checked on 2026-12-17 against OpenVietGis `main` at `a1466a6b` and OpenViet-Framework `main` at `f54fefb`.

**Tests**: SC-001 to SC-004 are required. SC-001 and SC-004 already pass in the library. SC-002 and SC-003 have no test since #248.

**Host**: the OpenViet-Framework Flycam desktop. See [096 tasks.md, "Host after #248"](../096-photo-georef/tasks.md#host-after-248) for the sparse root, the run folders, boundaries, build layout, the Python-check rule and the Framework gate.

**Format**: one line per task, with these parts in order:

- the T id;
- optional `[P]` (no shared files, can run in parallel) and `[W#]` (the spec workflow);
- the FR/SC ids;
- a description;
- the exact paths in backticks;
- `| check:`.

## Checked state

Present and tested in `crates/ovg-processing/src/photogrammetry/`. Rust Platform CI passed at `42d8cb20`. No code has changed since.

- FR-003 to FR-008 (library half): `ReportModel::apply_georef` and `georef::Report.camera_prior_z`.
  - SC-001: `georef_run_fills_control_crs_calibration_and_priors`.
  - FR-007 Z rule: `georef_run_without_checks_or_prior_heights_records_neither`.
- FR-011 (library half): ENU to product CRS point by point.
  - `frame_cloud::to_product_crs` (SC-004): `every_point_matches_from_local_to_a_millimetre`, `orthometric_heights_use_the_geoid_grid` and `points_beyond_the_float_range_are_refused`.
  - `ortho::Ground`: `enu_camera_renders_and_bounds_through_the_ground_map`.
  - `colmap_bin.rs`: `writes_the_colmap_binary_layout` and `refuses_distortion_and_inconsistent_models`.
- FR-012 fields: `products::Georef::Optimized` and `OptimizedSource` (`products.rs:60–133`).

Missing. Every integration step of this spec lived in host code that #248 deleted: `photo_report.rs`, `photo_georef.rs`, `photo_workspace.rs`, `photo_products.rs`, `georef-source.ts`, `PhotoPipeline.tsx` and `PhotoProcessingReport.tsx`. The refusal codes below no longer appear anywhere in `crates/` or `apps/`:

- FR-001, FR-002, SC-002 and SC-003: the report's `optimized_id` source, its receipt and digest checks, and `PHOTO_REPORT_SOURCE_CONFLICT` / `PHOTO_MODEL_MISMATCH`.
- FR-010 to FR-012: dense and products from a run. That covers `PHOTO_DENSE_SOURCE_CONFLICT`, `PHOTO_OPTIMIZED_DISTORTION_UNSUPPORTED`, `PHOTO_DENSE_REQUIRES_UTM` and `GEOREF_GEOID_MISSING`, plus the camera-digest check.
- FR-009 and FR-013: the UI.

Dropped or moved after checking:

- FR-011 "textured 3D models still require a GCP alignment": moved to 098 T001, which owns the model job.
- `flight::reconstruct_dense_optimized` has no caller. It is the Linux CUDA COLMAP path. The Flycam host densifies with its own engine on the run's cameras (T003), and FR-010 does not name an engine. The function stays for a future CUDA host, so no task is added for it.
- SC-005 "Desktop jobs green": the Desktop was removed. See 096 tasks.md for the spec076 lead.

## Phase 1: Library (OpenVietGis)

- [ ] T001 FR-001 FR-002 FR-003 FR-004 FR-005 FR-006 FR-007 FR-008 SC-002 SC-003 The report job takes an `optimized_id` (after 099 T001 and 096 T002). A report states exactly one georeference. If both `optimized_id` and `alignment_id` are given, it fails with `PHOTO_REPORT_SOURCE_CONFLICT`. The run must pass `georef_job::completed`, with its job id equal to the folder and the same sparse id and `model_sha256`; otherwise `PHOTO_MODEL_MISMATCH`. The sections come from `request.json`, `report.json` and `georef.json` through `apply_georef`, with the geoid loaded by SHA-256 (`GEOREF_GEOID_MISSING`). A products run joins only if it records the same run and the same `georef.json` SHA-256. The title page and calibration caption name the run. Tests: each refusal returns before any byte is written (SC-002). The 099 tests and `georef_run_fills_control_crs_calibration_and_priors` pass unchanged (SC-003) `crates/ovg-processing/src/photogrammetry/report_job.rs` | check: `cargo test -p ovg-processing --lib photogrammetry::report_job` and `cargo test -p ovg-processing --lib photogrammetry::report_model`
- [ ] T002 FR-010 FR-011 FR-012 SC-004 Products from a run (after 097 T002 and 096 T002). `products_job::build` takes exactly one of `alignment_id` or `optimized_id`, else `PHOTO_DENSE_SOURCE_CONFLICT`. A run needs the dense input to record three things: the run id, the `georef.json` SHA-256, and the SHA-256 of the `cameras.txt` and `images.txt` it was densified with. A mismatch gives `PHOTO_MODEL_MISMATCH`. The run must keep PINHOLE cameras (`PHOTO_OPTIMIZED_DISTORTION_UNSUPPORTED`) and use a UTM output CRS (`PHOTO_DENSE_REQUIRES_UTM`), as the spec states. The geoid is loaded by its SHA-256 (`GEOREF_GEOID_MISSING`). The ENU cloud is converted with `frame_cloud::to_product_crs` into the private scratch, and `products::build` then runs with `Georef::Optimized`. `products.json` records `optimized`, the EPSG and the vertical datum with height kind and geoid SHA-256. Tests on a synthetic ENU cloud and run: DSM cell heights match `Frame::from_local` within 1 mm (SC-004 through the job). Each refusal happens before any folder is created `crates/ovg-processing/src/photogrammetry/products_job.rs` | check: `cargo test -p ovg-processing --lib photogrammetry::products_job`

## Phase 2: Flycam desktop (OpenViet-Framework)

- [ ] T003 [W2] FR-010 FR-013 Dense and products from a run (after T002, 096 T007 and 097 T005). "Tạo DEM" offers the stored GCP alignment and every "Tối ưu camera" run of the current sparse root, each labelled with its output EPSG and height kind. With a run, the driver densifies the undistorted images with the run's PINHOLE cameras from `model-text`. It writes the ENU cloud plus the dense receipt fields that T002 checks, and sends `optimizedId` without an alignment. The product list and each run show their georeference: the run id or "Căn chỉnh GCP", the EPSG, and the height kind with a geoid SHA-256 prefix. Every slice-2 code has a Vietnamese explanation. Framework anchor: 030 FR-006, FR-017 `OpenViet-Framework:tools/flycam/flight.py` `OpenViet-Framework:tools/flycam/products.py` `OpenViet-Framework:tools/flycam/src/main.rs` `OpenViet-Framework:apps/web/src/flycam/desktop.ts` `OpenViet-Framework:apps/web/src/flycam/Products.tsx` `OpenViet-Framework:apps/web/src/flycam/Optimize.tsx` `OpenViet-Framework:apps/web/tests/gis-flycam.test.mjs` | check: `cargo test --manifest-path tools/flycam/Cargo.toml` (a synthetic run gives `products.json` with `optimized.id` equal to the run; a run with a free k1 is refused); `node --test apps/web/tests/gis-flycam.test.mjs` (source labels and the Vietnamese text for each code); `node scripts/verify-flycam.mjs` where the Python env exists
- [ ] T004 [W1] FR-009 Report source (after T001 and 099 T002). The report panel lists the "Kết quả tối ưu camera" runs of the current sparse root. Choosing one sends `optimizedId` and no alignment. A products run is offered only when it was made from the chosen source. Framework anchor: 030 FR-007 `OpenViet-Framework:apps/web/src/flycam/ProcessingReport.tsx` `OpenViet-Framework:apps/web/src/flycam/desktop.ts` `OpenViet-Framework:apps/web/tests/gis-flycam.test.mjs` | check: `node --test apps/web/tests/gis-flycam.test.mjs` (choosing a run clears the alignment; products of another source are hidden)

## Dependencies

| Task | Needs |
| --- | --- |
| T001 | 099 T001, 096 T002 |
| T002 | 097 T002, 096 T002 |
| T003 | T002, 096 T007, 097 T005 |
| T004 | T001, 099 T002 |
