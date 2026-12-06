# ADR-016: Per-layer storage CRS in Desktop GeoPackage projects
**Status**: Accepted (owner, 2026-12-07) | **Date**: 2026-12-07 | **Spec**: [SPEC 101](../../specs/101-desktop-reproject-layer/spec.md)

## Context
Desktop GIS projects store each layer as its own `layers/<uuid>/workspace.gpkg`, with one `features` table and a `layer.json` sidecar (`apps/desktop/src-tauri/src/host.rs`).

`ovg-local-storage`, which Mobile shares, accepts only EPSG:4326. These parts all assume degrees:
- the GPKG header codec;
- the `ST_MinX…` functions behind the R-tree triggers;
- the seeded `gpkg_spatial_ref_sys`;
- viewport queries, snapping and export;
- the shared engine, `ovg-mobile-engine`.

For this reason SPEC 088 disables Reproject with `CANONICAL_WGS84_STORAGE`.

The owner asked for a Reproject Layer that matches QGIS (SPEC 101). No ADR fixes the Desktop storage CRS. Constitution IV requires the source, storage and display CRS to be explicit, and the ROADMAP does not choose a storage CRS itself.

## Decision
1. **One CRS per layer.** Each Desktop layer has exactly one storage CRS from the SPEC 086 exchange set, including WGS 84 UTM 48N/49N (SPEC 101 FR-001). It is recorded in the layer's GPKG (`gpkg_geometry_columns.srs_id` plus a `gpkg_spatial_ref_sys` definition) and in `layer.json`. The GPKG is the authority; a mismatch fails the integrity check.
2. **4326 stays the default.** Layer creation, import, every existing file and every Mobile store use EPSG:4326. A store opened without an explicit CRS is 4326.
3. **The store follows the layer CRS.** `ovg-local-storage` takes the layer CRS when it opens a store. The codec writes and checks that SRID. Coordinate-range checks and the R-tree functions use the CRS's valid extent instead of ±180/±90.
4. **Transforms happen only at the boundaries.** All of them go through `ovg-spatial::transform_national` (the SPEC 086 routes):
   - map tiles and viewport: layer CRS → 4326/3857;
   - edits: map → layer CRS;
   - processing overlays: overlay → main input CRS;
   - export: layer CRS → the chosen CRS.

   Stored geometry is never silently re-transformed.
5. **Older builds refuse new files.** A layer file in a non-4326 CRS gets a new store schema version, so a previous build refuses it (`open` already rejects unknown versions). Layers in 4326 keep the current version, so projects with only 4326 layers stay readable by the previous release.
6. **Reproject streams.** It reads and writes in bounded batches, outside the 128-feature shared-engine path, and publishes atomically like other results.

## Alternatives considered
- **Keep 4326 storage and declare a display CRS per layer (metadata only).** This is the smallest change, but it is not QGIS semantics:
  - edits, measurements and exports would be converted on every read;
  - straight segments would stay straight in degrees;
  - the stored coordinates would not be the ones the user asked for.

  Rejected as a hidden conversion (Constitution IV).
- **Reproject only to a file (export).** Export with a target CRS covers this, but it does not give a project layer. Rejected: it is not the requested workflow.
- **One CRS for the whole project.** Rendering would be simpler, but mixing VN-2000 zones or adding 4326 imports would force conversions. Rejected.

## Consequences
- Every subsystem SPEC 101 lists must use the layer CRS: render, edit, snap, processing, import/export, backup/restore, integrity and unified migration. The SPEC 101 success criteria and the existing 4326 suites guard against regressions.
- Rendering a non-4326 layer costs a transform per vertex; SPEC 101 SC-008 sets the budget.
- Mobile behaviour and files are unchanged. The shared crate keeps the 4326 default and its tests.
- Recovery:
  - the same tool can reproject a non-4326 layer back to 4326;
  - the previous release refuses non-4326 layer files instead of misreading them;
  - backups keep the CRS.
- UTM 48N/49N becomes a storage CRS for Desktop project layers only (owner clarification, 2026-12-07). SPEC 086 FR-001 is amended for Desktop, and Web storage is unchanged.
