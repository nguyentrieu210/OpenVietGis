# Tasks: SPEC 096 — Survey-grade drone georeferencing

**Input**: [spec.md](spec.md). Gaps re-checked on 2026-12-17 against OpenVietGis `main` at `a1466a6b`
and OpenViet-Framework `main` at `f54fefb`.

**Tests**: required by SC-001 to SC-006. The library tests already exist; every task below adds the test
named in its line.

**Format**: one line per task: the T id, optional `[P]` (no shared files, can run in parallel) and `[W#]`
(the spec workflow), the FR/SC ids, a description, the exact paths in backticks, then `| check:`.
OpenViet-Framework paths are written `OpenViet-Framework:<path>`; their checks run from the Framework
checkout root.

## Host after #248

PR #248 (`f4b07bde`) deleted the Desktop host (`apps/desktop/src-tauri/src/processing/photo_*.rs`) and
every photo panel. SPEC 097–100 use the same host, and their tasks refer to this section.

- **Host**: the OpenViet-Framework Flycam desktop. That is Electron `tools/flycam/desktop/main.cjs` and
  `preload.cjs`, the renderer bridge `apps/web/src/flycam/desktop.ts`, the Python driver
  `tools/flycam/flight.py`, and the Rust kernel `tools/flycam/src/main.rs`. The kernel links this
  repository's `ovg-processing` through the path `../../../gis/crates/ovg-processing`. The browser Flycam
  (WASM) is not a host for these jobs and keeps its WGS 84/UTM similarity path.
- **Seam** (T003): after "Căn ảnh" the driver writes a **sparse root** in the layout
  `flight::reopen_model` reads: `model-text/`, `sparse/0/*.bin` (the original, distorted model),
  `dense/images` and `dense/sparse` (undistorted). The kernel reopens the root by its `model_sha256`
  before every command.
- **Runs** are written below the Flycam project folder through `run_store` (T002):
  - `photogrammetry-optimized/<run>/` (this spec);
  - `photogrammetry-alignments/<id>/` and `photogrammetry-products/<run>/` (SPEC 097);
  - `photogrammetry-models/<id>/` (SPEC 098).
- **Boundaries**:
  - The renderer never sends a filesystem path. Input files (GCP table, `.pos`, MRK, GTX) come from
    dialogs in `main.cjs`.
  - Exports go to a fresh folder that the user picks, and are never overwritten.
  - The kernel reads only its private run dir and the reviewed source list that the driver hands over
    (Framework FR-016).
  - One Flycam job runs at a time (the existing `cache_lock`). Cancel ends the kernel child too
    (Framework FR-019).
- **Build**: the kernel finds OpenVietGis at `<parent of the Framework checkout>/gis`. On the i7, use a
  nested layout of your own, such as `~/ov/wt/<name>/fw` plus `~/ov/wt/<name>/gis`. Land the OpenVietGis
  task first. The Framework change then records the new commit in `tools/flycam/package_windows.py`,
  which pins `277af6fb` today.
- **Python checks**: the i7 has no Flycam Python env (`pycolmap` is missing). Kernel behaviour is checked
  by Rust tests in `tools/flycam` (`cargo test --manifest-path tools/flycam/Cargo.toml`). Run
  `test_flight.py` and `e2e/flycam.desktop.mjs` only where `tools/flycam/requirements.txt` is installed,
  and report them as not run otherwise.

## Framework gate

Before starting a Framework task, add its line to `OpenViet-Framework:specs/030-flycam/tasks.md`, citing
the 030 anchor named in the task, and follow Framework `docs/spec-gate.md`. The plan's Verification is
`node scripts/verify-flycam.mjs`. Framework 030 FR-004 allows GCPs in WGS 84/UTM only, so T005 and T007
amend that FR in the same Framework change: VN-2000 and geographic GCPs are accepted only on the desktop
"Tối ưu camera" path.

## Checked state

Present and tested in `crates/ovg-processing/src/photogrammetry/`. Rust Platform CI (`cargo test
--workspace`) passed at `42d8cb20`, and no `crates/` or `apps/` file has changed since.

- FR-001 and FR-003: `xmp.rs` `parses_dji_rtk_and_builds_prior`, and `georef_io::metadata_priors`.
- FR-002: `exif.rs` `capture_time_with_subseconds_and_rejects_bad_dates`.
- FR-005: `georef::suggest` and `model_alignment`, tested by
  `wgs84_priors_on_vn2000_frame_are_inflated_and_suggestions_project`.
