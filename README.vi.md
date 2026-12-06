# OpenVietGIS

![OpenVietGIS logo](apps/frontend/public/brand/ovg-mark.png)

**Nền tảng GIS mã nguồn mở đa nền tảng.**

One platform. Every spatial dimension.

![OpenVietGIS Studio — actual GIS workspace](apps/frontend/public/brand/product/gis-clean.webp)

Ảnh chụp giao diện OpenVietGIS thật với dữ liệu địa lý công khai Natural Earth qua API kiểm thử. [Xem ảnh chụp sản phẩm](https://openvietgis.cloud/#workflow).

[WebGIS](https://openvietgis.cloud) · [Download](https://openvietgis.cloud/download) · [Docs](https://openvietgis.cloud/docs) · [Plugins](https://openvietgis.cloud/plugins) · [English](README.md) · [License](LICENSE)

> Bản phát triển công khai, chưa chứng nhận production. Chỉ sử dụng dữ liệu thử nghiệm được phép; không tải dữ liệu cá nhân, địa chính chính thức hoặc bí mật lên demo.

![OpenVietGIS attribute table — public data](apps/frontend/public/brand/product/attributes-clean.webp)

Bảng thuộc tính thật với dữ liệu Natural Earth; API kiểm thử, không phải dự án khách hàng.

## Năng lực

<!-- spec078:capabilities:start -->
| Tính năng | Phạm vi | Tài liệu |
| --- | --- | --- |
| GIS Core | Biên tập, thuộc tính, CRS rõ ràng và phân tích dữ liệu. | [SPEC](specs/084-product-architecture/spec.md) |
| CAD & precision | Trao đổi DXF và thao tác chính xác theo phạm vi hỗ trợ. | [SPEC](specs/084-product-architecture/spec.md) |
| 3D, địa hình & Point Cloud | Khám phá mô hình, LAS/LAZ/COPC và dữ liệu địa hình. | [SPEC](specs/084-product-architecture/spec.md) |
| Ảnh hàng không | Quy trình ảnh UAV, GCP, DSM/DTM và orthomosaic đang nghiệm thu. | [SPEC](specs/084-product-architecture/spec.md) |
| Khảo sát & offline | Thu thập hiện trường, dữ liệu cục bộ và đồng bộ theo quyền. | [SPEC](specs/084-product-architecture/spec.md) |
| AI & MCP | Copilot và công cụ hỗ trợ quy trình, giới hạn bởi quyền của người dùng. | [SPEC](specs/084-product-architecture/spec.md) |
| Plugin & SDK | Mở rộng nghiệp vụ bằng hợp đồng và SDK của nền tảng. | [SPEC](specs/084-product-architecture/spec.md) |
<!-- spec078:capabilities:end -->

Mã nguồn đã tích hợp; mức hỗ trợ tùy phiên bản, quyền và nghiệm thu.

## Download

[Download Center](https://openvietgis.cloud/download) · [Download guide](docs/DOWNLOADS.md) · [GitHub Releases](https://github.com/nguyentrieu210/OpenVietGis/releases)

Các artifact Preview chưa ký không phải bản Stable. Xem checksum, nguồn và trạng thái trong manifest.

## Kiến trúc

| Môi trường | Điểm vào trong mã nguồn |
| --- | --- |
| Web và Desktop Studio | Lệnh phát triển Web dùng [`apps/frontend`](apps/frontend). [Cấu hình Tauri](apps/desktop/src-tauri/tauri.conf.json) dùng bundle từ cùng ứng dụng. [`apps/frontend`](apps/frontend/FEATURE-PARITY.md) là package React duy nhất theo SPEC 084. |
| Mobile | [Ứng dụng Flutter](apps/mobile-flutter/README.md) dùng các hợp đồng dùng chung và kết nối Rust qua [FFI](crates/ovg-mobile-ffi). |
| Server | [Rust API](apps/api-rust) phục vụ HTTP với PostgreSQL/PostGIS. [MCP Rust](apps/mcp-rust) là tiến trình riêng. OpenAPI và các hợp đồng công khai nằm trong [`contracts`](contracts). |

Cấu hình phát triển trong kho mã dùng [Rauthy qua OIDC](infra/dev/compose.rauthy.yaml). Việc chuyển đổi tài khoản, phiên và quyền giữ nguyên tiêu chí nghiệm thu theo SPEC 085. Bảng trên mô tả mã nguồn và cấu hình của từng môi trường. Tình trạng nghiệm thu trên bản Desktop đóng gói, thiết bị Mobile và môi trường production cần bằng chứng riêng.

[Kiến trúc](docs/architecture.md) · [Frontend thống nhất và Design System](specs/084-product-architecture/spec.md) · [Rust Native Backend và định danh](specs/085-native-identity-kanidm/spec.md)

## Quick start

[Rust-native quickstart](docs/QUICKSTART.md) · [Desktop](apps/desktop/README.md) · [Mobile](docs/mobile/README.vi.md)

## Developer ecosystem

[API & integrations](docs/developer-integrations.md) · [Plugin SDK](docs/partner-plugin-sdk.md) · [Roadmap](ROADMAP.md)

## Community & license

[Ủng hộ dự án](https://openvietgis.cloud/#donate) · đóng góp tự nguyện qua VietQR hiện có trên website.


[Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) · [Release policy](docs/community/RELEASE_POLICY.md) · [Community QA](docs/community/README.md) · [Usage, governance & legal guidance](docs/archive/README-before-spec078.md)

OpenVietGIS Core: [AGPL-3.0-or-later](LICENSE) · Bản quyền thương mại & mô hình Open Core (module Enterprise riêng): [LICENSING.md](LICENSING.md) · Đóng góp vào Core: [CLA.md](CLA.md). Dự án độc lập; thành phần bên thứ ba có thể áp dụng giấy phép riêng.


**Đặc tả đang hoạt động** · [SPEC 084 — Frontend thống nhất](specs/084-product-architecture/spec.md) · [SPEC 085 — Rust Native Backend và định danh](specs/085-native-identity-kanidm/spec.md). [Kho lưu trữ đặc tả](docs/spec-history.md) lưu yêu cầu và bằng chứng lịch sử theo revision đã ghi nhận.
