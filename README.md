# OpenVietGIS Backend

[Tiếng Việt](README.vi.md) · [Bản đồ mã nguồn GIS](docs/ban-do-ma-nguon.md) · [Specification index](specs/README.md)

OpenVietGIS provides the Rust GIS API, spatial processing engines, PostGIS migrations
and MCP services. This distribution contains no Web, Desktop or Flutter application.
GIS clients connect over the API and provide their own map, editing and consent screens.

The [GIS Workbench client](https://github.com/nguyentrieu210/OpenViet-Framework/tree/main/packages/workbench/src/gis) lives in OpenViet Framework. Start with [API routes](apps/api-rust/src/lib.rs), [database migrations](apps/api/migrations/sql) or [OpenAPI contracts](contracts/openapi) for server work.

## Quick start

Follow the [backend setup](docs/QUICKSTART.md) for PostGIS and Rauthy.
The `web` image is an API reverse proxy. Check readiness at `/api/v1/ops/health/ready`.
The last combined client and server source is [0c49d37](https://github.com/nguyentrieu210/OpenVietGis/tree/0c49d37605ae85cf94e8fbc891e78a1c77313043).

[Architecture](docs/architecture.md) · [MCP](apps/mcp/README.md)

[Constitution](.specify/memory/constitution.md) · [Architecture decisions](docs/adr/README.md)

## Developer ecosystem

[API & integrations](docs/developer-integrations.md) · [Plugin SDK](docs/partner-plugin-sdk.md) · [Roadmap](ROADMAP.md)

## Community & license

[Support the project](https://openvietgis.cloud/#donate) · voluntary donations via the existing VietQR on the website.


[Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) · [Release policy](docs/community/RELEASE_POLICY.md) · [Community QA](docs/community/README.md) · [Usage, governance & legal guidance](docs/archive/README-before-spec078.md)

OpenVietGIS Core: [AGPL-3.0-or-later](LICENSE) · Commercial licensing & Open Core Enterprise modules: [LICENSING.md](LICENSING.md) · Core contributions: [CLA.md](CLA.md). Independent project; third-party components may have separate licenses.


**Historical specifications (2026-12-06 `main` baseline):** [current SPEC index](specs/README.md) · [SPEC 084 — Unified Frontend](specs/084-product-architecture/spec.md) · [SPEC 085 — Unified Rust Backend & Identity/Rauthy](specs/085-native-identity-kanidm/spec.md), together with integrated SPECs 086–099 (VN-2000, Raster/Terrain, Desktop parity, 31 Vector Analysis tools, OGC API Features/WFS/WMS, `ovg-formats`, Data Rules, Cartography, Point-Cloud 3D, UAV Photogrammetry). Historical specs remain accessible through [the pinned archive](docs/spec-history.md); historical links are not release qualification.