- FR-006 to FR-008 and SC-001 to SC-003: `camera_opt.rs`, tested by `jacobians_match_finite_differences`,
  `control_gcps_recover_intrinsics_and_check_accuracy` and `rtk_camera_priors_without_control`. Also
  `georef::run`, tested by `vn2000_gcp_job_reports_checks_and_writes_model` and
  `intrinsics_group_per_exif_camera_seeded_from_its_members`.
- FR-009 to FR-012 and SC-004: `georef::Report`, `Manifest` and `Output`, plus `geodesy.rs`
  `tm_round_trip_and_agrees_with_native_vn2000`.
- FR-013 and SC-005: `gnss_ppk.rs` `calendar_gpst_and_llh_rows`, plus `ppk.rs`
  `mrk_events_interpolate_with_lever_arm` and `photo_time_offset_gaps_and_quality`.
- SC-006, library half: `rejects_unanchored_and_cancel_is_transactional`.

Missing:

- All four workflows. Outside tests, nothing on `main` calls `georef::run`, `georef::suggest`,
  `georef_io::camera_refs` or `ppk_priors`. Neither repository has a camera table, GCP editor, "Tối ưu
  camera" job or PPK import.
- The job half of FR-007, FR-009, FR-012 and SC-006: a staged run folder with `model-text`, `report.json`,
  `georef.json`, `request.json` and the receipt, plus cancel and refusal. These lived in the deleted
  `photo_georef.rs` and are untested now.
- `georef_io::camera_refs` reads only `image_NNNNNN.jpg` from the deleted Desktop ingest folder. Flycam
  links the original files instead (Framework FR-016).
- FR-004: Framework `parseMarks` (`apps/web/src/flycam/survey.ts`) takes fixed `id,role,x,y,z` columns,
  with no header mapping and no line numbers. `georef.ts` refuses every EPSG but 326xx/327xx.

Dropped after checking:

- "spec076 has no successful run since 2026-12-07": the workflow runs only for non-draft PRs that touch
  `crates/ovg-processing`, and there has been none since. The same library tests run in Rust Platform
  CI, which is green on `main` (see above).
- "No Rust GCP parser": FR-004 does not name a language. The deleted parser was client code
  (`photoSurveyBook.ts`), and Framework's client parser is `survey.ts` `parseMarks`. T005 extends that
  parser.
- Framework SPEC 029 T076/T143/T171 (EXT-03) belong to Framework's own backlog and are not repeated here.

## Phase 1: Library seam (OpenVietGis)

- [x] T001 [P] FR-001 FR-002 FR-003 Make `camera_refs` read an explicit, ordered list of (model image name, original JPEG path) instead of `image_NNNNNN.jpg` in one folder. Keep the 256 KiB prefix cap, the refusal of links (`read_file`), per-image warnings and cancel. Match `view_id` by the model image name. Update the existing tests and add `camera_refs_reads_listed_originals_and_matches_model_names` `crates/ovg-processing/src/photogrammetry/georef_io.rs` | check: `cargo test -p ovg-processing --lib photogrammetry::georef_io`
- [x] T002 FR-007 FR-009 FR-010 FR-012 SC-002 SC-006 Restore the "Tối ưu camera" job without host state, ported from `git show f4b07bde^:apps/desktop/src-tauri/src/processing/photo_georef.rs`. (a) A new `run_store.rs`, shared by SPEC 097–099: stage into a fresh private `<project>/<kind>/.staging-<id>`, write `receipt.json` last and publish by rename; refuse an existing id (`PHOTO_JOB_EXISTS`) or a full kind (the caller gives the cap and code); list and open receipts with capped no-link reads (`INVALID_PHOTO_RECEIPT`); remove the staging folder on any error or cancel. (b) A new `georef_job.rs`: `optimize` reopens the sparse root by digest, loads the tracks, takes the priors and sensors from the caller, and runs `georef::run` with a 3 GiB work bound. It publishes `photogrammetry-optimized/<run>/{model-text/*.txt, report.json, georef.json, request.json, receipt.json}`, where the receipt holds the job id, sparse id and `model_sha256`. The geoid is loaded by SHA-256 (`GEOREF_GEOID_MISSING`), and limits use `PHOTO_OPTIMIZE_LIMIT`. `completed(project, id)` reopens a run. Tests: a synthetic EPSG:5897 block publishes a run that `completed` reopens, with check RMSE against the surveyed points XY and Z ≤ 4.5 cm and the `georef.json` SHA-256 in the receipt. A cancel during the solve, and an invalid GCP, leave no run folder and the sparse root byte-identical `crates/ovg-processing/src/photogrammetry/run_store.rs` `crates/ovg-processing/src/photogrammetry/georef_job.rs` `crates/ovg-processing/src/photogrammetry.rs` | check: `cargo test -p ovg-processing --lib photogrammetry::run_store` and `cargo test -p ovg-processing --lib photogrammetry::georef_job`

