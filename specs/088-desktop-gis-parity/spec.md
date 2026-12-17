# SPEC 088 — Desktop GIS parity with Web

**Status:** Superseded. PR #248 (merged 2026-12-12, 19284f15) removed `apps/desktop` and the shared React frontend, so nothing here has a host left. Desktop GIS now belongs to OpenViet-Framework SPEC 029 (Desktop GIS and QGIS parity), 113 (offline project store) and 114 (unified local-first); that desktop is a Tauri shell around the same web bundle. No tasks are kept here. SPEC 088 behaviour still wanted must be restated in those specs.
**Amended 2026-12-07 by [SPEC 101](../101-desktop-reproject-layer/spec.md):** these parts are superseded: FR-004 (reproject disabled on the WGS84 store), the reproject clause of SC-001, and the first out-of-scope line (non-WGS84 coordinates in GeoPackage projects). Desktop layers get a per-layer storage CRS ([ADR-016](../../docs/adr/ADR-016-desktop-layer-crs.md)). They stay in force until SPEC 101 is delivered.
**Owner goal:** Desktop (Tauri, GeoPackage projects) and Web offer the same everyday GIS capabilities.
**Constraint:** one frontend. Desktop reuses the Web React components and TypeScript modules; no forked copy.

## Scope

Desktop GIS mode opens a GeoPackage project (`DesktopProject` → `LocalWorkbench`, `desktop_*` commands).
Every capability below is wired UI → typed Tauri command (`platform/desktop.ts`) → bounded Rust → store, with unit tests.

## Workflows

1. Run a processing algorithm on features of one or more project layers and save the result as a new layer.
2. Style a layer as single, categorized, graduated or rule-based, with labels, and keep the style in the project.
3. Query the attribute table, calculate a field, read statistics and join a table.
4. Rename or delete a project layer after confirmation.
5. Design a print layout and save the PDF to a chosen path.
6. Measure, split/merge lines and review topology on the active layer.
7. Save, open and delete view bookmarks in the project.

## Functional requirements

- **FR-001** GIS projects run the eight shared registry algorithms (buffer, clip, dissolve, difference, intersection, union, reproject, spatial_join) through `ovg_mobile_engine::processing::run` with inputs from `LocalStore::processing_inputs`.
- **FR-002** Inputs are bounded by the shared engine (≤128 features per side), not by the old 16-feature cap. The user can add a whole active layer to A or B.
- **FR-003** Publishing writes all result rows atomically into a new project layer; sources are never modified. Preview never writes.
- **FR-004** An algorithm the canonical WGS84 store cannot persist is listed as disabled with a reason, never silently degraded.
- **FR-005** `ProcessingPanel` serves both the GIS and the advanced store through one backend adapter.
- **FR-010** Project state persists an optional per-layer style document (Web `LayerView`), bounded in size. Old project files without it load unchanged (migration-safe default).
- **FR-011** The active layer renders categorized, graduated and rule-based colors and labels with the Web symbology modules, using only the attribute fields the style needs.
- **FR-020** The attribute table supports the Web filter/query, field calculator, statistics and table join modules, writing through bounded native batches with undo.
- **FR-030** A layer can be renamed or deleted after confirmation. Delete never removes the default layer or an open layer.
- **FR-040** The Web layout designer renders the PDF; a command saves the PDF bytes to a path chosen in the native dialog, never overwriting a file.
- **FR-050** Measure, split/merge and topology review reuse the Web geometry modules.
- **FR-060** Bookmarks are stored in project state with name and view, bounded in count.

## Success criteria

- **SC-001** Each of the seven algorithms the WGS84 store can persist previews and publishes a new layer in a Rust test; reproject reports its reason.
- **SC-002** A project-state file written before this SPEC loads and saves again without loss.
- **SC-003** Every new Tauri command is typed in `desktop.ts`, registered in `generate_handler` and rejects oversized input.
- **SC-004** Focused CI (rustfmt, changed Rust packages, web typecheck and unit tests) and the SPEC 074 Wave 1 desktop workflow (compiles and tests `src-tauri`) are green.

## Out of scope

- Storing non-WGS84 coordinates in GeoPackage projects.
- Unbounded whole-dataset processing beyond the shared engine limits.
- Cloud sync, collaboration and server-side processing jobs.
