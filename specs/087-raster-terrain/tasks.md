# Tasks: SPEC 087 — Production raster and terrain analysis on the Web

**Input**: [spec.md](spec.md). Gaps re-checked on 2026-12-17 against OpenVietGis `main` at `a1466a6b`
and OpenViet-Framework `main` at `f54fefb`.

**Where the code lives**: the API routes and the worker are in this repository. PR #248 removed
`apps/frontend`, so the Web UI is now OpenViet-Framework. Its paths are written `OpenViet-Framework:<path>`,
and their checks run from the Framework checkout root.

**Format**: one line per task: the T id, optional `[P]` (no shared files, can run in parallel) and `[W#]`
(the spec workflow), the FR/SC ids, a description, the exact paths in backticks, then `| check:`.

## Already met (no task)

- FR-001 to FR-013 are in the backend. `apps/api-rust/src/raster_compute.rs` routes every method, including
  `interpolate` and `rasterize`, plus the `profile`, `streams` and `polygonize` reports.
  `crates/ovg-raster-worker/tests/terrain_store.rs` and `georef_solve.rs` cover them on synthetic rasters
  (SC-001, SC-002). `crates/ovg-terrain` is shared with `ovg-processing` (SC-003).
- The Framework UI already offers reproject with resampling, the terrain tools, viewshed, watershed,
  cut/fill, reclassify and affine/poly2/poly3/TPS georeferencing (`RasterStudio.tsx`, `ControlPoints.tsx`).
- SC-004 was a false lead. `targeted-development.yml` runs on draft PRs and manual dispatch only, by
  design, and the skipped runs were docs-only PRs. On `main`, the Rust Platform CI job "Native raster worker"
  (`cargo test --manifest-path crates/ovg-raster-worker/Cargo.toml`) passed at `42d8cb20`, and no
  `crates/` or `apps/` file has changed since.

## Phase 1: DEM from points and rasterize (P1, workflows 3 and 4)

- [x] T001 [W3] [W4] FR-009 FR-010 Add `interpolate` and `rasterize` to `methods` and `rasterForm`. These methods take a project vector layer instead of a source raster. `interpolate` reads a point layer in WGS 84 with a numeric z field and sends `points` as `[lon, lat, z]`, plus `algorithm` (`idw` or `tin`), `pixel_size` and a projected EPSG. `rasterize` sends the layer's WGS 84 `features`, an optional numeric `field`, `all_touched`, `pixel_size` and a projected EPSG. Apply the worker's bounds before sending: 3–50 000 points, 1–10 000 features, pixel size 0.01–100 000, projected CRS only `OpenViet-Framework:packages/workbench/src/gis/raster.ts` `OpenViet-Framework:packages/workbench/src/gis/RasterStudio.tsx` `OpenViet-Framework:packages/workbench/tests/gis-raster.test.mjs` | check: node --test packages/workbench/tests/gis-raster.test.mjs (form carries method and params JSON; out-of-range counts, a geographic EPSG and a non-numeric field are refused); corepack pnpm --filter @openviet-framework/workbench typecheck

## Phase 2: raster reports (P1, workflows 3 and 4)

- [x] T002 [W3] FR-006 FR-008 FR-010 Add a raster report client, `GisClient.rasterReport()`. It posts `method` (`profile`, `streams` or `polygonize`), `source_id`, `band` and `params` to `/raster/reports` with CSRF and same-origin. It validates each answer: profile samples with distance_m, lon, lat and elevation_m; streams and polygonize as WGS 84 FeatureCollections, with a numeric `value` on polygonize features. In RasterStudio, add Profile (line from the selected line feature or a drawn line, plus step), Streams (minimum area) and Polygonize (band). Show the profile as a distance/elevation table and the streams and polygons as a map preview. The test belongs in `gis-raster.test.mjs`; run it after T001 `OpenViet-Framework:packages/workbench/src/gis/api.ts` `OpenViet-Framework:packages/workbench/src/gis/raster.ts` `OpenViet-Framework:packages/workbench/src/gis/RasterStudio.tsx` `OpenViet-Framework:packages/workbench/tests/gis-raster.test.mjs` | check: node --test packages/workbench/tests/gis-raster.test.mjs (wrong scope, a malformed FeatureCollection, a missing `value` and non-finite samples are refused)
- [x] T003 [W4] FR-010 Save polygonize polygons, or stream lines, as a new project layer through the existing GeoJSON import path (`projectTransfer.ts` upload, inspect, confirm). Keep the `value` attribute and let the user name the layer `OpenViet-Framework:packages/workbench/src/gis/RasterStudio.tsx` `OpenViet-Framework:packages/workbench/src/gis/projectTransfer.ts` `OpenViet-Framework:packages/workbench/tests/gis-transfer.test.mjs` | check: node --test packages/workbench/tests/gis-transfer.test.mjs (a report FeatureCollection becomes a pinned GeoJSON upload with its `value` field)

## Dependencies

T001 comes first: T002 adds to the same files. T003 needs the T002 report result.

## Progress

2026-12-17: T001–T003 are in OpenViet-Framework PR #70 (its SPEC 035 T005–T007); `gis-raster` and `gis-transfer` tests and `node scripts/verify-gis-035.mjs` (unit tests plus workbench and web `tsc --noEmit`) passed. The UI flows have not been run in a browser.