## Phase 2: Flycam seam and camera table (Workflow 1)

- [ ] T003 [W1] FR-001 FR-002 FR-003 FR-012 Add the sparse root and the kernel commands. After "Căn ảnh", `flight.py` uses pycolmap undistortion and `write_text` to write the sparse root (see "Host after #248") inside the private run dir, and records `model_sha256` in the run receipt. The kernel request gains `command`. Without it the kernel behaves as today (`align`/`surface`), so older drivers keep working. `open` returns the registered views and the digest through `flight::reopen_model`. `cameras` returns `camera_refs` over the reviewed source list. `fixture.py` writes DJI XMP and RTK tags into the synthetic JPEGs. A model above the library bound (`reopen_model` accepts 2–4096 registered images) is refused with a plain Vietnamese message, never cut silently (Framework FR-009). Framework anchor: 030 FR-003, FR-017 `OpenViet-Framework:tools/flycam/src/main.rs` `OpenViet-Framework:tools/flycam/alignment.py` `OpenViet-Framework:tools/flycam/flight.py` `OpenViet-Framework:tools/flycam/fixture.py` `OpenViet-Framework:tools/flycam/test_flight.py` | check: `cargo test --manifest-path tools/flycam/Cargo.toml` (a sparse root written by the test reopens with its digest and is refused after a one-byte change; `cameras` gives RTK fixed σ 0.05/0.10 m for an XMP image and `EXIF_TIME_INVALID` for a bad date), then `python -m unittest test_flight` in `tools/flycam` where the Python env exists
- [ ] T004 [W1] FR-001 FR-002 FR-003 Add a "Bảng tham chiếu camera" table to the Flycam desktop. Each image row shows its position, absolute and relative altitude, gimbal and flight yaw/pitch/roll, RTK status and σ, prior class and σ, and warnings. Rows are sorted by capture order, the table is keyboard-navigable, and the data comes from a bridge call that takes no path. Framework anchor: 030 FR-001, FR-017 `OpenViet-Framework:tools/flycam/desktop/main.cjs` `OpenViet-Framework:tools/flycam/desktop/preload.cjs` `OpenViet-Framework:apps/web/src/flycam/desktop.ts` `OpenViet-Framework:apps/web/src/flycam/CameraReference.tsx` `OpenViet-Framework:apps/web/src/flycam/HostedFlycam.tsx` `OpenViet-Framework:apps/web/tests/gis-flycam.test.mjs` | check: `node --test apps/web/tests/gis-flycam.test.mjs` (class σ defaults 0.05/0.10, 0.5/1.0 and 5/10 m; an RTK σ overrides the class; a missing value reads "Chưa có", never 0)

## Phase 3: GCPs (Workflow 2)

- [x] T005 [P] [W2] FR-004 Import GCP tables with comma, semicolon or tab rows. The header maps `id`, `role`, `x|e|lon`, `y|n|lat` and `z|h`, plus an optional σ, and errors give the line number ("dòng 7"). Each marker set records its CRS and height kind (ellipsoidal or orthometric). The CRS is one of 4326, 4756, the VN-2000 native zones (3405, 3406, 5896–5899, 9205–9218) or UTM 326xx/327xx. The project stores both, and earlier project versions open unchanged with their UTM EPSG. The browser similarity path in `georef.ts` still refuses non-UTM, with a message pointing to "Tối ưu camera" on the desktop. Framework anchor: 030 FR-004, amended as stated in "Framework gate" `OpenViet-Framework:apps/web/src/flycam/survey.ts` `OpenViet-Framework:apps/web/src/flycam/Survey.tsx` `OpenViet-Framework:apps/web/src/flycam/project.ts` `OpenViet-Framework:apps/web/src/flycam/georef.ts` `OpenViet-Framework:apps/web/tests/gis-flycam.test.mjs` | check: `node --test apps/web/tests/gis-flycam.test.mjs` (headers in any order and the `E,N,H` aliases; `;` and tab separators; a bad row reports its line; lon/lat order for 4326 and 4756; a version-2 project reopens unchanged)
- [ ] T006 [W2] FR-005 Add mark suggestions. Kernel `suggest` calls `georef::suggest`, starting from the GCP's existing marks or from its surveyed coordinates through the camera-prior/GCP alignment. The marker editor shows the results as ghost marks, which the user accepts or dismisses one by one; a ghost mark is never saved by itself. Only in-frame, in-front points are shown. Framework anchor: 030 FR-004, FR-017 `OpenViet-Framework:tools/flycam/src/main.rs` `OpenViet-Framework:tools/flycam/flight.py` `OpenViet-Framework:tools/flycam/desktop/main.cjs` `OpenViet-Framework:tools/flycam/desktop/preload.cjs` `OpenViet-Framework:apps/web/src/flycam/desktop.ts` `OpenViet-Framework:apps/web/src/flycam/Survey.tsx` | check: `cargo test --manifest-path tools/flycam/Cargo.toml` (on a synthetic block written by the test, a GCP is suggested within 2 px of its projection in every camera that sees it, and a point behind a camera is absent)

