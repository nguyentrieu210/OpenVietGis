# Tasks: SPEC 086 — VN-2000 vector data end to end

**Input**: [spec.md](spec.md). Gaps re-checked on 2026-12-17 against OpenVietGis `main` at `a1466a6b`
and OpenViet-Framework `main` at `f54fefb`.

**Where the code lives**: backend paths are in this repository. PR #248 removed `apps/frontend`, so
the Web client is now OpenViet-Framework. Its paths are written `OpenViet-Framework:<path>`, and
their checks run from the Framework checkout root.

**Format**: one line per task: the T id, optional `[P]` (no shared files, can run in parallel) and `[W#]`
(the spec workflow), the FR/SC ids, a description, the exact paths in backticks, then `| check:`.

## Already met (no task)

- FR-001 to FR-008 and SC-001 to SC-006 are in the code, and passing tests cover them: `crates/ovg-core/src/crs.rs`,
  `crates/ovg-spatial/src/transform.rs` (all 39 PostGIS points within 1 cm), `apps/api-rust/src/transfers/codec.rs`,
  `apps/api-rust/src/transfers/shapefile/tests.rs` and `crates/ovg-storage/src/catalog/regional_crs.rs`.
  Rust Platform CI (workspace tests) was green on `main` at `42d8cb20`. No backend code has changed since.
- FR-010, the Web sketch tools: OpenViet-Framework `parseLayer` (`packages/workbench/src/gis/api.ts`) allows
  create and geometry edits only on EPSG:4326 layers, as the amended FR says.

## Blocked: needs an owner decision (no task)

- FR-009 (Desktop CSV/GeoPackage import and coordinate conversion through `ovg-spatial`), workflow 4 and the
  Desktop bullet of FR-010 have no host. PR #248 removed `apps/desktop`. The Framework desktop
  (`OpenViet-Framework:apps/desktop`) is a webview shell with no native commands. Its local import
  (`OpenViet-Framework:apps/web/src/gis/importVector.ts`) accepts WGS 84 only. The owner must choose:
  build `ovg-spatial` to WASM for Framework local import, or amend FR-009 to the server path.
  `ovg-spatial` itself stays tested (SC-001, SC-002).

## Phase 1: native-CRS commit contract (P1, blocks Phase 2)

- [x] T001 [W5] FR-010 SC-008 Move the direct-commit native-CRS check in `commit_inner` into one pure function: stored CRS, scoped actor, revert flag, declared `acknowledge_native_crs` and base schema revision in, `Ok` or a coded error out. Unit-test every outcome: an extended zone with a missing ack, a wrong ack or no base schema revision gets `NATIVE_CRS_ACK_REQUIRED`; a scoped actor gets `GIS_SCOPE_DENIED`; a revert is exempt; a non-extended CRS with an ack gets `UNSUPPORTED_CRS`, and without one it passes. Then drop the "has no unit test yet" clause from SC-008 `crates/ovg-storage/src/editing/mod.rs` `specs/086-vn2000-vector/spec.md` | check: cargo test -p ovg-storage --lib direct_commit_native_crs_gate
- [x] T002 [W5] FR-010 SC-008 Send `acknowledge_native_crs` for extended VN-2000 zones only (3405, 3406, 5896–5898, 9205–9218), from one helper used by changeset `commit()` and `calculate()`. Today `commit()` never sends it, so the server refuses every attribute edit, delete and delta sync on extended-zone layers. `calculate()` sends it for any non-4326 layer, so field-calculation commits on 3857, 4756 and 5899 layers get `UNSUPPORTED_CRS` (traced in code, not yet run). Fix the field-calculator test, which now expects an ack for 3857 `OpenViet-Framework:packages/workbench/src/gis/api.ts` `OpenViet-Framework:packages/workbench/tests/gis-api.test.mjs` `OpenViet-Framework:packages/workbench/tests/gis-field-calculator.test.mjs` | check: node --test packages/workbench/tests/gis-api.test.mjs packages/workbench/tests/gis-field-calculator.test.mjs

## Phase 2: Web edits in stored coordinates (P1)

