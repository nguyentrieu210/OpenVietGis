# Tasks: SPEC 094 — Point-cloud analytics and 3D analysis tools

**Input**: [spec.md](spec.md). Gaps from the 2026-12-17 audit, re-checked the same day against OpenVietGis `main` at `a1466a6b`
and OpenViet-Framework `main` at `f54fefb`. This list is not acceptance evidence.

**Where the code lives**: the Rust core (decoders, ground filter, writers) is in this repository. PR #248 removed the Web
(CesiumJS) and Desktop (Tauri) hosts named in the spec, with all their point-cloud UI. The UI requirements now live in
OpenViet-Framework SPEC 032 (`specs/032-gis-pointcloud/`), so the Framework spec gate can admit that work. Framework
paths are written `OpenViet-Framework:<path>`.

**Format**: `- [ ] Txxx [P?] <FR/SC ids> <description> <exact paths in backticks> | check: <test or command>`.
`[P]` means no shared files, so the task can run in parallel.

**Where to run**: on the i7 dev host with `nice -n 10`, after checking `uptime` and `df -h /` (no OpenVietGis build
under 6G free), or on GitHub Actions. Synthetic data only.

## Re-check against main

Present and tested (no task):

- FR-006 core: `point_ground::analyse` and `Ground::classify` (lower-envelope grid, PMF, ASPRS 7/18 excluded, grid
  cap). FR-007 writer: `geotiff::elevation`. FR-008 writer: `las_export::SurveyWriter`. SC-002 "PMF on points" is
  `rejects_roof_keeps_ground_and_labels_points`; the writers are covered by `float_elevation_layout` and
  `survey_writer_keeps_attributes_and_back_patches_counts`. They run in `spec076-photogrammetry.yml` and
  `spec089-vector-analysis.yml` (`cargo test -p ovg-processing`), last green on 2026-12-08.
- FR-001 remote COPC: `crates/ovg-native-providers/src/remote_copc.rs` keeps intensity, return number and class for
  formats 6 and 7. `rgb_and_xyz_cumulative_lod_cache_and_stale_generation` asserts class 6 and return 1 on an
  in-memory fixture.

Real gaps:

- FR-001, SC-002: no workflow runs the remote COPC test. PR #248 deleted the `native-providers` job of
  `spec074-wave1.yml`, and the crate is excluded from the root workspace. → T001. Remote COPC refuses format 8 (NIR),
  but the crate has no caller left, so that waits for T003.
- FR-001 local decoders: Framework `cloudLoad.ts` reads XYZ only. → Framework 032 T001.
- FR-002 to FR-005, FR-009, FR-011: nothing in Framework. → Framework 032 T002 to T006.
- FR-006 to FR-008: the two-pass run over the source, the 4 M cell cap, the DTM write, the `LAS12_ATTRIBUTE_RANGE`
  refusal and the staged, atomic, all-or-nothing placement were `ground_run` in the deleted
  `apps/desktop/src-tauri/src/platform/unified_assets.rs`. Nothing calls the core for this now. → T002 brings it back
  without a host; the host and its save dialog wait for T003.
- SC-002 "classified LAS round trip via the `las` crate": gone, because `las` was a Desktop-only dependency. → T002.
- FR-010: Framework's only map engine is MapLibre 6.18, whose light has no shadow map, and `CloudScene.tsx` draws on a
  2D canvas. → owner decision, Framework 032 T007.
- FR-012: the boundary checks left with the hosts. Every new task above carries its own validation and error codes.

Dropped or corrected:

- "SC-001: all TS unit tests were deleted": true, but the tests come back with the Framework code they test (Framework
  032 SC-001). No separate task.
- "Framework SPEC 029 T081, T136 and T143 are unchecked": those are Framework 029's own open tasks (remote LOD loading,
  3D view, Flycam) and stay there. Framework 032 leaves remote LOD to T081.
- "specs/README.md still calls it Integrated": that column is the historical status, but the row hid that only the
  Rust core is left. The row and the spec's Status line (which still named a feature branch) are corrected here.
- SC-003 names the SPEC 074 Wave 1 desktop workflow, deleted with the Desktop host, so it cannot be met as written. The
  "OVGC v2 frames" of SC-001 were the Desktop IPC format. Both are rewritten under T003, once the host is chosen.

