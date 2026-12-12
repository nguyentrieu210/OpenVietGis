# Sự kiện giao khảo sát Số nhà

GIS ghi sự kiện `survey_assigned` khi người có quyền quản lý dự án tạo phân công hoặc đổi người phụ trách trong mô-đun Số nhà. Các API `POST /api/v1/organizations/{org}/projects/{project}/modules/house-numbering/assignments` và `PATCH .../assignments/{assignment}` vẫn dùng phiên GIS, CSRF và các trường hiện có. GIS đối chiếu người nhận với danh sách thành viên đang hoạt động có quyền biên tập dự án không bị giới hạn vùng, cùng tiêu chí của danh sách phân công công việc trong GIS. Lệnh phân công giữ nguyên quyền truy cập hiện có của mỗi người.

Migration `hn_0012_assignment_outbox` thêm `house_numbering.assignment_outbox`. Lệnh Rust đã kiểm quyền ghi phân công, sự kiện và audit trong cùng giao dịch PostgreSQL. Giao lần đầu bắt đầu ở phiên bản 1. Khi thay người phụ trách theo thứ tự A → B → A, ba sự kiện cùng một UUID phân công và có ba phiên bản tăng dần. Gửi lại phiên bản cũ nhận lỗi 409. Gửi lại lệnh với phiên bản hiện tại và cùng người nhận giữ cách tăng phiên bản của API, đồng thời bỏ qua việc ghi thêm sự kiện. Vì vậy phiên bản sự kiện có thể không liên tục.

Bản chạy GIS cũ vẫn có thể sửa phân công trong khi nâng cấp. Chỉ lệnh của bản chạy mới ghi sự kiện sau khi xác minh quyền. Lần đổi người phụ trách hợp lệ đầu tiên của phân công cũ sẽ ghi phiên bản hiện tại, không tạo lại các sự kiện lịch sử.

## Dữ liệu dành cho tích hợp

[Tác vụ gửi sự kiện Số nhà](house-numbering-assignment-relay.md) chuyển đúng các trường sau sang hợp đồng Framework v1 khi đã đăng ký nguồn. `project_id` dùng riêng để giới hạn phạm vi lưu trữ và vận hành trong GIS.

| Trường Framework | Cột GIS |
| --- | --- |
| `version` | `version`, hiện là 1 |
| `source_tenant_id` | `organization_id` |
| `id` | `id`, UUID duy nhất cho từng sự kiện |
| `resource_id` | `assignment_id` |
| `resource_version` | `assignment_revision` |
| `kind` | `kind`, hiện là `survey_assigned` |
| `occurred_at` | `occurred_at` theo RFC 3339 |

Giữ nguyên UUID và phiên bản trước mọi lần gửi lại. Payload giới hạn ở bảy trường trên. Bảng có RLS theo tổ chức và dự án, vai trò API có quyền ghi trong phạm vi giao dịch và không có quyền đọc. Login relay riêng đọc phần sự kiện của tổ chức đã đăng ký. Luồng webhook dành cho đối tác và nhật ký `extensions.integration_events` tiếp tục dùng hợp đồng riêng. [Ứng viên nghiệm thu QA](house-numbering-assignment-completion.md) dùng thêm `survey_completed` sau khi người quản lý đóng phân công.

## Chạy nghiệm thu trong GitHub Actions

Nhánh Draft thay đổi phần phân công chạy job `survey-assignment` trong workflow **CI Core - focused development**. Job dùng đúng SHA ứng viên, Docker PostGIS của riêng máy chạy kiểm thử và vai trò API bị giới hạn. Fixture tạo người dùng, phiên GIS, tổ chức, dự án và dữ liệu khảo sát giả lập. Bài kiểm thử gọi router HTTP thật để xác nhận quyền giao, đổi người, xử lý phiên bản cũ, rollback khi PostgreSQL từ chối ghi sự kiện và tách biệt với webhook đối tác.

Nâng cấp bằng migration SQL native của GIS trước khi bật ứng viên. Down migration dừng khi đã có bản ghi sự kiện, để giữ lại lịch sử. Sao lưu và đối chiếu các sự kiện trước một quyết định rollback schema do người vận hành phê duyệt.
