# SPEC 101 — Desktop Reproject Layer (QGIS parity)

**Status:** Accepted by the owner 2026-12-07 (spec, ADR-016, SC-008 budgets) and implemented in `#224`/`#229` (SC-008 met at `93af4091`, run 47787686919). Partly removed since 2026-12-12: `#248` (`f4b07bde`) deleted the Desktop host and frontend, and with them the Reproject tool and its tests (FR-003, FR-004, FR-009), the 31/31 registry and panel (FR-014), map display (FR-006), overlay CRS handling (FR-008), the export UI (FR-010) and the backup/restore checks (FR-011). On main `a1466a6b` only the storage and engine half remains (`ovg-local-storage`, `ovg-mobile-engine`): SC-002, SC-006, SC-009 (file refusal) and SC-010 pass in `spec073-wave1.yml` (run 49999575078, 2026-12-17). No host calls these crates; the host is an open owner decision ([tasks.md](tasks.md) T002). Not integrated.
**Parent:** ROADMAP R008 (Processing & Jobs) and R003 (CRS), Group A (SPEC 086 + 089 + 095). Owner exception to the 2026-12-06 scope lock, approved 2026-12-07 for this item only.
**Depends on:** SPEC 086 (national VN-2000 routes), SPEC 088 (Desktop GIS projects), SPEC 089/095 (shared registry, 31 tools), `#216` (Desktop local 30/31).
**Architecture:** [ADR-016 — Per-layer storage CRS in Desktop projects](../../docs/adr/ADR-016-desktop-layer-crs.md) (Accepted 2026-12-07).
**Amends:** SPEC 088 FR-004, the reproject clause of SPEC 088 SC-001 and its first out-of-scope line; SPEC 086 FR-001/SC-004 for Desktop layer storage only (adds 32648/32649).

## Clarifications
### Session 2026-12-07
- Q: May WGS 84 UTM 48N/49N (32648/32649) be a Desktop layer storage CRS, as in QGIS? → A: Yes, for Desktop project layers only. Web storage CRS (SPEC 086 FR-001) is unchanged.
- Q: Are ADR-016 and the SC-008 budgets approved? → A: Yes; ADR-016 is Accepted.

## Goal
Desktop runs Reproject the way QGIS runs Reproject Layer (`native:reprojectlayer`). The user picks a layer and a target CRS. The result is a new project layer whose coordinates are stored in that CRS. It shows on the map in place over the source, and its attributes are unchanged. Desktop local processing reaches 31/31 registry tools.

## Why it is disabled today
Every Desktop project layer is stored in EPSG:4326 (`ovg-local-storage`). So SPEC 088 FR-004 lists Reproject as disabled with `CANONICAL_WGS84_STORAGE` instead of silently degrading it. Delivering it means a layer can have its own storage CRS. Every Desktop read, render, edit, processing, export and backup path must then honour that CRS.

## User workflows
1. In a Desktop GIS project, open Processing → Reproject.
   - Choose a layer (whole layer or selection) and a target CRS: VN-2000 zones named by province, VN-2000 geographic, WGS 84 UTM 48N/49N, Web Mercator or WGS 84.
   - Preview, then publish. The new layer is named `<source> (EPSG:<code>)`.
2. See the new layer on the map over the source. Its properties, the attribute table, identify and measure show coordinates in the layer CRS.
3. Draw, reshape, split, merge and snap on the reprojected layer, with undo/redo.
4. Use the reprojected layer as input or overlay of the other 30 tools.
5. Export it to GeoPackage/Shapefile (the layer CRS by default) or GeoJSON (WGS 84).
6. Save, close, back up, restore and reopen the project.

## Functional requirements
- **FR-001** Desktop target CRS is the SPEC 086 exchange set: 4326, 3857, 4756, every VN-2000 zone in `NATIVE_VN2000_ZONES` and WGS 84 UTM 48N/49N (32648/32649). All of them are valid Desktop layer storage CRSs. Web storage is unchanged.
- **FR-002** Transformations use the shared `ovg-spatial` national routes (SPEC 086 FR-002/FR-003: EPSG:6960, area-of-use check on every vertex). No caller-supplied pipelines and no ballpark fallback.
- **FR-003** A run transforms every vertex of every selected feature. If any vertex falls outside the operation's area of use, or a geometry becomes invalid, the run is refused. The refusal names the error code and the feature, and nothing is published.
- **FR-004** Publishing creates one new layer atomically, and the source layer keeps its revision.
  - Same feature count and geometry types; attributes copied unchanged.
  - The layer records its storage CRS and provenance: source layer, source CRS, target CRS, operation id, method and stated accuracy. These are the fields Web records for a derived layer.
