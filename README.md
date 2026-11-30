# OpenVietGIS

![OpenVietGIS logo](apps/web-next/public/brand/ovg-mark.png)

**Open-source geospatial platform.**

One platform. Every spatial dimension.

![OpenVietGIS Studio — actual GIS workspace](apps/web-next/public/brand/product/gis-clean.webp)

Actual OpenVietGIS workspace capture using public Natural Earth geographic data via a test API. [View actual product screenshots](https://openvietgis.cloud/#workflow).

[WebGIS](https://openvietgis.cloud) · [Download](https://openvietgis.cloud/download) · [Docs](https://openvietgis.cloud/docs) · [Plugins](https://openvietgis.cloud/plugins) · [Tiếng Việt](README.vi.md) · [License](LICENSE)

> Public development candidate, not production certified. Use authorized test data only; do not upload personal, official cadastral or confidential data to the demo.

![OpenVietGIS attribute table — public data](apps/web-next/public/brand/product/attributes-clean.webp)

Actual attribute table using Natural Earth public data; test API, not a production client project.

## Capabilities

<!-- spec078:capabilities:start -->
| Capability | Scope | Evidence |
| --- | --- | --- |
| GIS Core | Edit geometry, inspect attributes, use explicit CRS and analyze spatial data. | [SPEC](specs/064-rust-platform/) |
| CAD & precision | DXF interoperability and precision workflows within supported scope. | [SPEC](specs/074-cross-platform-native-desktop/) |
| 3D, terrain & point clouds | Explore models, LAS/LAZ/COPC and terrain data. | [SPEC](specs/076-tile-native-photogrammetry/) |
| Photogrammetry | UAV, GCP, DSM/DTM and orthomosaic workflows under qualification. | [SPEC](specs/076-tile-native-photogrammetry/) |
| Field & offline | Field collection, local data and authorized synchronization. | [SPEC](specs/073-native-mobile-platform/) |
| AI & MCP | Copilot and tools bounded by user permissions. | [SPEC](specs/021-ai-copilot/) |
| Plugins & SDK | Extend workflows through platform contracts and SDKs. | [SPEC](specs/075-universal-plugin-ecosystem/) |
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

[Architecture](docs/architecture.md) · [Rust platform](specs/064-rust-platform/) · [Design system](specs/077-universal-frontend-platform/)

[Constitution](.specify/memory/constitution.md) · [Architecture decisions](docs/adr/README.md) · [Platform foundation](specs/001-platform-foundation/)

## Quick start

[Rust-native quickstart](docs/QUICKSTART.md) · [Desktop](apps/desktop/README.md) · [Mobile](docs/mobile/README.en.md)

## Developer ecosystem

[API & integrations](docs/developer-integrations.md) · [Plugin SDK](docs/partner-plugin-sdk.md) · [Roadmap](ROADMAP.md)

## Community & license

[Support the project](https://openvietgis.cloud/#donate) · voluntary donations via the existing VietQR on the website.


[Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) · [Release policy](docs/community/RELEASE_POLICY.md) · [Community QA](docs/community/README.md) · [Usage, governance & legal guidance](docs/archive/README-before-spec078.md)

OpenVietGIS Core: [AGPL-3.0-or-later](LICENSE). Independent project; third-party components may have separate licenses.
