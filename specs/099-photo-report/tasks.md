# Tasks: SPEC 099 — Photogrammetry processing report

**Input**: [spec.md](spec.md). Gaps were re-checked on 2026-12-17 against OpenVietGis `main` at `a1466a6b`
and OpenViet-Framework `main` at `f54fefb`.

**Tests**: SC-001 to SC-004 are met by library tests. Each task below names the test it adds.

**Host**: the OpenViet-Framework Flycam desktop. For the sparse root, run folders, boundaries, build
layout, Python-check rule and Framework gate, see [096 tasks.md, "Host after #248"](../096-photo-georef/tasks.md#host-after-248).

**Format**: one line per task. A line holds the T id, optional `[P]` (no shared files, can run in parallel)
and `[W#]` (the spec workflow), the FR/SC ids, a description, the exact paths in backticks, then `| check:`.

## Checked state

Present and tested in `crates/ovg-processing/src/photogrammetry/`. Rust Platform CI passed at `42d8cb20`,
and no code has changed since.

| Requirement | Present in | Tests |
| --- | --- | --- |
| FR-001 to FR-008 | `report_model.rs` (`calibration`, `sparse`, `dense_products`, `apply_georef`, `crs_name`) | `reads_distorted_calibration_in_colmap_order`, `tie_points_and_overlap_from_points_text`, `aligned_model_gives_height_gsd_and_area`, `rmse_keeps_missing_axes_absent`, `exif_prior_is_projected_into_the_same_utm_zone`, `absent_sections_serialize_as_null` (SC-001, SC-002) |
| FR-010, FR-011 | `report_pdf.rs` | `vietnamese_text_extracts_from_the_pdf_bytes` (SC-003), `stages_that_did_not_run_say_so_without_numbers` (SC-002), plus the A4 MediaBox, size limit and TOC page asserts at `report_pdf.rs:1651–1690` (SC-004) |

Missing:

- **FR-012.** The job is gone. `desktop_photo_report` (`photo_report.rs`) was deleted, and with it the cancellable job, the model-hash and receipt checks, and the no-overwrite save. Outside tests, nothing calls `ReportModel::new` or `report_pdf::render`.
- **FR-009.** The rule that the selected products must belong to the selected alignment was host code, deleted together with its test `a_product_joins_only_its_own_georeference`.
- **FR-013 and workflows 1–3.** `PhotoProcessingReport.tsx` and `PhotoAccuracyReport.tsx` were deleted, so there is no preview, no PDF export and no JSON download. Framework `SurveyReport.tsx` only downloads `khao-sat.json` with the control and check RMSE. Flycam `report.json` is its own run log.

Dropped after checking:

- **SC-005**, "the Desktop jobs are green": the Desktop was removed in #248. 096 tasks.md explains the spec076 lead. The checks below replace it.

## Phase 1: Library (OpenVietGis)

- [x] T001 FR-002 FR-003 FR-004 FR-005 FR-006 FR-007 FR-008 FR-009 FR-010 FR-012 SC-002 Add the report job `report_job.rs`, ported from the deleted `photo_report.rs`. `build(project, sparse_root, sparse_id, input_sha256, alignment_id?, products_run?, model_id?, cancel)` returns the `ReportModel`. It reopens the sparse root by its digest and reads the calibration from `sparse/0/cameras.bin` and the tie points from `model-text/points3D.txt`. The control section and the parameters come from the alignment run (097 T001). The product rows and the DSM/ortho thumbnails come from the products run (097 T002), which must record the same alignment and model (FR-009, `PHOTO_MODEL_MISMATCH`). The mesh section comes from `photogrammetry-models/<id>/` through `model3d::open`. Cancel is checked between sections. `pdf` renders through `report_pdf::render`, and any other failure gives `PHOTO_REPORT_FAILED`. Tests: restore `a_product_joins_only_its_own_georeference`; a sparse-only job report has "Chưa chạy" sections and no numbers (SC-002 through the job); a products run of another alignment is refused `crates/ovg-processing/src/photogrammetry/report_job.rs` `crates/ovg-processing/src/photogrammetry.rs` | check: `cargo test -p ovg-processing --lib photogrammetry::report_job`

## Phase 2: Flycam desktop (OpenViet-Framework)

- [ ] T002 [W1] [W2] [W3] FR-012 FR-013 Add "Báo cáo xử lý" to the Flycam desktop. The user picks an alignment, a products run and a model; each is optional. Kernel `report` returns the ReportModel JSON. The panel renders an HTML preview of it, with sections in Metashape order and "Chưa chạy"/"Chưa ghi nhận" where values are missing. "Xuất báo cáo xử lý (PDF)" opens an Electron save dialog and refuses an existing file. "Tải ReportModel JSON" downloads the exact model behind the preview. The step sits next to the existing survey report. Framework anchor: 030 FR-007, FR-017 `OpenViet-Framework:tools/flycam/src/main.rs` `OpenViet-Framework:tools/flycam/flight.py` `OpenViet-Framework:tools/flycam/desktop/main.cjs` `OpenViet-Framework:tools/flycam/desktop/preload.cjs` `OpenViet-Framework:apps/web/src/flycam/desktop.ts` `OpenViet-Framework:apps/web/src/flycam/ProcessingReport.tsx` `OpenViet-Framework:apps/web/src/flycam/Results.tsx` `OpenViet-Framework:apps/web/tests/gis-flycam.test.mjs` `OpenViet-Framework:e2e/flycam.desktop.mjs` | check: `cargo test --manifest-path tools/flycam/Cargo.toml` (`report` on a synthetic root returns schema `openvietgis.photo.report.v1`; the PDF starts with `%PDF` and has an A4 MediaBox); `node --test apps/web/tests/gis-flycam.test.mjs` (null sections preview as "Chưa chạy", never 0; the JSON download equals the kernel bytes); `node scripts/verify-flycam.mjs` where the Python env exists

## Dependencies

| Task | Depends on |
| --- | --- |
| T001 | 097 T001, 097 T002 (formats of the alignment and products runs) |
| T002 | T001, 096 T003 |

SPEC 100 T001 extends T001 with the optimized-run source.
