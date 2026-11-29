# OpenVietGIS

![OpenVietGIS logo](apps/web-next/public/brand/ovg-mark.png)

**Nền tảng GIS mã nguồn mở đa nền tảng.**

One platform. Every spatial dimension.

![OpenVietGIS Studio — actual GIS workspace](apps/web-next/public/brand/product/gis-clean.webp)

Ảnh chụp giao diện OpenVietGIS thật với dữ liệu địa lý công khai Natural Earth qua API kiểm thử. [Xem ảnh chụp sản phẩm](https://openvietgis.cloud/#workflow).

[WebGIS](https://openvietgis.cloud) · [Download](https://openvietgis.cloud/download) · [Docs](https://openvietgis.cloud/docs) · [Plugins](https://openvietgis.cloud/plugins) · [English](README.md) · [License](LICENSE)

> Bản phát triển công khai, chưa chứng nhận production. Chỉ sử dụng dữ liệu thử nghiệm được phép; không tải dữ liệu cá nhân, địa chính chính thức hoặc bí mật lên demo.

![OpenVietGIS attribute table — public data](apps/web-next/public/brand/product/attributes-clean.webp)

Bảng thuộc tính thật với dữ liệu Natural Earth; API kiểm thử, không phải dự án khách hàng.

## Năng lực

<!-- spec078:capabilities:start -->
| Tính năng | Phạm vi | Tài liệu |
| --- | --- | --- |
| GIS Core | Biên tập, thuộc tính, CRS rõ ràng và phân tích dữ liệu. | [SPEC](specs/064-rust-platform/) |
| CAD & precision | Trao đổi DXF và thao tác chính xác theo phạm vi hỗ trợ. | [SPEC](specs/074-cross-platform-native-desktop/) |
| 3D, địa hình & Point Cloud | Khám phá mô hình, LAS/LAZ/COPC và dữ liệu địa hình. | [SPEC](specs/076-tile-native-photogrammetry/) |
| Ảnh hàng không | Quy trình ảnh UAV, GCP, DSM/DTM và orthomosaic đang nghiệm thu. | [SPEC](specs/076-tile-native-photogrammetry/) |
| Khảo sát & offline | Thu thập hiện trường, dữ liệu cục bộ và đồng bộ theo quyền. | [SPEC](specs/073-native-mobile-platform/) |
| AI & MCP | Copilot và công cụ hỗ trợ quy trình, giới hạn bởi quyền của người dùng. | [SPEC](specs/021-ai-copilot/) |
| Plugin & SDK | Mở rộng nghiệp vụ bằng hợp đồng và SDK của nền tảng. | [SPEC](specs/075-universal-plugin-ecosystem/) |
<!-- spec078:capabilities:end -->

Mã nguồn đã tích hợp; mức hỗ trợ tùy phiên bản, quyền và nghiệm thu.

## Download

[Download Center](https://openvietgis.cloud/download) · [Download guide](docs/DOWNLOADS.md) · [GitHub Releases](https://github.com/nguyentrieu210/OpenVietGis/releases)

Các artifact Preview chưa ký không phải bản Stable. Xem checksum, nguồn và trạng thái trong manifest.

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

Sơ đồ khái niệm; không khẳng định mọi host đã hội tụ.

[Architecture](docs/architecture.md) · [Rust platform](specs/064-rust-platform/) · [Design system](specs/077-universal-frontend-platform/)

## Quick start

[Rust-native quickstart](docs/QUICKSTART.md) · [Desktop](apps/desktop/README.md) · [Mobile](docs/mobile/README.vi.md)

## Developer ecosystem

[API & integrations](docs/developer-integrations.md) · [Plugin SDK](docs/partner-plugin-sdk.md) · [Roadmap](ROADMAP.md)

## Community & license

[Ủng hộ dự án](https://openvietgis.cloud/#donate) · đóng góp tự nguyện qua VietQR hiện có trên website.


[Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) · [Release policy](docs/community/RELEASE_POLICY.md) · [Community QA](docs/community/README.md) · [Usage, governance & legal guidance](docs/archive/README-before-spec078.md)

OpenVietGIS Core: [AGPL-3.0-or-later](LICENSE). Independent project; third-party components may have separate licenses.
