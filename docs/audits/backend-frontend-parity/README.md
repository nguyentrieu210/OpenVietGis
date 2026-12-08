# Backend–Frontend parity (PR #215, owner directive 2026-12-06 18:52)

This is a read-only audit of the current code on `feat/frontend-rebuild-20261206` at `a95de648` (with main merged at `519c5379`). It checks every user-facing backend capability against the shared React frontend, host by host:
- Web: `apps/api-rust` on PostGIS.
- Desktop GeoPackage: `DesktopProject`.
- Desktop Unified Store: `UnifiedWorkbench`.
- Mobile Flutter: only noted where obvious.

Each row cites file:line. The detailed tables are in two files:

- [A — Vector processing, Raster/Terrain, CRS/VN-2000, data rules, expressions](A-vector-raster-crs-rules.md)
- [B — Layers/symbology, import/export and formats, tiles, OGC, 3D, identity, offline/rebase, QGIS connector, collaboration, plugins, AI, Flycam](B-data-services-flycam.md)

## Status

| Status | A | B | Meaning |
|---|---|---|---|
| VERIFIED | 0 | 3 | A UI test drives the real backend or IPC. In B: Rauthy web sign-in, offline field packages, and the Flycam accuracy report reopened through native IPC. |
| IMPLEMENTED | 39 | 47 | The UI path is wired. Tests use mocked `/api/v1` or fixture IPC; backend tests do not go through the UI. |
| UI MISSING | 1 | 6 | A stable API or IPC exists, but there is no UI path. |
| HOST UNSUPPORTED | 6 | — | The capability is not offered on that host. |
| BLOCKED | 2 | 4 | Needs a flag, provider, backend or packaging change. Named owner below. |
| INTERNAL / no UI needed | — | 6 | Engine capability with no user action, e.g. GeoArrow viewport or MLT tiles. |

We do not claim 100%. Nearly every row is IMPLEMENTED rather than VERIFIED, because browser smoke tests mock the API. Closing that gap needs UI tests against a real API/PostGIS, or packaged-host tests. That is qualification-pipeline work, not something this PR changes.

## Algorithm coverage

The registry is `crates/ovg-processing/src/registry.rs`, with 31 algorithms.

| Host | Runs | Notes |
|---|---|---|
| Web | 31 / 31 | |
| Desktop GeoPackage | 30 / 31 | Reproject is refused (`CANONICAL_WGS84_STORAGE`). It belongs to SPEC 101 / ADR-016, which has a separate owner and is unapproved. |
| Desktop Unified Store | 6 | buffer, clip, union, intersect, dissolve, spatial join. |

All 23 analysis forms from #216 have a form, parameters, execution and a result on Web and Desktop GeoPackage. Desktop works in degrees and allows at most 128 features per side.

## UI gaps

Gaps are ranked by user value. Each is wired only through existing registries and panels, with no backend change.

| # | Gap | API / IPC | Belongs in | Status in this PR |
|---|---|---|---|---|
| 1 | Editing branches: draft, compare, rebase, review, merge, close (Web) | `editing.rs:82-130`; SDK `collaboration-lifecycle.ts:83-204` | `CollaborationWorkbenchPanel.tsx` | Open. Rebase-on-commit stays BLOCKED behind `spec085-rebase-candidate`. |
| 2 | Server CRS registry (approved transformation edges) | `GET …/spatial/crs-profiles`; SDK `listSpatialCrsProfiles` | Reproject target list (`ProcessingWorkbenchPage.tsx`), import CRS picker | **Wired (Web Reproject):** each target shows the registry CRS name and, when the server lists an approved direct edge, its method and tolerance (`crsTargetLabel`, unit-tested). The static list is still the fallback. Targets are not filtered: the registry covers 6 codes, while the engine also accepts the native VN-2000 zones. The import CRS picker is still open. |
| 3 | Unlink an identity | `DELETE /me/identity-links`; SDK `unlinkIdentity` | `AccountMenu.tsx` | Open |
| 4 | Revoke an offline package | `POST …/field/packages/{id}/revoke` | `OfflineFieldPage.tsx` (needs an SDK function) | Open |
| 5 | Marketplace server search | `searchMarketplace(V2)` | `ExternalPluginHub.tsx` | Open |
| 6 | Desktop processing field picker for hotspot, IDW, kriging and split-by-attribute | existing `desktop.attributeSchema` | `ProcessingPanel.tsx` | Hand-off: the file has another owner and is outside this PR |
| 7 | Import delegations (staged consent only) | `transfers.ts:201-208` | `TransferQueue.tsx` | Low value |
| 8 | Flycam inspect before import | `desktop_photo_inspect` | `PhotoWorkspacePanel.tsx` | Low value: staging already reports the inventory |

## Blocked, by owner

- **VN-2000 map sketching** (SPEC 086 owner). Edit tools only work on WGS84 layers, and the server requires native E/N. Needs server-side conversion or an approved client transform.
- **Unified Store analysis tools and Desktop data rules** (SPEC 088 / SPEC 092, Unified Store owner). Needs IPC.
- **Desktop reproject** (SPEC 101 / ADR-016 owner).
- **Desktop layout designer storage** (SPEC 093 FR-015). There is no IPC to store a layout.
- **Desktop sign-in and managed online workbench**. Needs the `desktop-auth-candidate` flag and the `managed-candidate` build. `Capabilities.managed` is false.
- **Desktop GDAL/OGR import and remote COG/COPC**. The `native-ogr`, `remote-range` and `remote-copc` features are not in the default build (packaging owner).
- **Flycam dense cloud, products and mesh on Windows**. Linux CUDA only (`PHOTO_DENSE_UNSUPPORTED_PLATFORM`). Windows gets CPU sparse alignment and the quick orthomosaic. There is also no packaged installer that bundles `photo-windows-cpu-preview` together with the OpenVietCAD sidecar (packaging owner).
- **Textured mesh from an optimised camera run**. The backend refuses with `PHOTO_MODEL_REQUIRES_GCP_ALIGNMENT`.

Feature flags were not changed, and no backend, IPC or OpenVietCAD code was touched.
