# OpenVietGIS

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="apps/frontend/public/brand/ovg-logo-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="apps/frontend/public/brand/ovg-logo-light.svg" />
  <img alt="OpenVietGIS" src="apps/frontend/public/brand/ovg-logo-light.svg" width="290" />
</picture>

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
| GIS Core & VN-2000 | Biên tập vector VN-2000/WGS84, Data Branches, domains/subtypes/attribute rules, 31 công cụ phân tích (PostGIS; 7 offline trên Desktop), OGC API Features/WFS/WMS, đọc/ghi đa định dạng (ovg-formats) và in PDF/PNG thuần Rust. | [SPEC](specs/086-vn2000-vector) |
| Cầu nối CAD / DXF | Trao đổi DXF R2010, cầu nối georeference và kho bản vẽ dự án (biên tập CAD chuyên sâu giao cho OpenVietCAD). | [SPEC](specs/084-product-architecture) |
| 3D, Địa hình & Point Cloud | Mô hình 3D (GLB/OBJ/3D Tiles), phân tích đám mây điểm LAS 1.4/LAZ/COPC, xử lý raster và địa hình (ovg-terrain, ovg-raster-worker). | [SPEC](specs/094-pointcloud-3d) |
| Ảnh Flycam / UAV | Đo ảnh UAV trên Desktop: georef khảo sát, xuất COG DSM/DTM/ortho, đường đồng mức, LAS 1.4/LAZ, mô hình 3D có texture và báo cáo PDF/JSON (COLMAP Linux NVIDIA; đang nối georef đầu-cuối). | [SPEC](specs/096-photo-georef) |
| Desktop, Mobile & Đồng bộ | Thu thập hiện trường (Flutter + Rust FFI), gói GeoPackage offline, đồng bộ 2 chiều có kiểm soát với QGIS, đồng bộ Desktop GIS và cộng tác nhóm. | [SPEC](specs/088-desktop-gis-parity) |
| AI & MCP | Máy chủ MCP thuần Rust (39 công cụ GIS/CAD đã chuẩn hóa) và AI Copilot giới hạn chặt theo quyền người dùng. | [SPEC](specs/085-native-identity-kanidm) |
| Plugin, SDK & Open Core | Plugin SDK, sandbox Wasmtime, Marketplace ký Ed25519, module tham chiếu Số nhà và kiến trúc Open Core tách module Enterprise. | [SPEC](specs/085-native-identity-kanidm) |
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


**Đặc tả đang hoạt động (baseline `main` 2026-12-06):** [Danh mục SPEC (084–099)](specs/README.md) · [SPEC 084 — Frontend thống nhất](specs/084-product-architecture/spec.md) · [SPEC 085 — Rust Native Backend và định danh Rauthy](specs/085-native-identity-kanidm/spec.md), cùng các SPEC đã tích hợp 086–099 (VN-2000, Raster/Terrain, Desktop parity, 31 công cụ phân tích Vector, OGC Services, `ovg-formats`, Data Rules, Cartography, Point-Cloud 3D, Photogrammetry UAV). [Kho lưu trữ đặc tả](docs/spec-history.md) lưu yêu cầu và bằng chứng lịch sử theo revision đã ghi nhận.
