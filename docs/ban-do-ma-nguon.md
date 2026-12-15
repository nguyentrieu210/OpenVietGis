# OpenVietGIS | Bản đồ mã nguồn máy chủ

Khi người dùng chọn một thửa đất, ứng dụng bản đồ hiển thị vùng được chọn. Máy chủ GIS xác định dự án, lớp và đối tượng, kiểm tra quyền rồi trả về dữ liệu. Tách hai bước này giúp tìm đúng nơi khi một bản đồ mở được nhưng thiếu lớp hoặc không lưu được thay đổi.

## Giao diện ở đâu?

Trong hệ sinh thái OpenViệt, [GIS Workbench](https://github.com/nguyentrieu210/OpenViet-Framework/tree/main/packages/workbench/src/gis) nằm ở Framework. [Mã gọi API](https://github.com/nguyentrieu210/OpenViet-Framework/blob/main/packages/workbench/src/gis/api.ts) và [hướng dẫn giao diện](https://github.com/nguyentrieu210/OpenViet-Framework/blob/main/docs/gis-workbench.md) giúp đối chiếu yêu cầu từ trình duyệt.

Kho GIS phân phối phần máy chủ. [Dịch vụ web](../infra/prod/nginx.conf) chuyển tiếp yêu cầu dưới `/api/` và trả 404 ở `/`. [Kiểm tra sẵn sàng](QUICKSTART.md) tại `/api/v1/ops/health/ready` chỉ cho biết trạng thái backend. Để xác minh giao diện, cần mở bản GIS Workbench tương ứng bằng tài khoản có quyền trong dự án.

## Theo dấu mã nguồn

| Câu hỏi | Nơi đọc |
| --- | --- |
| Máy chủ khởi động và nhận yêu cầu thế nào? | [Điểm khởi động](../apps/api-rust/src/main.rs), [thư viện API](../apps/api-rust/src/lib.rs), [các tuyến hệ thống](../apps/api-rust/src/routes.rs) và [hợp đồng OpenAPI](../contracts/openapi). |
| Ai được xem hoặc sửa một lớp? | [Danh tính](../apps/api-rust/src/identity.rs), [quyền GIS](../apps/api-rust/src/gis_access.rs), [quyền biên tập](../apps/api-rust/src/edit_auth.rs) và [hợp đồng quyền](../contracts/permissions). |
| Dữ liệu được lưu và đồng bộ ở đâu? | [Lịch sử thay đổi PostGIS](../apps/api/migrations/sql), [lưu trữ](../crates/ovg-storage), [đồng bộ](../crates/ovg-sync), [chỉnh sửa](../apps/api-rust/src/editing.rs) và [cộng tác](../apps/api-rust/src/collaboration.rs). |
| Xử lý dữ liệu không gian ở đâu? | [Lõi](../crates/ovg-core), [không gian](../crates/ovg-spatial), [định dạng](../crates/ovg-formats), [phân tích](../crates/ovg-processing), [địa hình](../crates/ovg-terrain) và [PMTiles](../crates/ovg-pmtiles). |
| Tích hợp CAD, QGIS và MCP thế nào? | [Cầu nối CAD](../apps/api-rust/src/cad_bridge.rs), [plugin QGIS](../integrations/qgis_plugin), [máy chủ MCP](../apps/mcp-rust) và [hướng dẫn MCP](../apps/mcp/README.md). |
| Mở rộng cho một ngành ở đâu? | [SDK mô-đun](../crates/ovg-module-sdk), ví dụ [đánh số nhà](../modules/house_numbering) và [tài sản đất](../modules/land_asset). Xem thêm [SDK và tích hợp](developer-integrations.md). |

Đối chiếu [Cargo.toml](../Cargo.toml) để biết thành phần nào thuộc workspace chính. Các thư viện dùng cho thiết bị di động và [bộ SDK](../packages) có thể còn trong cây mã dù bản phân phối này không kèm ứng dụng Web, Desktop hoặc Flutter.

## Đọc đặc tả và bằng chứng

- [Kiến trúc](architecture.md) và [các quyết định kỹ thuật](adr/README.md) mô tả trách nhiệm của từng thành phần.
- [Mục lục đặc tả](../specs/README.md) phân biệt yêu cầu kiến trúc 084 và 085 với lịch sử tích hợp của từng tính năng. Tên thư mục 085 được giữ để bảo toàn liên kết. Hệ thống sử dụng Rauthy làm nhà cung cấp danh tính.
- [Kiểm thử API](../apps/api-rust/tests), [kiểm thử liên thành phần](../tests) và [dữ liệu mẫu](../fixtures) cung cấp các tình huống để kiểm tra. Việc có mã hoặc đặc tả chưa xác nhận trạng thái triển khai, chuyển đổi tài khoản hay khả năng chạy trên từng thiết bị.
