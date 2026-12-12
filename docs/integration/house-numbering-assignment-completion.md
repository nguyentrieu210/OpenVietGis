# Nghiệm thu phân công khảo sát Số nhà trong QA

Ứng viên này mặc định tắt. Có thể bật bằng `OPENVIETGIS_HOUSE_NUMBERING_COMPLETION_CANDIDATE=1` trong môi trường `development`, `test` hoặc `qa` sau migration `hn_0014_assignment_completion`. Các ứng dụng hiện tại tiếp tục dùng luồng gửi và duyệt khảo sát của GIS. Ứng viên hiện cung cấp API cho người quản lý, và chưa có thao tác đóng phân công trên giao diện hoặc đồng bộ hiện trường.

Hai lệnh dưới đây cùng dùng tiền tố `/api/v1/organizations/{org}/projects/{project}/modules/house-numbering/assignments/{assignment}`. Người quản lý cần phiên người dùng GIS, CSRF và quyền `project.manage` còn hiệu lực.

| Lệnh | Dữ liệu |
| --- | --- |
| `POST /survey-links` | `{ "expected_revision": 3, "survey_id": "<UUID khảo sát>" }` |
| `POST /complete` | `{ "expected_revision": 3, "request_id": "<UUID yêu cầu>", "confirmed": true }` |

## Chứng cứ và kết quả

Ứng viên chỉ nhận phân công có chỉ tiêu dương. Người quản lý chọn từng khảo sát đã duyệt để gắn. GIS đối chiếu tổ chức, dự án, tuyến hoặc vùng của tòa nhà, người phụ trách còn đủ quyền và phiên bản phân công. Chỉ nhận hồ sơ do chính người phụ trách ghi và nộp, được lưu sau khi phiên bản giao hiện tại bắt đầu và trong thời gian giao. Không tính hồ sơ gửi hộ, hồ sơ chưa có tòa nhà hoặc hồ sơ gắn với phiên bản giao trước. Mỗi tòa nhà được tính một lần trong một phiên bản giao. Các liên kết đã ghi được giữ để đối soát.

Khi hoàn thành, GIS kiểm tra lại các liên kết và các phiên bản khảo sát. Nếu chứng cứ không còn hợp lệ, không đủ tòa nhà riêng biệt, nằm ngoài phạm vi hoặc đã thay người phụ trách, lệnh dừng với xung đột. GIS cập nhật phiên bản phân công, lưu biên nhận và audit, rồi ghi một `survey_completed` cho cùng UUID phân công trong cùng giao dịch. Hoàn thành một khảo sát hoặc ký duyệt một cụm điểm tự nó không phát sự kiện này.

Gửi lại cùng `request_id` và phiên bản gốc nhận HTTP 200 với biên nhận cũ. Lệnh mới trên phân công đã hoàn thành, thao tác đổi người phụ trách hoặc một phiên bản cũ nhận 409. Khả năng mở lại và thu hồi cần quy trình riêng. Migration bảo vệ trạng thái đóng kể cả khi một bản API cũ còn phục vụ yêu cầu đổi người phụ trách.

[Relay Số nhà](house-numbering-assignment-relay.md) gửi đúng bảy trường v1 của sự kiện. Để gửi `survey_completed` trong QA, quản trị viên còn phải bật `allow_completion` trên binding PostgreSQL được duyệt và đặt `OVG_SURVEY_RELAY_COMPLETION_CANDIDATE=1` trong tiến trình relay chạy ở `development`, `test` hoặc `qa`. RLS ẩn sự kiện hoàn thành khỏi login relay khi binding chưa được bật. Thao tác này không đổi cấu hình khi khởi động GIS. Mã người phụ trách, tọa độ, ảnh và nội dung khảo sát ở lại GIS. Xuất sự kiện không cấp quyền đọc hồ sơ hoặc quyền thay đổi phân công ngoài GIS.

## Kiểm thử và vận hành

Job PostGIS trong GitHub kiểm thử cấu hình mặc định, người quản lý và người chỉ có quyền biên tập, chứng cứ sai tổ chức và chưa duyệt, lần giao A → B → A, lặp lại yêu cầu, chặn đổi người sau khi hoàn thành và rollback khi ghi sự kiện thất bại. Giai đoạn này chỉ dùng dữ liệu giả lập. Các quy tắc về phạm vi mở lại, nghiệm thu chứng cứ gửi hộ và cách chốt khi chưa đặt chỉ tiêu còn cần quyết định. Khi ngừng thử nghiệm, tắt cờ và giữ các liên kết cùng biên nhận để đối soát. Down migration từ chối xóa dữ liệu đã ghi.
