# Parity audit A: vector processing, raster/terrain, CRS/VN-2000, data rules

Branch `feat/frontend-rebuild-20261206`, HEAD `a95de648` (contains PR #216 merge `53b6f421`, whose feature commit is `9347c645`). Read-only audit: git, grep and file reads only. Nothing was built or run.

Hosts:
- **Web** is the shared React app (`LiveApp` → `CoreMapTools` / `CoreWorkbench`), served by `apps/api-rust` on PostGIS.
- **Desktop-GPKG** is the GeoPackage project (`DesktopProject` → `LocalWorkbench`, `desktop_*` IPC).
- **Desktop-Unified** is the Unified Store (`UnifiedWorkbench`, `unified_*` IPC).

Mobile Flutter has `apps/mobile-flutter/lib/features/processing/processing_page.dart` and `features/survey/vn2000_page.dart`. It was not audited.

Status rule used: **VERIFIED** means a test drives the UI against the real backend or IPC. Every UI smoke test in this domain uses a mocked `/api/v1` route (`page.route("**/api/v1/**")`). Rust and PostGIS tests exercise the backend, but not through the UI. So nothing qualifies as VERIFIED. Rows marked IMPLEMENTED say which backend tests exist.

## 1. Vector processing

### 1.1 Algorithm counts (registry `crates/ovg-processing/src/registry.rs:17-48`, 31 ids)

| Host | Listed | Runnable | Not runnable |
|---|---|---|---|
| Web | 31 (`algorithm_registry_wire`, `apps/api-rust/src/processing.rs:54`) | 31 | none |
| Desktop-GPKG | 31 (`local_processing::registry`, `apps/desktop/src-tauri/src/processing/local_processing.rs:136`) | 30: 7 R008 (`:17`) + 23 analysis (`:27`) | `reproject` → `CANONICAL_WGS84_STORAGE` (`:118`). Owned by SPEC 101 / ADR-016, which is unapproved and has a separate owner. Not counted as a gap. Neither document exists in this tree or on `origin/main`. |
| Desktop-Unified | 8 entries (`w3_geometry.rs:24-32`) | 6: buffer, clip, union, intersect, dissolve, spatial_join | `geodesic_buffer` and `full_layer_overlay` (disabled with a reason). difference, symmetric difference and the 23 analysis tools are absent. |

### 1.2 Capability rows

| Capability | SPEC / id | API route / IPC (file:line) | Hosts | Gate | UI entry (file:line) | Form / params | Execution, progress, cancel | Output / persistence / errors | Tests | STATUS |
|---|---|---|---|---|---|---|---|---|---|---|
| R008 tools: buffer, clip, dissolve, difference, intersection, union, spatial_join | R008 / SPEC 088 FR-001 | Web: `POST …/processing/jobs` (`apps/api-rust/src/processing.rs:32`). GPKG: `desktop_process` (`apps/desktop/src-tauri/src/main.rs:545`) → `desktop.process` (`apps/frontend/src/platform/desktop.ts:219`). Unified: `unified_process` (`apps/desktop/src-tauri/src/platform/unified.rs:353`) → `desktop.ts:291` | Web, GPKG; Unified has 6 ops (no difference) | Web: `project.edit`, unrestricted (`ProcessingWorkbenchPage.tsx:85`); server `Permission::Edit` (`processing.rs:147`) + CSRF. Desktop: trusted window | Web: Vector menu (`packages/ui-react/src/menubar/host-menu.tsx:8`), commands (`apps/frontend/src/CoreMapTools.tsx:189`) → `CoreWorkbench.tsx:27`. GPKG: dock "Xử lý không gian" (`apps/frontend/src/desktop/DesktopProject.tsx:29,294`), command `workspace.processing` (`DesktopEntry.tsx:198`). Unified: `UnifiedWorkbench.tsx:478` | Web: layer pickers, buffer distance/segments, dissolve field select, join options (`ProcessingWorkbenchPage.tsx:212-247`). Desktop: A/B feature sets, at most 128 per side (`ProcessingPanel.tsx:136-160`) | Web: job; history auto-refreshes every 2 s, cancel/retry (`ProcessingWorkbenchPage.tsx:106-111,306,315`). Desktop: synchronous preview then publish; cancel via `desktop_cancel_resource` (`ProcessingPanel.tsx:123`); no progress events | Web: new layer from `output_layer_id`, plus a pending-request recovery journal. Desktop: GeoJSON preview, then an atomic new layer (`local_processing.rs:258,273`). Errors appear in `role=alert` | `processing-request.test.ts:15-63`; `processing-form.test.ts:9-65`; `local_processing.rs:358` (`overlay_algorithms_run_in_wgs84`); `host.rs:784`; `single-frontend-processing-smoke.mjs` (mocked API, buffer/clip/dissolve only) | Web IMPLEMENTED · GPKG IMPLEMENTED · Unified IMPLEMENTED (6 ops) |
| Reproject (vector) | R008 / SPEC 086 | Web: same jobs route, `target_srid` | Web only | Same as above. Server refuses extended VN-2000 with anything other than reproject (`crates/ovg-storage/src/processing_jobs.rs:722-727`) | Web: `REPROJECT` (`CoreMapTools.tsx:189`) | Target CRS select from the static `reprojectTargets` (`processing-request.ts:65`; `ProcessingWorkbenchPage.tsx:234`) | Job | New layer; the receipt is checked against `output_crs` (`processing-request.ts:121`) | `processing-request.test.ts:50,74` | Web IMPLEMENTED · GPKG/Unified BLOCKED (SPEC 101 / ADR-016, separate owner) |
| 23 SPEC 089/095 analysis tools | SPEC 089 FR-001, SPEC 095 FR-001, PR #216 | Web: jobs route. GPKG: `desktop_process` with `parameters` (`local_processing.rs:72`), checked by `validate_algorithm_parameters` | Web, GPKG. Unified: none | As above. Web also checks geometry families (`processing-request.ts:43,88`) | Web: 23 aliases in Vector menu and Toolbox (`host-menu.tsx:8`, `processing-toolbox-registry.ts:18`). GPKG: same dock select (`ProcessingPanel.tsx:129-132`) | One shared table `ANALYSIS_TOOLS` (`processing-request.ts:12-36`). Web: field/numeric-field selects (`ProcessingWorkbenchPage.tsx:243`). GPKG: field params are **free text** (`ProcessingPanel.tsx:154-156`) | See section 1.3 | See section 1.3 | Web: `processing-request.test.ts:84,105`, `processing-toolbox-registry.test.ts:99`, `crates/ovg-storage/tests/spec089_vector_analysis_parity.rs:27` (PostGIS, needs `OVG_POSTGIS_SCRATCH_URL`, CI `spec089-vector-analysis.yml`), `crates/ovg-mobile-engine/tests/spec089_analysis.rs`. GPKG: `local_processing.rs:399,448`, `host.rs:804`, `processing-form.test.ts:76-93`. No UI smoke for any of the 23 | Web IMPLEMENTED ×23 · GPKG IMPLEMENTED ×23 · Unified HOST UNSUPPORTED ×23 |
| Job history, cancel, retry | R008 | `GET …/jobs`, `POST …/jobs/{id}/cancel`, `POST …/jobs/{id}/retry` (`processing.rs:32-35`) | Web | Read; cancel and retry need edit | `ProcessingWorkbenchPage.tsx:276-320` | Status filter | Polling | Status labels | none beyond the mocked smoke | Web IMPLEMENTED · Desktop HOST UNSUPPORTED (synchronous by design, SPEC 088 out of scope) |
| Batch processing | R008 | Repeated `POST jobs` | Web | edit | `ProcessingWorkbenchPage.tsx:259` | Same form | Sequential, stoppable; an uncertain row blocks the rest | Export to `processing-batch.json` | `processing-batch.test.ts` | Web IMPLEMENTED · Desktop HOST UNSUPPORTED |
| Toolbox (search, favourites, recent) | SPEC 089 FR-009 | `GET …/processing/algorithms` (`processing.rs:31`) | Web | Read | `LiveApp.tsx:1061`, `processing/ProcessingToolbox.tsx` | n/a | n/a | n/a | `processing-toolbox-registry.test.ts` | Web IMPLEMENTED · Desktop HOST UNSUPPORTED (Desktop uses the dock select) |
| Processing Modeler | SPEC 089 FR-009 | `…/processing/models` (`apps/api-rust/src/processing_models.rs:28-32`) + jobs | Web | edit | `processing/ProcessingModeler.tsx`, `MODELER` | All 31 tools + raster nodes (`ProcessingModeler.tsx:8,116`) | Sequential run with per-step status | Layers per step | `modeler-smoke.mjs` (mocked), `model-run-journal.test.ts` | Web IMPLEMENTED · Desktop HOST UNSUPPORTED |

### 1.3 PR #216: the 23 new tools, checked one by one

For every row:
- **Form.** Web renders the generic parameter loop (`ProcessingWorkbenchPage.tsx:243`). GPKG renders `ProcessingPanel.tsx:148-157`.
- **Parameters.** Both hosts check them with `analysisParameters` (`processing-request.ts:50`), and the server or IPC checks them again with `ovg_processing::registry::validate_algorithm_parameters`.
- **Execution.** Web runs a `POST jobs` job (PostGIS SQL or shared `sample_analysis`). GPKG runs `local_processing::execute` (`:187`) in EPSG:4326, so distances are in degrees and the UI says so (`ProcessingPanel.tsx:148`).
- **Result.** Web publishes a job output layer. GPKG returns a preview, then publishes a new layer with the Web output schema (`local_processing.rs:217-255`).
- **Desktop test.** Each tool has a case in `local_processing.rs:399` (all 23 run through `execute`, with preview and mutations).

| id | alias | Overlay (B) | Parameters | Web form | GPKG form | Web exec + result | GPKG exec + result |
|---|---|---|---|---|---|---|---|
| symmetric_difference | SYMDIFF | Polygon | none | ✓ | ✓ | ✓ | ✓ |
| merge_layers | MERGELAYERS | same family | none | ✓ | ✓ | ✓ | ✓ |
| centroids | CENTROIDS | none | none | ✓ | ✓ | ✓ | ✓ (keeps source attributes) |
| convex_hull | CONVEXHULL | none | none | ✓ | ✓ | ✓ | ✓ |
| simplify | SIMPLIFYLAYER | none | tolerance | ✓ | ✓ (degrees) | ✓ | ✓ |
| smooth | SMOOTH | none | iterations 1–5 | ✓ | ✓ | ✓ | ✓ |
| densify | DENSIFY | none | max_segment_length | ✓ | ✓ (degrees) | ✓ | ✓ |
| line_intersections | LINEINTERSECT | LineString | none | ✓ | ✓ | ✓ | ✓ |
| count_points_in_polygon | COUNTPOINTS | Point | none | ✓ | ✓ | ✓ | ✓ |
| nearest_neighbour | NEARESTJOIN | any | none | ✓ | ✓ | ✓ | ✓ |
| points_along_lines | POINTSALONG | none | distance | ✓ | ✓ (degrees) | ✓ | ✓ |
| locate_points_on_lines | LOCATEALONG | LineString | none | ✓ | ✓ | ✓ | ✓ |
| dbscan | DBSCAN | none | eps, min_points | ✓ | ✓ (eps in degrees) | ✓ | ✓ |
| kmeans | KMEANS | none | clusters | ✓ | ✓ | ✓ | ✓ |
| voronoi | VORONOI | none | buffer_percent | ✓ | ✓ | ✓ | ✓ |
| delaunay | DELAUNAY | none | none | ✓ | ✓ | ✓ | ✓ |
| distance_matrix | DISTMATRIX | Point | max_targets | ✓ | ✓ | ✓ | ✓ |
| hotspot | HOTSPOT | none | field (numeric), weights, distance (nullable), neighbours | ✓ field select | ⚠ field is free text | ✓ | ✓ |
| kde_heatmap | HEATMAP | none | radius, cell_size | ✓ | ✓ (degrees) | ✓ | ✓ |
| idw | IDW | none | field (numeric), cell_size, power | ✓ field select | ⚠ field is free text | ✓ | ✓ |
| kriging | KRIGING | none | field (numeric), cell_size | ✓ field select | ⚠ field is free text | ✓ | ✓ |
| split_by_attribute | SPLITLAYER | none | field, value (text) | ✓ field select | ⚠ field is free text | ✓ | ✓ |
| topology_check | TOPOCHECK | none | none | ✓ | ✓ | ✓ | ✓ |

Result: 23/23 have a form, parameters, execution and a result on Web and on Desktop-GPKG. They are not implemented on Desktop-Unified.

The two hosts have different limits. Web allows up to 5000 features (kriging: 256 samples; SPEC 095 FR-010). GPKG allows at most 128 features per side (`local_processing.rs:12`), picked by hand or "Thêm cả lớp" (add the whole layer).

## 2. Raster and terrain (SPEC 087, Web only by its goal statement)

Desktop has no raster or terrain analysis IPC. Desktop raster support is viewing only: local TIFF/MBTiles through `unified_render_raster` (`desktop.ts:362`, `UnifiedWorkbench.tsx:181`), remote COG (`RemoteTiffPanel.tsx`), MBTiles (`LocalWorkbench.tsx:462,668`) and band statistics through `native_raster_preview` (`desktop.ts:279`, `UnifiedWorkbench.tsx:472`). Photogrammetry DSM/DTM/contours belong to the SPEC 097 photo pipeline, not to this domain.

Shared Web gates:
- Reading needs `spatialRead`. `raster_policy.rs` uses `ProjectReadPolicy::Unrestricted`, so GIS-scoped actors are refused.
- Stored methods need `raster.canWrite`, which means project edit, CSRF and quota.
- Commands are listed in `LiveApp.tsx:674` and mounted in `LiveApp.tsx:1069`.

| Capability | SPEC / id | API route (file:line) | Hosts | UI entry | Form / params | Execution, progress, cancel | Output | Tests | STATUS |
|---|---|---|---|---|---|---|---|---|---|
| Raster catalog: list, tiles (pyramid), COG download, delete | FR-012 | `GET/DELETE …/raster/layers…`, `/tiles/{z}/{x}/{y}`, `/file` (`apps/api-rust/src/raster_policy.rs:24-37`); tile cap 1024 (`raster_compute.rs:37`) | Web | Layer tree `RasterLayerList`, `raster/ProjectRaster.tsx:27-31`, `SpatialWorkspace.tsx:159` | Display props (opacity, resampling, contrast) | n/a | Map layer and `.tif` download | `crates/ovg-raster-worker/tests/persistent.rs:53` (asserts COG layout and tiles); smokes `professional-smoke.mjs`, `qgis-parity-output-smoke.mjs` (mocked) | Web IMPLEMENTED · Desktop: viewing only, analysis HOST UNSUPPORTED |
| Quick preview (band, NDVI, NDWI, NDBI, hillshade) | E09 | `POST …/raster/analyze` (`raster_compute.rs:44`) | Web | `RASTER`, `NDVI`, `NDWI`, `NDBI`, `HILLSHADE` → `RasterWorkbench` (`raster/RasterWorkbench.tsx:115`) | Slots A/B/C (upload or stored), band numbers | Request is abortable | Temporary PNG overlay plus statistics | `ovg-raster-worker/tests/analyze.rs` (4 tests) | Web IMPLEMENTED |
| Raster Calculator | FR-013 | `POST …/raster/layers` with method `calculator` (`raster_compute.rs:46`, `raster_policy.rs:309-333`) | Web | `RASTERCALC` | Formula with A and B (`RasterWorkbench.tsx:19`) | Synchronous, abortable | Stored COG layer | `persistent.rs:53` (`calculator`) | Web IMPLEMENTED · Desktop HOST UNSUPPORTED |
| RGB composite | — | Same route, method `rgb` | Web | `RGB` | 3 slots and bands | Same | COG | `persistent.rs:53` (`rgb`) | Web IMPLEMENTED · Desktop HOST UNSUPPORTED |
| Raster clip | — | Same route, method `clip` | Web | `RASTERCLIP` | Clip polygon taken from the selection | Same | COG | No worker test for `clip` was found in `crates/ovg-raster-worker/tests` | Web IMPLEMENTED · Desktop HOST UNSUPPORTED |
| Other store methods: change, mosaic, resample, reclassify, rasterize, interpolate (IDW/TIN), stored indices | FR-009, FR-010 | Same route | Web | `CHANGE`, `MOSAIC`, `RESAMPLE`, `RECLASS`, `RASTERIZE`, `DEMPOINTS` | `ParamFields` (`RasterWorkbench.tsx:53-60`), `raster-params.ts` | Same | COG | `persistent.rs:53`; `terrain_store.rs:455,477`; `raster-params.test.ts` | Web IMPLEMENTED · Desktop HOST UNSUPPORTED |
| Raster reproject (warp) | FR-002 | Same route, method `reproject` | Web | `RASTERWARP` | EPSG target from `TARGET_CRS` and resampling | Same | COG | `terrain_store.rs:216` | Web IMPLEMENTED · Desktop HOST UNSUPPORTED |
| DEM derivatives: slope, aspect, hillshade (sun parameters), curvature | FR-003, FR-004 | Same route | Web | `SLOPE`, `ASPECT`, `HILLSHADE`, `CURVATURE` | Sun azimuth and altitude | Same | COG | `terrain_store.rs:256,300` | Web IMPLEMENTED · Desktop HOST UNSUPPORTED |
| Hydrology: flow direction, flow accumulation, watershed | FR-006 | Same route | Web | `FLOWDIR`, `FLOWACC`, `WATERSHED` | Pour point (or "use map centre") | Same | COG | `terrain_store.rs` (watershed and flow cases) | Web IMPLEMENTED · Desktop HOST UNSUPPORTED |
| Viewshed; cut/fill volume | FR-005, FR-007 | Same route | Web | `VIEWSHED`, `CUTFILL` | Observer point and heights; second DEM or level | Same | COG; volumes in layer info | `terrain_store.rs:380,410` | Web IMPLEMENTED · Desktop HOST UNSUPPORTED |
| Reports: profile, contour, zonal, streams, polygonize | FR-006, FR-008, FR-010 | `POST …/raster/reports` (`raster_compute.rs:47,898-927`) | Web | `PROFILE`, `CONTOUR`, `ZONAL`, `STREAMS`, `POLYGONIZE` → `raster/RasterReportWorkbench.tsx` | Line or zones from the selection; interval, step, minimum area | Abortable (`AbortController`) | Chart and CSV, GeoJSON overlay. Polygonize can be imported as a layer (`onImport`, `LiveApp.tsx:1069`) | `terrain_store.rs:548`, `contour.rs`, `zonal.rs` | Web IMPLEMENTED · Desktop HOST UNSUPPORTED |
| Terrain engineering preview (DEM/TIN) | SPEC 083/087 | `POST …/raster/layers/{id}/terrain-preview` (`raster_compute.rs:48-51`) | Web | `TERRAIN` → `TerrainEngineering.tsx:47,100` | DEM pick, vertical reference | Abortable | Preview mesh | `terrain_cli.rs`; `terrain-engineering-smoke.mjs` (mocked) | Web IMPLEMENTED · Desktop HOST UNSUPPORTED |
| Georeferencing (affine, polynomial, TPS) | FR-011 | `POST …/raster/georeference` (`raster_compute.rs:45`) | Web | `GEOREF` → `georeference/GeoreferenceWorkbench.tsx:43` | GCP table, model, CRS | Synchronous | Residuals, then a stored raster | `georef_solve.rs`, `georef_preview.rs`, `georeference-contract.test.ts` | Web IMPLEMENTED · Desktop HOST UNSUPPORTED |

## 3. CRS and VN-2000 (SPEC 086)

| Capability | SPEC | API / IPC (file:line) | Hosts | Gate | UI entry | Form | Output | Tests | STATUS |
|---|---|---|---|---|---|---|---|---|---|
| Import with source/storage CRS (VN-2000 zones with provinces) | FR-001, FR-004, FR-011 | Web: `…/imports/inspect`, `…/imports/confirm` (`apps/api-rust/src/transfers/mod.rs:131-132`). GPKG: `desktop_import_csv` with EPSG (`desktop.ts:215`). Unified: `unified_import_file` with EPSG (`desktop.ts:298`) | Web, Desktop | project edit / trusted window | Web: `LiveApp.tsx:1174-1179` (`EXCHANGE_CRS`). Desktop: `LocalWorkbench.tsx:682` | CRS select | Storage CRS recorded with the job | `crates/ovg-storage/tests/postgis_transform.rs`, `crs_controls.rs`, `crs-display.test.mjs`, `tests/rust-parity/vn2000_differential.sql` | Web IMPLEMENTED · Desktop IMPLEMENTED (stored in WGS84 only) |
| Export with CRS | FR-007 | Web: `…/exports/preview`, `…/exports/confirm` (`transfers/mod.rs:133-134`). Unified: `unified_export_file` with EPSG (`desktop.ts:299`) | Web, Unified | — | `transfer/ExportDialog.tsx` (`EXCHANGE_CRS`) | CRS select | File with `.prj`/`srs` | `export-formats.test.mjs` | Web IMPLEMENTED · Desktop IMPLEMENTED |
| VN-2000 native editing by coordinates | FR-010 | Changesets with `acknowledge_native_crs` (`crates/ovg-storage/src/editing/mod.rs:1459-1479`) | Web | Unrestricted edit | `EditingWorkbenchPage.tsx:304` (`NativeGeometryEditor`); `NativeVn2000Editor` (`ProcessingWorkbenchPage.tsx:198`) | Easting/northing entry | Commit | `spec085_*` storage tests (partial) | Web IMPLEMENTED |
| VN-2000 map sketch editing ("sketches converted to the layer CRS") | FR-010 | No conversion route. Map tools are limited to 4326 (`CoreMapTools.tsx:56`). Server requires native XY (`editing/mod.rs:1469-1474`) | — | — | — | — | — | — | Web BLOCKED (the SPEC 086 owner must choose between server-side conversion and an approved client kernel) · Desktop HOST UNSUPPORTED (WGS84 store) |
| Display CRS (status bar, VN-2000 TM-3 zones) | Spec 058 | Client only (`crs-display.ts`) | Web | — | `QgisWorkspace.tsx:274` (`ovg:open-crs`), `CRS` command | Picker | Status-bar coordinates | `crs-display.test.mjs`, `ui/shared-crs.test.ts` | Web IMPLEMENTED |
| Server CRS registry with approved transformation edges | FR-001, FR-002 | `GET …/spatial/crs-profiles` (`apps/api-rust/src/catalog.rs:39-42`); SDK `listSpatialCrsProfiles` (`packages/client-sdk/src/spatial.ts:220`). Also `GET /api/v1/crs` (`apps/api-rust/src/routes.rs:23,156`) | Web | Read | **None.** The UI uses static mirrors: `reprojectTargets` (`processing-request.ts:62-67`) and `EXCHANGE_CRS` | — | — | — | Web **UI MISSING** |
| Desktop coordinate transform (PROJ / portable kernel) | FR-009 | `native_proj` (`desktop.ts:277`), `unified_portable_transform` (`desktop.ts:294`). `desktop_start_transform` is only a fixed 4326→3857 probe (`DesktopEntry.tsx:121`), so it is internal | Desktop-Unified | `native.ogr_linked` | `UnifiedWorkbench.tsx:471` (EPSG fields and an XY JSON textarea; diagnostic style) | Raw EPSG and JSON | JSON output | `crates/ovg-spatial/src/transform.rs` unit tests | Desktop IMPLEMENTED |
| Analysis on extended VN-2000 layers | FR-001 | Server refuses anything except reproject (`processing_jobs.rs:722-727`); the UI mirrors this (`processing-request.ts:82`) | Web | Designed gate | — | — | Clear message | `processing-request.test.ts:74` | Gate, not counted |

## 4. Domains, subtypes, attribute rules, expressions, field calculator (SPEC 092)

| Capability | SPEC | API (file:line) | Hosts | Gate | UI entry | Form | Execution | Output / errors | Tests | STATUS |
|---|---|---|---|---|---|---|---|---|---|---|
| Rules document: domains, subtypes, constraint/calculation rules, topology rules | FR-001…FR-007, FR-013 | `GET/PUT …/editing/data-rules` (`apps/api-rust/src/editing.rs:61`, handlers `:370,385`) | Web | GET: read. PUT: CSRF (`editing.rs:396`) + `Permission::Manage` (`crates/ovg-storage/src/editing/rules.rs:872`) | Layer Properties → "Quy tắc dữ liệu" (`CoreMapTools.tsx:199` → `attributes/DataRulesPanel.tsx:7,99`) | Editors with `expressionProblem` checks | Revisioned PUT | 422 or 409 `DATA_RULES_STALE` shown | `crates/ovg-storage/tests/spec092_data_rules.rs` (CI `spec092-data-rules.yml`), `attributes/data-rules.test.ts` | Web IMPLEMENTED · Desktop HOST UNSUPPORTED |
| Rule violation listing | FR-010 | `GET …/sources/{id}/rule-violations` (`editing.rs:65`) | Web | read | `DataRulesPanel.tsx:94` | — | GET | List of up to 500 items, truncation flag | `spec092_data_rules.rs` | Web IMPLEMENTED · Desktop HOST UNSUPPORTED |
| Topology rule errors | FR-013 | `GET …/sources/{id}/topology-errors` (`editing.rs:73`) | Web | read | `DataRulesPanel.tsx:52` | `TOPOLOGY_KINDS` | GET, pinned to `content_revision` | Report | `spec092_data_rules.rs` | Web IMPLEMENTED · Desktop: HOST UNSUPPORTED (the `topology_check` tool covers part of this) |
| Attribute form domains and subtype defaults | FR-011 | Reads the rules document | Web | — | `attributes/AttributeFormFields.tsx:6-7` | Coded select, range hints | Client side, enforced again on commit | Flags out-of-domain values | `data-rules.test.ts` | Web IMPLEMENTED · Desktop HOST UNSUPPORTED |
| Server field calculation (dry run, filter) | FR-012 | `POST …/sources/{id}/field-calculation` (`editing.rs:69`, handler `:438`, CSRF) | Web | project edit | Advanced editor bulk mode → `ServerFieldCalculator` (`editing/AdvancedEditor.tsx:182`; `attributes/ServerFieldCalculator.tsx:20`) | Expression, filter, dry run | Server batch, up to 20,000 | Preview table, then commit | `spec092_data_rules.rs`, `field-calculation-plan.test.ts` | Web IMPLEMENTED · Desktop HOST UNSUPPORTED |
| Client field calculator | QGIS parity / SPEC 088 FR-020 | Web: changesets. Desktop: `desktop_update_attributes_batch` (`desktop.ts:204`) | Web, GPKG | edit | Web `CALC` command. Desktop: `LocalWorkbench.tsx:573` → `LocalAttributeTools` (`local-attribute-tools.ts:38`) | `planFieldCalculation` | Bounded batch with undo | Rows updated | `field-calculation-plan.test.ts`, `local-attribute-tools.test.ts` | Web IMPLEMENTED · GPKG IMPLEMENTED |
| Expression engine (TS and Rust) | FR-008 | Internal: `crates/ovg-core/src/expr.rs`, `symbology/label-expr.ts` | — | — | No button needed | — | — | — | `contracts/expressions/cases.json` via `expr.rs:1079` and `expression-contract.test.ts` | Internal (not counted) |
| Trace digitizing | FR-014 | Client only | Web | edit | `CoreMapTools.tsx:54` (`tracePath`, `packages/spatial-workspace/src/digitizing.ts:138`) | — | — | — | `editing/digitizing.test.ts:89` | Web IMPLEMENTED |

## 5. Status counts (one capability row × host)

Each row in sections 1–4 is counted once per host. The 23 analysis tools count as one row per host. Internal APIs and the extended-VN-2000 gate are not counted.

| Status | Web | Desktop (GPKG + Unified) | Total |
|---|---|---|---|
| VERIFIED | 0 | 0 | 0 |
| IMPLEMENTED | 31 | 8 | 39 |
| UI MISSING | 1 (CRS registry) | 0 | 1 |
| HOST UNSUPPORTED | 0 | 6 (job history/batch/toolbox/modeler, raster and terrain analysis, VN-2000 storage and sketching, data rules 092, the 23 tools + difference on Unified) | 6 |
| BLOCKED | 1 (VN-2000 map sketch) | 1 (Desktop reproject, SPEC 101 / ADR-016) | 2 |

Algorithm view: Web runs 31 of 31. Desktop-GPKG runs 30 of 31, plus reproject, which is BLOCKED under SPEC 101. Desktop-Unified runs 6 of 31.

The IPC wrapper diff (`generate_handler!` in `apps/desktop/src-tauri/src/main.rs:622` against `invoke("…")` strings in `apps/frontend/src`) found no unwrapped Tauri command. One wrapper is unused: `unifiedAssets.tiffTile` (`desktop.ts:368`). `renderRaster` replaced it, so it is internal dead code and not a gap.

## 6. Gaps

### UI MISSING

1. **CRS registry and approved transformation edges (Web).**
   - API: `GET /api/v1/organizations/{organization_id}/projects/{project_id}/spatial/crs-profiles` (`apps/api-rust/src/catalog.rs:39-42`).
   - SDK: `listSpatialCrsProfiles(client: ApiClient, organizationId: string, projectId: string): Promise<SpatialCrsRegistry>` (`packages/client-sdk/src/spatial.ts:220`). The schema has profiles and `transformations: TransformationProfile[]` (`packages/client-sdk/src/generated/spatial-catalog.ts:154,241`).
   - Where it belongs: the Reproject target select in `ProcessingWorkbenchPanel` (`apps/frontend/src/workbenches/features/platform/ProcessingWorkbenchPage.tsx:116,234`), which today uses the hard-coded `reprojectTargets` (`processing-request.ts:62-67`). The import storage-CRS picker (`LiveApp.tsx:1179`) is a second place.
   - Smallest wiring: one `useQuery(["r008",org,pid,"crs"], ()=>listSpatialCrsProfiles(...))` in `ProcessingWorkbenchPanel`. Keep only the `reprojectTargets(code)` entries that have an approved edge from the stored CRS, and show the edge's operation and accuracy in the option label. If the query fails, keep the static list. No backend change.
   - `GET /api/v1/crs` (`routes.rs:23`) is the public, unscoped registry. It is internal and needs no button.

### Form-quality gaps inside IMPLEMENTED rows (existing panel and IPC only)

2. **Desktop-GPKG field parameters are free text.** This affects hotspot, idw, kriging and split_by_attribute (`apps/frontend/src/desktop/ProcessingPanel.tsx:154-156`). Web shows a field select (`ProcessingWorkbenchPage.tsx:243`).
   - Smallest wiring: `DesktopProject.tsx:294` passes the active layer's field keys, which `desktop.attributeSchema(handle)` already returns (`desktop.ts:165`), as a new `fields?: string[]` prop. `ProcessingPanel` then renders a `<select>` when `p.kind==="field"||"numeric_field"`.
   - Caveat: set A can mix layers, so the list should come from the layer of the first A ref.
3. **The Web Processing Toolbox lists only the vector registry.** About 30 raster and terrain commands in the "Raster" menu (`host-menu.tsx:8`) do not appear in the Toolbox search or favourites, because `processingToolboxEntries` keeps only server-registry vector ids (`processing/processing-toolbox-registry.ts:237-258`). They are still reachable from the menu and command search. This is low value. Fixing it would mean adding raster aliases with a client descriptor in `processing-toolbox-registry.ts`, which is a design decision for the SPEC 089 owner, not plain wiring.

### BLOCKED (needs a backend or IPC change; owner named)

4. **Desktop-Unified analysis tools.** `w3_geometry::registry` (`apps/desktop/src-tauri/src/processing/w3_geometry.rs:24-32`) and `Request` expose 6 ops. The 23 SPEC 089/095 tools and `difference` need an IPC/engine extension like `local_processing.rs`. Owner: SPEC 088 / Unified Store.
5. **VN-2000 map sketch editing (Web).** Map edit tools require stored CRS 4326 (`CoreMapTools.tsx:56`). Commits to extended VN-2000 layers require native XY plus `acknowledge_native_crs` (`crates/ovg-storage/src/editing/mod.rs:1462-1474`). SPEC 086 FR-010 needs either server-side 4326→native conversion on commit or an approved client transform. Owner: SPEC 086.
6. **Desktop reproject.** `CANONICAL_WGS84_STORAGE` (`local_processing.rs:118`). Owner: SPEC 101 / ADR-016, unapproved and with a separate owner. Not a gap in this audit.
7. **Desktop processing progress.** The engine progress callback is discarded (`local_processing.rs:175-178`, `|_| {}`). The UI only shows busy and cancel. A progress event needs an IPC change. Owner: SPEC 088. Low value because runs are bounded to 128 features per side.
8. **Desktop data rules (SPEC 092 FR-001…FR-013).** There is no local-store rules model or IPC. Needs a store change and new commands. Owners: SPEC 092 / 088. Mobile is explicitly out of scope in SPEC 092. Desktop is not mentioned there.
9. **Desktop raster and terrain analysis.** SPEC 087 is defined for the Web pipeline (`ovg-raster-worker` behind `apps/api-rust`). There is no Desktop IPC. Owner: SPEC 087 / 088 if parity is wanted.

### Test gap (all hosts)

No test drives the UI against a real backend or IPC, so VERIFIED is 0. None of the 23 analysis tools has a UI smoke test on either host. Existing smokes mock `/api/v1` and cover only buffer/clip/dissolve (`apps/frontend/single-frontend-processing-smoke.mjs`) and RASTERCALC/RGB/RASTERCLIP (`apps/frontend/professional-smoke.mjs`).