- [x] T003 [W5] FR-010 Add a native-coordinate editor for VN-2000 layers (4756, 5899 and the extended zones), opened from the details panel. Show it only with project edit rights; add a `canNative` capability in `parseLayer`. It reads pages through `/layers/{id}/features` with `response_crs=<stored EPSG>`, `include_geometry=true` and pinned content and schema revisions, and refuses a page whose `response_crs` or `coordinate_reference` differs. The user edits attributes and typed coordinates (easting/northing in metres; lon/lat for 4756) and deletes features. No coordinate operation is applied. Commits go through T002 `OpenViet-Framework:packages/workbench/src/gis/api.ts` `OpenViet-Framework:packages/workbench/src/gis/NativeEditor.tsx` `OpenViet-Framework:packages/workbench/src/gis/Panels.tsx` `OpenViet-Framework:packages/workbench/tests/gis-native-edit.test.mjs` | check: node --test packages/workbench/tests/gis-native-edit.test.mjs (request carries response_crs; a mismatched page is refused; commit bodies keep the typed coordinates exactly; ack goes with 9210 and 3405 but not with 5899 or 4756); corepack pnpm --filter @openviet-framework/workbench typecheck
- [ ] T004 [W5] FR-010 Add a native grid for EPSG:4756 and 5899 layers: draw new features and move, insert or delete vertices on a canvas in stored coordinates. Snap to stored vertices. Reuse the vertex table in `VertexGrid.tsx` and `vertexPaths.ts`. Commit through T003 `OpenViet-Framework:packages/workbench/src/gis/NativeEditor.tsx` `OpenViet-Framework:packages/workbench/src/gis/VertexGrid.tsx` `OpenViet-Framework:packages/workbench/tests/gis-native-edit.test.mjs` | check: node --test packages/workbench/tests/gis-native-edit.test.mjs (create and move on 5899 commit the drawn metres unchanged; snapping keeps the stored vertex)

## Phase 3: CRS pickers and display accuracy (P2)

- [x] T005 [P] [W1] [W3] FR-011 SC-007 Show VN-2000 zones with their provinces in the import and export pickers. Replace the free-text "EPSG nguồn" and "EPSG lưu trữ" inputs with selects: source from `exchange` (detected code preselected), storage from `exchange` minus 32648/32649. Add the province list (`areas`) to the export select labels. Use one label helper in `displayCrs.ts` for both `OpenViet-Framework:packages/workbench/src/gis/displayCrs.ts` `OpenViet-Framework:packages/workbench/src/gis/ProjectImport.tsx` `OpenViet-Framework:packages/workbench/src/gis/LayerExport.tsx` `OpenViet-Framework:packages/workbench/tests/gis-crs.test.mjs` | check: node --test packages/workbench/tests/gis-crs.test.mjs (every FR-001 code is listed; the storage list has no 32648/32649; each TM-3 zone label names its provinces)
- [x] T006 [W2] SC-007 Check display coordinates against PostGIS EPSG:6960 within 5 cm at every reference point. Copy the `wgs84_pipeline_6960` and `projected` pairs for all 20 zones from `crates/ovg-spatial/tests/fixtures/vn2000_postgis_differential.json` into a Framework fixture, and assert `conversion()` for each zone. Runs after T005 (same test file) `OpenViet-Framework:packages/workbench/tests/fixtures/vn2000-6960.json` `OpenViet-Framework:packages/workbench/tests/gis-crs.test.mjs` | check: node --test packages/workbench/tests/gis-crs.test.mjs

## Dependencies

T001 and T002 come first: T003 and T004 commit through the T002 path, and T004 builds on T003.
T005 is independent. T006 follows T005 because they share a test file.

## Progress

2026-12-17: T001 is in OpenVietGis PR #252 (Rust Platform CI green, `editing::native_crs_tests::direct_commit_native_crs_gate ... ok`). T002, T003, T005 and T006 are in OpenViet-Framework PR #70 (its SPEC 035 T001, T012, T010, T011); their node tests and `node scripts/verify-gis-035.mjs` passed. T003 reads one feature at a time from `/layers/{id}/features/{feature}` (the details-panel feature) rather than paging, and edits coordinates and deletes; attributes stay in the existing details form, which now sends the ack. The editor has not been run in a browser. T004 is still open.
