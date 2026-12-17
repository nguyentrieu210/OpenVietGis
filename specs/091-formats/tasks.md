# Tasks: SPEC 091 — Wider vector file formats on Web and Desktop

**Input**: [spec.md](spec.md). Gaps re-checked on 2026-12-17 against OpenVietGis `main` at `a1466a6b`
and OpenViet-Framework `main` at `f54fefb`.

**Where the code lives**: `crates/ovg-formats` and the Web API are in this repository. PR #248 removed
`apps/frontend`, so the Web UI is now OpenViet-Framework. Its paths are written `OpenViet-Framework:<path>`,
and their checks run from the Framework checkout root.

**Format**: one line per task: the T id, optional `[P]` (no shared files, can run in parallel) and `[W#]`
(the spec workflow), the FR/SC ids, a description, the exact paths in backticks, then `| check:`.

## Already met (no task)

- FR-001, FR-003 to FR-006, FR-008, FR-009, SC-001 and SC-002 are covered. `crates/ovg-formats` tests cover
  round trips and hostile input. `apps/api-rust/src/transfers/inspection_file.rs` converts KML, KMZ, CSV,
  FlatGeobuf and GeoParquet in the resource-limited child. `apps/api-rust/src/connectors/native_export.rs`
  writes FlatGeobuf and GeoParquet.
- SC-004 was a false lead. `targeted-development.yml` runs on draft PRs and manual dispatch only, by design,
  and the skipped runs were docs-only PRs. Rust Platform CI (workspace tests) passed on `main` at
  `42d8cb20`, and no `crates/` or `apps/` file has changed since.

## Blocked: needs an owner decision (no task)

- Workflows 3 and 4, FR-002 and FR-007 (Desktop host functions) and SC-003
  (`cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml`) have no host. PR #248 removed
  `apps/desktop`. The Framework desktop (`OpenViet-Framework:apps/desktop`) is a webview shell with no
  native commands. Its local import (`OpenViet-Framework:apps/web/src/gis/importVector.ts`) accepts
  WGS 84 CSV, KML, GPX and Shapefile only. The owner must choose: give the Framework desktop host
  commands (or a WASM build of `ovg-formats`), or amend workflows 3–4 and SC-003. The parsers and
  writers stay tested in `ovg-formats` (SC-002).

## Phase 1: Web import of the new formats (P1, workflow 1)

- [x] T001 [W1] FR-004 FR-005 FR-006 FR-009 When an upload is converted (`ovg_formats::Format::sniff` matched), add `source_file: {format, sha256, byte_size}` for the uploaded bytes next to `asset` in the upload reply. The stored asset stays the converted GeoJSON. Without this, the client cannot tie the converted asset to the file it sent: today the asset hash is the hash of the converted bytes. Build the field with one pure helper and unit-test it `apps/api-rust/src/transfers/mod.rs` | check: cargo test -p openvietgis-api-rust --lib transfers::transfer_unit_tests::converted_upload_discloses_source_file
- [x] T002 [W1] FR-004 FR-005 FR-006 Let the Framework import panel accept `.kml`, `.kmz`, `.csv`, `.fgb` and `.parquet` alongside GeoJSON, GeoPackage and Shapefile ZIP. For these formats `filePin` expects `detected_format` `geojson`. It pins the local file against `source_file` (T001), then pins `asset.sha256` from there on, in `report()` and in pending-receipt recovery. Help text lists the formats and says converted files must be WGS 84. Show server refusals (`CRS_MISMATCH`, `UNSUPPORTED_CRS`, `INVALID_KML`, `NULL_GEOMETRY`) as they are `OpenViet-Framework:packages/workbench/src/gis/ProjectImport.tsx` `OpenViet-Framework:packages/workbench/src/gis/projectTransfer.ts` `OpenViet-Framework:packages/workbench/tests/gis-transfer.test.mjs` | check: node --test packages/workbench/tests/gis-transfer.test.mjs (a KML upload with a matching `source_file` is accepted; a wrong `source_file` hash, a non-geojson asset or a missing `source_file` is refused)

## Phase 2: Web export of the new formats (P2, workflow 2)

- [x] T003 [W2] FR-006 In LayerExport, add whole-layer FlatGeobuf (native EPSG) and GeoParquet (EPSG:4326, offered only for 4326 or 3857 layers) through the integration hub: `GET …/integration-hub/adapters/qgis/layers/{id}/export?format=flatgeobuf|geoparquet`. Verify the download the way `api.ts` already verifies artifacts: content type, `x-content-sha256` and byte count `OpenViet-Framework:packages/workbench/src/gis/api.ts` `OpenViet-Framework:packages/workbench/src/gis/LayerExport.tsx` `OpenViet-Framework:packages/workbench/tests/gis-layer-export.test.mjs` | check: node --test packages/workbench/tests/gis-layer-export.test.mjs (request path and format; a hash or size mismatch is refused; GeoParquet is hidden for 5899)
- [x] T004 [W2] FR-004 Add browser KMZ export for selected or in-view features: the existing KML output zipped as `doc.kml` with `fflate`, which the workbench already depends on. Runs after T003 (same test file) `OpenViet-Framework:packages/workbench/src/gis/layerExport.ts` `OpenViet-Framework:packages/workbench/tests/gis-layer-export.test.mjs` | check: node --test packages/workbench/tests/gis-layer-export.test.mjs (the archive holds only `doc.kml`, and it equals the KML export)

## Dependencies

T001 comes before T002. Phase 2 does not depend on Phase 1. T003 comes before T004 because they share a test file.

## Progress

2026-12-17: T001 is in OpenVietGis PR #252 (Rust Platform CI green, `transfers::transfer_unit_tests::converted_upload_discloses_source_file ... ok`). T002–T004 are in OpenViet-Framework PR #70 (its SPEC 035 T002, T008, T009); their tests and `node scripts/verify-gis-035.mjs` passed.
