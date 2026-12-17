# OpenVietGIS specification index (SPEC 084–103)

**Backend distribution as of [42d8cb2](https://github.com/nguyentrieu210/OpenVietGis/tree/42d8cb201271a98587d03a38dd2e67d5a0589c30).** This repository ships the Rust GIS API, processing engines, PostGIS migrations and MCP services. The [web image](../infra/prod/Dockerfile.web) runs an [API proxy](../infra/prod/nginx.conf). It returns 404 at `/`. The [readiness check](../docs/QUICKSTART.md) at `/api/v1/ops/health/ready` verifies the backend only.

Use the proxy for OpenViet GIS Server. GIS Workbench requires a separate client serving the map and editing UI. The [last combined source](https://github.com/nguyentrieu210/OpenVietGis/tree/0c49d37605ae85cf94e8fbc891e78a1c77313043) is a historical reference. This distribution excludes the Web, Desktop and Flutter applications. SPEC 085 remains the architectural requirement for server integrations; SPEC 084's client requirements are superseded by OpenViet-Framework SPEC 006, 028 and 029.

## Historical integration record

The following table records work from the combined distribution. Validate each host separately against the intended release.

| SPEC | Title / Scope | Historical status | Link |
| --- | --- | --- | --- |
| **084** | Unified Frontend (Web + Desktop, Arco Design & Dockview) | Superseded: client now in OpenViet-Framework (SPEC 006, 028, 029) | [spec.md](084-product-architecture/spec.md) |
| **085** | Unified Rust Backend, Local-First Runtime & Identity (Rauthy; 4 candidate Cargo features opt-in) | Integrated | [spec.md](085-native-identity-kanidm/spec.md) |
| **086** | VN-2000 vector import, export, display and editing end to end | Integrated | [spec.md](086-vn2000-vector/spec.md) |
| **087** | Production raster and terrain analysis (`ovg-raster-worker`, `ovg-terrain`) | Integrated | [spec.md](087-raster-terrain/spec.md) |
| **088** | Desktop GIS parity with Web (unified frontend) | Superseded: desktop GIS now in OpenViet-Framework (SPEC 029, 113, 114) | [spec.md](088-desktop-gis-parity/spec.md) |
| **089** | Vector analysis toolbox (PostGIS on Web + `ovg-mobile-engine`) | Integrated (Desktop local: 31/31 ops; `reproject` via SPEC 101) | [spec.md](089-vector-analysis/spec.md) |
| **090** | OGC publishing (OGC API Features, WFS 2.0, WMS 1.3.0; header bearer auth) | Integrated | [spec.md](090-ogc-services/spec.md) |
| **091** | Wider vector formats on Web and Desktop (`ovg-formats`) | Integrated | [spec.md](091-formats/spec.md) |
| **092** | Data rules and editing power (domains, subtypes, attribute rules, field calc) | Integrated | [spec.md](092-data-rules-editing/spec.md) |
| **093** | Professional and cadastral cartography (`cartography/symbols.rs`, `pdf.rs`) | Integrated | [spec.md](093-cartography/spec.md) |
| **094** | Point-cloud analytics and 3D analysis tools | Rust core only (COPC class decode, PMF ground, DTM and LAS writers); clients removed in #248, UI in OpenViet-Framework SPEC 032 | [spec.md](094-pointcloud-3d/spec.md) |
| **095** | Vector analysis part 2 (spatial stats, clustering, interpolation — 31 tools total) | Integrated | [spec.md](095-analysis-2/spec.md) |
| **096** | Survey-grade drone georeferencing on Desktop (`camera_opt.rs`, `georef.rs`) | Integrated | [spec.md](096-photo-georef/spec.md) |
| **097** | Photogrammetry deliverables (COG DSM/DTM/ortho, contours, LAS 1.4/LAZ/PLY) | Integrated | [spec.md](097-photo-products/spec.md) |
| **098** | Flycam textured 3D model (mesh, texture, OBJ/GLB/3D Tiles, Desktop view) | Integrated | [spec.md](098-photo-mesh/spec.md) |
| **099** | Metashape-style photogrammetry processing report (PDF + JSON) | Integrated (end-to-end `georef.json` wiring in SPEC 100) | [spec.md](099-photo-report/spec.md) |
| **100** | Downstream use of optimized camera results | Desktop integration recorded before the backend split | [spec.md](100-photo-georef-integration/spec.md) |
| **101** | Desktop Reproject Layer with QGIS semantics (per-layer storage CRS, ADR-016) | Partly removed by `#248`: storage and engine half on main (SC-002, SC-006, SC-009, SC-010 pass); Desktop tool, registry and UI deleted; host pending an owner decision | [spec.md](101-desktop-reproject-layer/spec.md) |
| **102** | CAD ↔ GIS cross-reference, read-only (CAD in GIS, GIS and raster in CAD, side-by-side panes; no writeback) | Server half on main (SC-002, SC-003); UI re-homed to OpenViet-Framework SPEC 033, partial; not release-qualified | [spec.md](102-cad-gis-cross-reference/spec.md) |

> The combined Desktop source exposed 31/31 vector operations. SPEC 101 recorded SC-008 on Windows at 200 000 parcels in 20.9 s, +7 MiB, tiles 1.16x WGS 84. COLMAP targeted Linux with an NVIDIA GPU. Confirm enabled features in the chosen release of `infra/rust-platform/Dockerfile.api-rust` and qualify client applications independently.

## Candidate specifications

| SPEC | Title / Scope | Status | Link |
| --- | --- | --- | --- |
| **103** | Cloud Storage and Publication (ADR-010 provider-neutral S3, Cloud Drive, explicit raster publication; parent R005/R010) | Candidate, merged on main by #235, off by default; owner-approved continuation 2026-12-07, not a new trust-boundary approval | [spec.md](103-cloud-storage-publication/spec.md) |

---

## Historical specifications archive

The 78 historical spec directories and their 964 files are preserved in Git history at `e58dc615d81dc967cc2416e16531cc0b98fd5ddb` and the read-only archive branch `archive/specs-before-084-20261202` (https://github.com/nguyentrieu210/OpenVietGis/tree/archive/specs-before-084-20261202/specs). Their removal from the current tree **does not repeal** accepted data/security/CRS/compatibility constraints or imply that previous capabilities were delivered. Review historical acceptance on the pinned commit when required by SPEC 084.

Runtime OpenAPI and permission contracts now live under `contracts/`. Frozen route inventories and legacy matrices used by regression tools live under `contracts/runtime/`, `fixtures/`, and `tests/fixtures/`. Do not put active build inputs under historical SPEC documentation paths.
