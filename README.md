# OpenVietGIS

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="apps/frontend/public/brand/ovg-logo-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="apps/frontend/public/brand/ovg-logo-light.svg" />
  <img alt="OpenVietGIS" src="apps/frontend/public/brand/ovg-logo-light.svg" width="290" />
</picture>

**Open-source geospatial platform.**

One platform. Every spatial dimension.

![OpenVietGIS Studio — actual GIS workspace](apps/frontend/public/brand/product/gis-clean.webp)

Actual OpenVietGIS workspace capture using public Natural Earth geographic data via a test API. [View actual product screenshots](https://openvietgis.cloud/#workflow).

[WebGIS](https://openvietgis.cloud) · [Download](https://openvietgis.cloud/download) · [Docs](https://openvietgis.cloud/docs) · [Plugins](https://openvietgis.cloud/plugins) · [Tiếng Việt](README.vi.md) · [License](LICENSE)

> Public development candidate, not production certified. Use authorized test data only; do not upload personal, official cadastral or confidential data to the demo.

![OpenVietGIS attribute table — public data](apps/frontend/public/brand/product/attributes-clean.webp)

Actual attribute table using Natural Earth public data; test API, not a production client project.

## Capabilities

<!-- spec078:capabilities:start -->
| Capability | Scope | Evidence |
| --- | --- | --- |
| GIS Core & VN-2000 | VN-2000 & WGS84 vector editing, Data Branches, domains/subtypes/rules, 31 analysis tools (PostGIS; 7 offline on Desktop), OGC API Features/WFS/WMS, multi-format I/O (ovg-formats) and Rust PDF/PNG cartography. | [SPEC](specs/086-vn2000-vector) |
| CAD / DXF Bridge | DXF R2010 interoperability, CAD georeferencing bridge and project drawing vault (advanced native CAD authoring is delegated to OpenVietCAD). | [SPEC](specs/084-product-architecture) |
| 3D, Terrain & Point Clouds | 3D models (GLB/OBJ/3D Tiles), LAS 1.4/LAZ/COPC point-cloud analytics, production raster and terrain analysis (ovg-terrain, ovg-raster-worker). | [SPEC](specs/094-pointcloud-3d) |
| UAV Photogrammetry | Desktop UAV photogrammetry: survey georeferencing, COG DSM/DTM/ortho, contours, LAS 1.4/LAZ, textured 3D mesh and Metashape-style PDF/JSON reports (COLMAP Linux NVIDIA; end-to-end georef integration in progress). | [SPEC](specs/096-photo-georef) |
| Desktop, Mobile & Sync | Field collection (Flutter + Rust FFI), offline GeoPackage snapshots, QGIS two-way managed sync, Desktop GIS parity and team collaboration. | [SPEC](specs/088-desktop-gis-parity) |
| AI & MCP | Native Rust MCP server (39 validated GIS/CAD tools) and AI Copilot strictly bounded by user permissions. | [SPEC](specs/085-native-identity-kanidm) |
| Plugins, SDK & Open Core | Plugin SDK, Wasmtime sandbox, Ed25519-signed Marketplace, House Numbering reference module and Open Core Enterprise module boundary. | [SPEC](specs/085-native-identity-kanidm) |
<!-- spec078:capabilities:end -->

Source integrated; support depends on build, permissions and qualification.

## Download

[Download Center](https://openvietgis.cloud/download) · [Download guide](docs/DOWNLOADS.md) · [GitHub Releases](https://github.com/nguyentrieu210/OpenVietGis/releases)

Unsigned Preview artifacts are not Stable releases. Inspect checksums, source and status in the manifest.

## Architecture

```text
Web / React    Desktop / Tauri    Mobile / Flutter
         \            |            /
          Public contracts / SDK / Plugins
                       |
                 Rust GIS services
                       |
               PostgreSQL / PostGIS
```

Conceptual architecture; not a claim that every host has converged.

[Architecture](docs/architecture.md) · [Rust platform](specs/084-product-architecture/spec.md) · [Design system](specs/084-product-architecture/spec.md)

[Constitution](.specify/memory/constitution.md) · [Architecture decisions](docs/adr/README.md) · [Platform foundation](docs/spec-history.md)

## Quick start

[Rust-native quickstart](docs/QUICKSTART.md) · [Desktop](apps/desktop/README.md) · [Mobile](docs/mobile/README.en.md)

## Developer ecosystem

[API & integrations](docs/developer-integrations.md) · [Plugin SDK](docs/partner-plugin-sdk.md) · [Roadmap](ROADMAP.md)

## Community & license

[Support the project](https://openvietgis.cloud/#donate) · voluntary donations via the existing VietQR on the website.


[Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) · [Release policy](docs/community/RELEASE_POLICY.md) · [Community QA](docs/community/README.md) · [Usage, governance & legal guidance](docs/archive/README-before-spec078.md)

OpenVietGIS Core: [AGPL-3.0-or-later](LICENSE) · Commercial licensing & Open Core Enterprise modules: [LICENSING.md](LICENSING.md) · Core contributions: [CLA.md](CLA.md). Independent project; third-party components may have separate licenses.


**Active specifications (2026-12-06 `main` baseline):** [SPEC Index (084–099)](specs/README.md) · [SPEC 084 — Unified Frontend](specs/084-product-architecture/spec.md) · [SPEC 085 — Unified Rust Backend & Identity/Rauthy](specs/085-native-identity-kanidm/spec.md), together with integrated SPECs 086–099 (VN-2000, Raster/Terrain, Desktop parity, 31 Vector Analysis tools, OGC API Features/WFS/WMS, `ovg-formats`, Data Rules, Cartography, Point-Cloud 3D, UAV Photogrammetry). Historical specs remain accessible through [the pinned archive](docs/spec-history.md); historical links are not release qualification.