## Phase 4: Tối ưu camera (Workflow 3)

- [ ] T007 [W3] FR-006 FR-007 FR-008 FR-009 FR-010 FR-011 FR-012 SC-002 SC-006 Add the "Tối ưu camera" step to the Flycam desktop. Its settings are: free intrinsics (f, cx, cy, k1–k3, p1–p2); camera priors (none, metadata, or PPK from T008); tie σ; iterations; output CRS (a VN-2000 zone or UTM) and height kind; and an optional GTX geoid picked in a dialog, copied into the project by SHA-256 and never bundled. Kernel `optimize` calls `georef_job::optimize` and streams progress; Cancel ends the kernel and leaves no run. The step shows: reprojection RMSE; control and check RMSE in X, Y, Z, XY and 3D; per-GCP residuals with image counts; the dropped-Z-prior warning; and the run list. Framework anchor: 030 FR-003, FR-004, FR-008, FR-017 `OpenViet-Framework:tools/flycam/src/main.rs` `OpenViet-Framework:tools/flycam/flight.py` `OpenViet-Framework:tools/flycam/desktop/main.cjs` `OpenViet-Framework:tools/flycam/desktop/preload.cjs` `OpenViet-Framework:apps/web/src/flycam/desktop.ts` `OpenViet-Framework:apps/web/src/flycam/Optimize.tsx` `OpenViet-Framework:apps/web/src/flycam/HostedFlycam.tsx` `OpenViet-Framework:apps/web/tests/gis-flycam.test.mjs` `OpenViet-Framework:e2e/flycam.desktop.mjs` | check: `cargo test --manifest-path tools/flycam/Cargo.toml` (on a synthetic block in EPSG:5897 with 5 controls and 3 checks, `optimize` publishes `photogrammetry-optimized/<run>/georef.json` and reports the check RMSE; cancel leaves no folder); `node --test apps/web/tests/gis-flycam.test.mjs` (result table); `node scripts/verify-flycam.mjs` where the Python env exists

## Phase 5: PPK (Workflow 4)

- [ ] T008 [W4] FR-013 SC-005 Add PPK import. The user picks a `.pos` file and an optional `Timestamp.MRK` in dialogs, then chooses MRK events or photo time plus an offset, allow float, and the maximum gap. Kernel `ppk` calls `georef_io::ppk_priors`. The camera table shows each matched position and σ and lists the unmatched images. The priors are saved in the Flycam project with the `.pos` and MRK SHA-256, and T007 offers them as the prior source. Framework anchor: 030 FR-017 `OpenViet-Framework:tools/flycam/src/main.rs` `OpenViet-Framework:tools/flycam/flight.py` `OpenViet-Framework:tools/flycam/desktop/main.cjs` `OpenViet-Framework:tools/flycam/desktop/preload.cjs` `OpenViet-Framework:apps/web/src/flycam/desktop.ts` `OpenViet-Framework:apps/web/src/flycam/CameraReference.tsx` `OpenViet-Framework:apps/web/src/flycam/Optimize.tsx` | check: `cargo test --manifest-path tools/flycam/Cargo.toml` (a synthetic LLH calendar `.pos` with MRK gives a prior for every event image; a gap longer than the limit leaves that image unmatched)

## Dependencies

T001 and T002 come first. They are both OpenVietGis tasks and can run in parallel.

- T003 needs T001.
- T004 needs T003.
- T005 depends on nothing.
- T006 needs T003 and T005.
- T007 needs T002, T003 and T005.
- T008 needs T004 and T007.

SPEC 097–100 build on T002 and T003.
