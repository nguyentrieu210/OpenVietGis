# SPEC 100 — Photogrammetry: use the "Tối ưu camera" result downstream (Desktop)
**Parent roadmap:** R008 Processing & Jobs, R009 Cartography & Output. Links SPEC 096 (georeferencing) to SPEC 097 (products) and SPEC 099 (report).
**Status:** Slice 1 (report) was merged in #209. Slice 2 (products) was merged in steps: 2a–2c in #211, #212, #214 and #217, and 2d (Desktop UI) in #218. #248 (`f4b07bde`) then removed the Desktop host and UI. The library halves remain with their tests, but the source checks, the refusal codes and the UI are gone. Not yet run on real flight data. See [plan.md](plan.md) for the slice steps and PRs, and [tasks.md](tasks.md) for the open work.

## Problem
SPEC 096 writes an optimized model per run under `photogrammetry-optimized/<run>/`: COLMAP text in a local east/north/up (ENU) frame, `report.json` (`georef::Report`), `georef.json` (frame, output CRS, height kind, geoid SHA-256) and `request.json`. Nothing downstream reads it yet:
- The processing report (SPEC 099) still shows the similarity GCP alignment, and leaves control residuals, bundle RMSE, the geoid and the adjusted calibration as "Chưa ghi nhận" (its sibling-ownership table assigns them to 096).
- Products (SPEC 097) use the dense cloud of the original sparse model plus the similarity alignment, so the survey-grade adjustment never reaches the DSM, DTM, ortho or LAS.

## Workflows
1. **Report from an optimized run (slice 1).** In "Báo cáo xử lý" the user picks "Kết quả tối ưu camera" for the current sparse model. The preview, the PDF and the JSON then take control and check accuracy, CRS, geoid and calibration from that run.
2. **Products from an optimized run (slice 2).** The dense job runs on the optimized cameras. Products convert every point from the run's ENU frame to the output CRS (VN-2000 zone or WGS 84 / UTM, ellipsoidal or orthometric through the recorded geoid grid).

## Functional requirements — slice 1: report
- **FR-001** `desktop_photo_report` takes an optional `optimized_id`; the model records it as `optimized_id`, and the PDF title page and calibration caption name the run. It is exclusive with `alignment_id` (`PHOTO_REPORT_SOURCE_CONFLICT`), because one report states one georeference. A `product_id` is accepted with it only when that product's dense receipt records the same run and its `georef.json` SHA-256 still matches (`PHOTO_MODEL_MISMATCH`).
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
- **FR-009** UI: the report panel lists the optimized runs of the current sparse model; choosing one sends `optimizedId` and no alignment. The selected product is sent only when it was made from the chosen source.

## Functional requirements — slice 2: products
- **FR-010** A dense job can take an optimized run instead of a GCP alignment.
  - It takes exactly one of the two; otherwise it fails with `PHOTO_DENSE_SOURCE_CONFLICT`.
  - It densifies the flight's undistorted images with the run's cameras and converts the cloud point by point into the output CRS (FR-011).
  - It records four things in `DenseReceipt`: the run id, the `georef.json` SHA-256, the whole-metre origin of the converted cloud and the SHA-256 of the run's `cameras.txt`/`images.txt` it read. `georef.json` must be the manifest of the run's receipt.
  - Limits of this slice:
    - The run must keep PINHOLE cameras. A run with freed distortion would need the images undistorted again (`PHOTO_OPTIMIZED_DISTORTION_UNSUPPORTED`).
    - The output CRS must be a WGS 84 / UTM zone, as for every dense preview (`PHOTO_DENSE_REQUIRES_UTM`).
- **FR-011** Products from such a dense receipt use a cloud that was converted point by point with `Frame::from_local(output_crs, xyz, geoid)`. This replaces the similarity transform.
  - The DSM, DTM, LAS/LAZ and contours read that cloud through a translation.
  - The ortho, both preview and product, maps each grid point back into the run's cameras with `Frame::to_local`.
  - Products refuse a run whose cameras no longer match the digest in `DenseReceipt` (`PHOTO_MODEL_MISMATCH`).
  - The geoid grid is loaded by its recorded SHA-256. A missing or altered grid is refused with `GEOREF_GEOID_MISSING`.
  - Textured 3D models still require a GCP alignment (`PHOTO_MODEL_REQUIRES_GCP_ALIGNMENT`).
- **FR-012** `products.json` records the following:
  - the run id and the `georef.json` SHA-256 (`optimized`);
  - the output EPSG;
  - the vertical datum, which carries the height kind and the geoid SHA-256.

  The report shows them in step 2d.
- **FR-013** (2d) Desktop UI:
  - "Tạo bề mặt" offers the selected GCP alignment and every "Tối ưu camera" run of the current sparse model as the dense source, each labelled with its output EPSG and height kind; a run sends `optimizedId` and no alignment.
  - The product list and the product run state the georeference: the run id or "Căn chỉnh GCP", the EPSG and the height kind with the geoid SHA-256 prefix.
  - The native codes of slice 2 have Vietnamese explanations.

## Success criteria
- **SC-001** A unit test builds the report sections from a synthetic `georef::Report` and request, and checks every mapped value against the input by hand: residuals, RMSE, CRS, calibration and camera-prior RMSE.
- **SC-002** A run of another sparse model, or `optimized_id` together with `alignment_id`, is refused before any file is written.
- **SC-003** Without `optimized_id` the report is unchanged (existing SPEC 099 tests pass unchanged).
- **SC-004** (slice 2) On a synthetic ENU cloud with a known frame, product coordinates match `from_local` to ≤ 1 mm, and an orthometric product matches the geoid-corrected height to ≤ 1 mm.
- **SC-005** Targeted CI and the Desktop jobs are green on the PR.

## Out of scope
Error ellipses and σ of adjusted parameters (no covariance); per-camera prior residuals (not recorded by SPEC 096); re-running alignment; Web/server report. The similarity GCP alignment stays available unchanged.
