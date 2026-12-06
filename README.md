# OpenVietGIS

![OpenVietGIS logo](apps/frontend/public/brand/ovg-mark.png)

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
| GIS Core | Edit geometry, inspect attributes, use explicit CRS and analyze spatial data. | [SPEC](specs/084-product-architecture/spec.md) |
| CAD & precision | DXF interoperability and precision workflows within supported scope. | [SPEC](specs/084-product-architecture/spec.md) |
| 3D, terrain & point clouds | Explore models, LAS/LAZ/COPC and terrain data. | [SPEC](specs/084-product-architecture/spec.md) |
| Photogrammetry | UAV, GCP, DSM/DTM and orthomosaic workflows under qualification. | [SPEC](specs/084-product-architecture/spec.md) |
| Field & offline | Field collection, local data and authorized synchronization. | [SPEC](specs/084-product-architecture/spec.md) |
| AI & MCP | Copilot and tools bounded by user permissions. | [SPEC](specs/084-product-architecture/spec.md) |
| Plugins & SDK | Extend workflows through platform contracts and SDKs. | [SPEC](specs/084-product-architecture/spec.md) |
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


**Active specifications:** [SPEC 084 — Unified Frontend](specs/084-product-architecture/spec.md) · [SPEC 085 — Unified Rust Backend & Identity/Rauthy](specs/085-native-identity-kanidm/spec.md). Historical specs remain accessible through [the pinned archive](docs/spec-history.md); historical links are not release qualification.
