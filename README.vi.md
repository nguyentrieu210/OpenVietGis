# OpenVietGIS Backend

[English](README.md) · [Bản đồ mã nguồn](docs/ban-do-ma-nguon.md) · [Danh mục đặc tả](specs/README.md)

Kho mã này cung cấp API GIS viết bằng Rust, các bộ xử lý không gian, dịch vụ MCP
và mã cập nhật cơ sở dữ liệu PostGIS. Các ứng dụng Web, Desktop và Flutter đã được
gỡ khỏi bản này. Ứng dụng gọi API cần tự cung cấp bản đồ, công cụ biên tập và màn hình
xác nhận quyền.

Giao diện [GIS Workbench](https://github.com/nguyentrieu210/OpenViet-Framework/tree/main/packages/workbench/src/gis) nằm trong OpenViệt Framework. Để tìm phần xử lý phía máy chủ, xem [API Rust](apps/api-rust/src/lib.rs), [cấu trúc dữ liệu](apps/api/migrations/sql) và [hợp đồng OpenAPI](contracts/openapi).

## Chạy thử

Xem [hướng dẫn cấu hình PostGIS và Rauthy](docs/QUICKSTART.md).
Dịch vụ `web` chuyển tiếp yêu cầu API. Kiểm tra trạng thái tại `/api/v1/ops/health/ready`.
Có thể xem lại mã nguồn có giao diện tại [0c49d37](https://github.com/nguyentrieu210/OpenVietGis/tree/0c49d37605ae85cf94e8fbc891e78a1c77313043).

[Kiến trúc](docs/architecture.md) · [MCP](apps/mcp/README.md)

[Nguyên tắc dự án](.specify/memory/constitution.md) · [Quyết định kiến trúc](docs/adr/README.md)

## Công cụ cho nhà phát triển

[API & integrations](docs/developer-integrations.md) · [Plugin SDK](docs/partner-plugin-sdk.md) · [Roadmap](ROADMAP.md)

## Cộng đồng và giấy phép

[Ủng hộ dự án](https://openvietgis.cloud/#donate) · đóng góp tự nguyện qua VietQR hiện có trên website.


[Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) · [Release policy](docs/community/RELEASE_POLICY.md) · [Community QA](docs/community/README.md) · [Usage, governance & legal guidance](docs/archive/README-before-spec078.md)

OpenVietGIS Core: [AGPL-3.0-or-later](LICENSE) · Bản quyền thương mại & mô hình Open Core (module Enterprise riêng): [LICENSING.md](LICENSING.md) · Đóng góp vào Core: [CLA.md](CLA.md). Dự án độc lập; thành phần bên thứ ba có thể áp dụng giấy phép riêng.


**Đặc tả trước khi tách giao diện (baseline `main` 2026-12-06):** [Danh mục SPEC hiện hành](specs/README.md) · [SPEC 084 — Frontend thống nhất](specs/084-product-architecture/spec.md) · [SPEC 085 — Rust Native Backend và định danh Rauthy](specs/085-native-identity-kanidm/spec.md), cùng các SPEC đã tích hợp 086–099 (VN-2000, Raster/Terrain, Desktop parity, 31 công cụ phân tích Vector, OGC Services, `ovg-formats`, Data Rules, Cartography, Point-Cloud 3D, Photogrammetry UAV). [Kho lưu trữ đặc tả](docs/spec-history.md) lưu yêu cầu và bằng chứng lịch sử theo revision đã ghi nhận.