## Phase 1: Backend (can start now)

- [ ] T001 [P] FR-001 SC-002 Add a SPEC 094 workflow that runs the remote COPC tests on pull requests touching crates/ovg-native-providers/** or the workflow itself, and on manual dispatch: cargo test --manifest-path crates/ovg-native-providers/Cargo.toml --features remote-copc remote_copc. No --locked, because this excluded crate has no committed lockfile, as in the removed job `.github/workflows/spec094-pointcloud.yml` | check: spec094-pointcloud.yml green on the PR; the log lists rgb_and_xyz_cumulative_lod_cache_and_stale_generation passed
- [ ] T002 FR-006 FR-007 FR-008 FR-012 SC-002 Port ground_run with GroundRequest, GroundReceipt and MAX_GROUND_POINTS (lines 236–306) and its tests las_ground_dtm_and_classified_export, utm_scales_flags_and_las12_range and read_error_wins_over_partial_analysis from apps/desktop/src-tauri/src/platform/unified_assets.rs at 0c49d376 (OVF_LEGACY_GIS) into a new module behind an optional feature "las" (las =0.9.5 with laz, the version the Desktop pinned). Keep the request bounds (GSD 0.1–100 m, tolerance 0.01–10 m, object size GSD–2000 m), the metric-CRS check, the 4 M cell cap, the header and per-point LAS12_ATTRIBUTE_RANGE refusal before any output, the per-axis scale and offset of the source, overlap kept as class 12, and the error codes. Split it so a non-native host can reuse it: the core writes the DTM and LAS to writers the caller supplies; a std-only helper stages next to each destination, renames atomically, and removes outputs already placed if a later rename fails. Add the test step to the T001 workflow `crates/ovg-processing/Cargo.toml` `Cargo.lock` `crates/ovg-processing/src/photogrammetry.rs` `crates/ovg-processing/src/photogrammetry/point_ground_las.rs` `.github/workflows/spec094-pointcloud.yml` | check: cargo test --locked -p ovg-processing --features las --lib photogrammetry::point_ground_las in spec094-pointcloud.yml (DTM grid with NaN cells, classified LAS read back with the las crate, LAS12 refusal leaves no file, failed second rename removes the first output); cargo test --locked -p ovg-processing --lib photogrammetry still green without the feature

## Phase 2: UI in OpenViet-Framework (tracked in Framework, not here)

These run under the Framework spec gate in `OpenViet-Framework:specs/032-gis-pointcloud/tasks.md`:

- FR-001 local LAS, LAZ, COPC and EPT root decode of class, return, intensity and EPSG → Framework 032 T001.
- FR-002, FR-003 ASPRS colour, legend with counts, hide class, elevation and intensity filters → T002.
- FR-004 3D measurement → T003. FR-005 profile and CSV → T004.
- FR-009 line of sight → T005. FR-011 OBJ to GLB → T006.
- FR-010 sun and shadow → T007, blocked on the owner's 3D engine choice.

## Phase 3: Waiting for the owner

- [ ] T003 FR-001 FR-006 FR-007 FR-008 FR-012 SC-001 SC-003 [BLOCKED: host decision, the same one as OpenVietGis 085 T010 on branch claude/tasks-ovg-identity] After the owner picks the Desktop or Standalone host: call the T002 module from it, with a save dialog that confirms any replacement before the rename. Decide whether the Desktop COPC camera-view frames (old copc_scene.rs, OVGC v2) and remote_copc (with format 8) get a caller or are removed. Then rewrite the Hosts line, SC-001's OVGC item and SC-003, and add the follow-up tasks here `specs/094-pointcloud-3d/spec.md` `specs/094-pointcloud-3d/tasks.md` | check: owner decision recorded in spec.md

## Dependencies & Execution Order

- T001 first: T002 adds a step to the same workflow file.
- T003 waits for the owner and builds on T002.
- Framework 032: T001 first, then T002, then T003. T004 and T005 reuse T003's point picking. T006 comes after T002,
  because both edit `CloudScene.tsx`. T007 waits for the owner. None of these depend on T001 to T003 here.
