# SPEC 096 — Survey-grade drone georeferencing on Desktop

**Status:** the library is on `main` (#198), with tests for SC-001 to SC-006. #248 (`f4b07bde`) removed the Desktop job and UI, so no user can reach any workflow. Open work, re-homed to the OpenViet-Framework Flycam desktop: [tasks.md](tasks.md). The inventory before work is in `inventory.md` (same folder). Its "After" grades describe the removed Desktop.
**Goal:** a Desktop user can georeference a drone block to Metashape-comparable accuracy: drone metadata,
RTK/PPK camera positions, GCPs, joint camera optimization and products in VN-2000 or UTM with known heights.
**Engine boundary:** work on the sparse model (`model-text`) produced by COLMAP or the Windows engine; never re-run reconstruction.

## Workflows
1. **Metadata.** Open the camera reference table: per image position, altitude (absolute/relative), gimbal and
   flight yaw/pitch/roll, RTK status and accuracy, taken from EXIF + XMP.
2. **GCP.** Import a GCP CSV in a chosen CRS and height type; place marks on images helped by positions projected
   from the current model; mark each point control or check.
3. **Tối ưu camera.** Choose free intrinsics, prior use, output CRS and heights; run a cancellable, bounded joint
   bundle adjustment; read reprojection, control and check RMSE and per-GCP residuals; an updated model is written.
4. **PPK.** Import an RTKLIB `.pos`, match epochs to camera events (DJI MRK) or photo time plus an explicit offset;
   matched positions replace metadata priors.

## Functional requirements
- FR-001 Parse XMP `drone-dji:` RelativeAltitude, AbsoluteAltitude, Gimbal/Flight Yaw/Pitch/Roll, RtkFlag,
  RtkStdLon/Lat/Hgt, GpsLatitude/GpsLongitude (incl. DJI "Longtitude"), and generic `Camera:GPSXYAccuracy`/`GPSZAccuracy`.
- FR-002 Parse EXIF DateTimeOriginal + SubSecTimeOriginal. Malformed metadata is reported per image, never guessed.
- FR-003 Camera prior accuracy per image: RTK std if present; else class default fixed 0.05/0.10 m, float 0.5/1.0 m,
  plain GNSS 5/10 m (horizontal/vertical). Classes and sigmas are shown in the table.
- FR-004 GCP CRS: WGS 84 geographic (4326), VN-2000 geographic (4756), VN-2000 native zones, WGS 84 UTM (326xx/327xx);
  height ellipsoidal or orthometric. CSV/TSV/semicolon with header mapping; errors cite line numbers.
- FR-005 Mark suggestions: project a GCP into every camera from (a) its existing marks (triangulated in the model) or
  (b) its surveyed coordinates through the current camera-prior/GCP alignment. Only in-frame, in-front points.
- FR-006 Joint BA in a local Cartesian (ENU) frame on the GCP datum: poses, tie points, control GCPs, optional
  intrinsics groups (f, cx, cy, k1-k3, p1-p2, Brown model), one per physical camera: image size plus EXIF Make, Model
  and focal length (size alone without EXIF), seeded from the group's own COLMAP cameras; robust reprojection loss;
  priors weighted by 1/σ².
- FR-007 Reduced camera system by Schur complement over points, matrix-free PCG with block-Jacobi preconditioner
  including intrinsics blocks. Bounded cameras/points/observations/iterations/memory; cancellable; transactional.
- FR-008 Check GCPs never constrain the solution; they are triangulated with the optimized cameras afterwards.
- FR-009 Report: reprojection RMSE (px), control and check RMSE in X, Y, Z, XY, 3D, per-GCP residuals and image counts.
  The report is a plain serializable struct written as `report.json`.
- FR-010 Output CRS: VN-2000 zone or WGS 84 UTM. Heights ellipsoidal, or orthometric through a user-supplied GTX
  geoid grid (no grid is bundled). The manifest records horizontal EPSG, datum, height type, grid SHA-256 and frame origin.
- FR-011 When GCPs and output share the VN-2000 datum, no datum transformation is in the accuracy path. Priors on another
  datum go through the EPSG:6960 Helmert (3D) with its σ added. Camera Z priors with a different height type and no
  grid are dropped, with a warning.
- FR-012 Updated model: COLMAP text (PINHOLE/OPENCV/FULL_OPENCV) in the local frame plus `georef.json`.
- FR-013 PPK: RTKLIB `.pos` in ECEF or LLH, GPST as week/TOW or calendar; linear interpolation between bracketing
  epochs of acceptable quality; DJI MRK events (with antenna offset) or photo time + explicit offset.

## Success criteria (synthetic ground truth, seeded noise)
XY is the horizontal RMSE, √(RMSE_X² + RMSE_Y²). The owner approved SC-002 and SC-003 as written here on 2026-12-08.
SC-002's bound against surveyed checks is looser than the first draft's 3 cm because each check carries 2 cm of
survey noise per axis; the bound against truth stays 3 cm.
- SC-001 Distortion/projection Jacobians match finite differences to 1e-6 relative.
- SC-002 48-camera block (GSD 3.3 cm), 0.5 px noise, wrong initial f (+3 %), principal point 10 px off per axis and zero distortion, 5 control GCPs
  σ 2 cm, 12 checks surveyed with 2 cm noise: check RMSE vs truth XY ≤ 3 cm and Z ≤ 3 cm, vs surveyed XY ≤ 4.5 cm
  and Z ≤ 4 cm, recovered f within 0.2 %, reprojection RMSE < 0.8 px. The same on a COLMAP model with GCPs in
  VN-2000 (EPSG:5897) through the job pipeline: check RMSE vs surveyed XY and Z ≤ 4.5 cm.
- SC-003 Same block with RTK priors (σ 3 cm), no control and 12 checks surveyed with 2 cm noise; initial f +1.3 %,
  zero distortion, k3 held fixed: check RMSE vs truth XY ≤ 4 cm, Z ≤ 5 cm; vs surveyed XY ≤ 6 cm and Z ≤ 6 cm.
  Without anchors: explicit error.
- SC-004 TM forward/inverse round trip ≤ 1 mm; VN-2000 zone agrees with `project_native_vn2000` ≤ 1 mm.
- SC-005 PPK interpolation reproduces a known trajectory to ≤ 1 mm; gaps and bad quality are rejected.
- SC-006 Cancel and invalid input leave inputs unchanged. Existing tests and gates unchanged.

## Out of scope
Feature matching / re-alignment, rolling-shutter models, GNSS raw processing (RINEX), automatic marker detection,
bundled geoid grids, datum operations other than EPSG:6960, dense/mesh/ortho product generation (SPEC 097/098).
