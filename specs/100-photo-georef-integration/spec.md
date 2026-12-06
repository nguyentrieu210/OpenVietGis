# SPEC 100 — Photogrammetry: use the "Tối ưu camera" result downstream (Desktop)
**Parent roadmap:** R008 Processing & Jobs, R009 Cartography & Output. Links SPEC 096 (georeferencing) to SPEC 097 (products) and SPEC 099 (report).
**Status:** Slice 1 (report) in progress on `feat/100-photo-georef-integration`. Slice 2 (products) is specified here and not started.

## Problem
SPEC 096 writes an optimized model per run under `photogrammetry-optimized/<run>/`: COLMAP text in a local east/north/up (ENU) frame, `report.json` (`georef::Report`), `georef.json` (frame, output CRS, height kind, geoid SHA-256) and `request.json`. Nothing downstream reads it yet:
- The processing report (SPEC 099) still shows the similarity GCP alignment, and leaves control residuals, bundle RMSE, the geoid and the adjusted calibration as "Chưa ghi nhận" (its sibling-ownership table assigns them to 096).
- Products (SPEC 097) use the dense cloud of the original sparse model plus the similarity alignment, so the survey-grade adjustment never reaches the DSM, DTM, ortho or LAS.

## Workflows
1. **Report from an optimized run (slice 1).** In "Báo cáo xử lý" the user picks "Kết quả tối ưu camera" for the current sparse model. The preview, the PDF and the JSON then take control and check accuracy, CRS, geoid and calibration from that run.
2. **Products from an optimized run (slice 2).** The dense job runs on the optimized cameras. Products convert every point from the run's ENU frame to the output CRS (VN-2000 zone or WGS 84 / UTM, ellipsoidal or orthometric through the recorded geoid grid).

## Functional requirements — slice 1: report
- **FR-001** `desktop_photo_report` takes an optional `optimized_id`; the model records it as `optimized_id`, and the PDF title page and calibration caption name the run. It is exclusive with `alignment_id` and `product_id` (`PHOTO_REPORT_SOURCE_CONFLICT`), because one report states one georeference.
- **FR-002** The run must be a completed run of the selected sparse model: `receipt.json` job id equals the folder name, its `sparse_id` and `model_sha256` match the sparse receipt, otherwise `PHOTO_MODEL_MISMATCH`. Reads are size-capped and do not follow links, like the other photo receipts.
- **FR-003** Control section from `georef::Report`:
  - marks from `request.json`, with σ the larger of σXY and σZ. Targets are converted to the output CRS and height kind, the same as the CRS section, using the run's geoid grid when the height kinds differ;
  - control and check residuals (estimated minus surveyed) and their RMSE X/Y/Z/XY/3D, plus the check count, XY RMSE, Z RMSE and maximum 3D error;
  - "rejected controls": control GCPs the optimizer could not estimate.
- **FR-004** CRS section: the output EPSG and name, height kind ("Cao ellipsoid" or "Cao thủy chuẩn (lưới geoid)"), and the geoid SHA-256 when one was used.
- **FR-005** Tie points: `bundle_rmse_px` is the run's reprojection RMSE.
- **FR-006** Camera calibration: the adjusted intrinsics per camera group (fx, fy, cx, cy, k1–k3, p1–p2), replacing the COLMAP seed values. σ stays empty: the run records no covariance.
- **FR-007** Camera locations: when priors were used, the RMSE of adjusted minus prior camera centres (east/north/up), labelled with the prior source.
  - Z is computed only over cameras whose prior constrained the height. `georef::Report.camera_prior_z` counts them, and a prior without a usable height no longer adds a 0 to the Z RMSE.
  - The 3D total is shown only when every compared camera had a height prior.
  - The run records no per-camera list, so the report says so instead of drawing an empty figure.
- **FR-008** Processing parameters: prior source, free intrinsics, tie σ, iterations and the GCP and output CRS, as recorded in `request.json`.
- **FR-009** UI: the report panel lists the optimized runs of the current sparse model; choosing one sends `optimizedId` and no alignment or product.

## Functional requirements — slice 2: products (not started)
- **FR-010** A dense job can take an optimized run instead of a GCP alignment. It undistorts the images with the optimized intrinsics and poses, writes the cloud in the run's ENU frame, and records the run id and the `georef.json` SHA-256 in `DenseReceipt`.
- **FR-011** Products from such a dense receipt convert every point with `Frame::from_local(output_crs, xyz, geoid)`. This applies to the DSM and DTM rasters, the ortho, the LAS/LAZ and the contours, and replaces the similarity transform. The geoid grid must match the recorded SHA-256, otherwise `GEOREF_GEOID_MISMATCH`.
- **FR-012** `products.json` and the report record the run id, the output EPSG, the height kind and the geoid SHA-256.

## Success criteria
- **SC-001** A unit test builds the report sections from a synthetic `georef::Report` and request, and checks every mapped value against the input by hand: residuals, RMSE, CRS, calibration and camera-prior RMSE.
- **SC-002** A run of another sparse model, or `optimized_id` together with `alignment_id`, is refused before any file is written.
- **SC-003** Without `optimized_id` the report is unchanged (existing SPEC 099 tests pass unchanged).
- **SC-004** (slice 2) On a synthetic ENU cloud with a known frame, product coordinates match `from_local` to ≤ 1 mm, and an orthometric product matches the geoid-corrected height to ≤ 1 mm.
- **SC-005** Targeted CI and the Desktop jobs are green on the PR.

## Out of scope
Error ellipses and σ of adjusted parameters (no covariance); per-camera prior residuals (not recorded by SPEC 096); re-running alignment; Web/server report. The similarity GCP alignment stays available unchanged.