- **FR-005** Every Desktop layer has an explicit storage CRS. Existing layers and project files default to EPSG:4326, and open, save and back up unchanged.
- **FR-006** The map shows a non-4326 layer aligned with 4326 layers through the same national route. The CRS is never guessed.
- **FR-007** Editing converts map sketches to the layer CRS before validation and storage. Extents and snapping tolerances are checked in the layer CRS or in screen/metric units, never in degrees for a projected layer.
- **FR-008** The other 30 tools accept a non-4326 layer, following QGIS behaviour.
  - Overlay inputs in another CRS are first transformed to the main input's CRS.
  - Results are stored in the main input's CRS.
  - Distance parameters are in that CRS's units, and the panel names the unit.
- **FR-009** Reproject handles whole layers up to the v1.0 QA size (200 000 features) in bounded memory. It reports progress, can be cancelled, and never leaves a partial layer. The 128-feature shared-engine limit (SPEC 088 FR-002) does not apply to Reproject.
- **FR-010** Export defaults to the layer CRS. Every SPEC 086 exchange CRS stays available through the same routes, and GeoJSON stays WGS 84.
- **FR-011** Backup, restore, snapshot and integrity check keep and verify each layer's CRS. Moving a project that has a non-4326 layer to the unified store is refused with a clear reason, never converted silently.
- **FR-012** A Desktop build that predates this SPEC refuses a layer file stored in a non-4326 CRS with a clear error, without changing the file.
- **FR-013** Mobile is unchanged: the shared `ovg-local-storage` keeps EPSG:4326 as the only CRS for Mobile stores.
- **FR-014** One frontend: the Desktop processing panel offers Reproject with the shared target list (`REPROJECT_CRSS` plus 32648/32649 on Desktop) and province names, and the registry lists it as enabled.

## Success criteria
- **SC-001** `desktop_processing_registry` lists 31/31 tools as enabled.
- **SC-002** Reprojecting the SPEC 086 reference points from 4326 to each Desktop target CRS matches the recorded PostGIS/PROJ EPSG:6960 output within 1 cm. The round trip 4326 → target → 4326 returns within 1 cm.
- **SC-003** A Rust test shows a published layer has the same count, types and attributes as its source, records its CRS and provenance, and leaves the source revision unchanged.
- **SC-004** A feature with one vertex outside the EPSG:6960 area refuses the run, and no layer is created.
- **SC-005** On the map, a reprojected VN-2000 layer's vertices fall within 5 cm of the source layer's vertices (the SPEC 086 SC-007 display tolerance).
- **SC-006** A vertex drawn on a VN-2000 layer is stored in that CRS within 1 cm of the national route, and undo/redo restores it exactly.
- **SC-007** Buffer, clip and spatial join on a VN-2000 layer with a 4326 overlay produce VN-2000 results, with the buffer distance in metres.
- **SC-008** Measured on the GitHub Windows runner, reprojecting 200 000 parcel polygons:
  - finishes within 60 s;
  - adds at most 512 MiB of memory;
  - leaves no layer when cancelled.

  Viewport tiles of the same layer in VN-2000 take at most 1.5× the time of the 4326 layer. The plan records the baseline and may tighten these budgets.
- **SC-009** Old project files and backups:
  - A project file written before this SPEC opens, saves and backs up unchanged.
  - A project with a VN-2000 layer survives backup and restore.
  - A previous-release fixture refuses the VN-2000 layer file with the documented error.
- **SC-010** A reprojected layer exported to GeoPackage carries the right `gpkg_spatial_ref_sys` definition, and its coordinates equal the stored ones.
- **SC-011** Mobile FFI and Flutter tests pass unchanged.

## Accuracy statement
As in SPEC 086: national EPSG:6960 is accurate to about 1 m. This is not survey or cadastral accuracy.

## Out of scope
- Custom CRS definitions, PROJ strings, grid-based or local 7-parameter transforms and vertical datums (as in SPEC 086).
- Keeping the source CRS on import: imports still store EPSG:4326 (SPEC 091), and Reproject is the way to get a non-4326 layer.
- Per-layer CRS in the unified store or on Mobile.
- Changes to the Web reproject job (its target list stays evidence-limited).
- Raster reprojection.
