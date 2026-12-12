# Chuyển sự kiện phân công Số nhà sang Framework

`ovg-ops survey-assignment-relay` gửi các sự kiện `survey_assigned` của một tổ chức GIS tới nguồn v1 đã đăng ký trong Framework. Hàng đợi nằm trong PostgreSQL của GIS. Lệnh chạy một lô rồi thoát và có thể được gọi theo lịch của môi trường đã phê duyệt. Thiết lập một login PostgreSQL riêng cho từng nguồn nhận. Phiên đăng nhập người dùng không tham gia đường truyền này.

## Cấu hình

Áp dụng migration mô-đun `hn_0013_assignment_relay` bằng trình chạy migration native. Quản trị viên cơ sở dữ liệu GIS tạo login riêng với `NOSUPERUSER NOBYPASSRLS NOINHERIT NOCREATEDB NOCREATEROLE NOREPLICATION`, phân phối thông tin kết nối qua kho bí mật của môi trường, và cấp đúng các quyền sau. Dùng tên login đã tạo thay cho `gis_relay_example` và UUID GIS đã duyệt trong bản ghi đăng ký.

```sql
INSERT INTO house_numbering.assignment_relay_bindings
    (organization_id, login_role, binding_id, enabled)
VALUES ('<UUID tổ chức GIS>', 'gis_relay_example', 'gis-example', false);

GRANT USAGE ON SCHEMA house_numbering TO gis_relay_example;
GRANT EXECUTE ON FUNCTION house_numbering.assignment_relay_scope() TO gis_relay_example;
GRANT SELECT (id, organization_id, assignment_id, assignment_revision, version, kind, occurred_at)
    ON house_numbering.assignment_outbox TO gis_relay_example;
GRANT SELECT, INSERT, UPDATE
    ON house_numbering.assignment_relay_delivery TO gis_relay_example;
```

Mỗi bản ghi gắn một tổ chức GIS với một login cơ sở dữ liệu và một mã nguồn Framework. Cơ sở dữ liệu so khớp login thực tế của kết nối. RLS giới hạn dữ liệu đọc và trạng thái gửi vào đúng tổ chức đã đăng ký. Dùng login dành riêng cho việc gửi, không kế thừa quyền ứng dụng GIS hoặc quyền đọc khảo sát. Tác vụ chỉ có các định danh cần thiết cho hợp đồng nhận sự kiện.

Ở Framework, khai báo nguồn `source=gis` trong `OVF_ECOSYSTEM_SOURCES` cùng mã `id`, `source_tenant_id` là UUID tổ chức GIS, UUID tenant Framework đích và khóa ký riêng. Sau khi cả hai phía đã khớp, đặt `enabled=true` cho đúng bản ghi GIS. Giữ nguyên mã nguồn và tổ chức khi xoay khóa, đồng thời cập nhật bí mật của hai phía. Tạm dừng tác vụ trong lúc đổi khóa nếu cần tránh các lượt gửi lại trong khoảng đổi cấu hình.

| Biến môi trường | Giá trị |
| --- | --- |
| `OVG_SURVEY_RELAY_DATABASE_URL` | DSN riêng của login relay đã đăng ký trong PostgreSQL GIS |
| `OVG_SURVEY_RELAY_BINDING` | Mã nguồn đã đăng ký ở cả hai phía, ví dụ `gis-example` |
| `OVG_SURVEY_RELAY_FRAMEWORK_ORIGIN` | Origin HTTPS Framework đã duyệt, ví dụ `https://framework.example.test` |
| `OVG_SURVEY_RELAY_SIGNING_KEY_FILE` | Tệp bí mật chỉ tài khoản tác vụ đọc được, 32–128 ký tự ASCII hiển thị, chứa khóa HMAC trùng cấu hình Framework |
| `OVG_SURVEY_RELAY_CA_FILE` | Tùy chọn, chứng thư CA PEM cho môi trường có CA riêng |
| `OVG_SURVEY_RELAY_BATCH` | Từ 1 đến 100 sự kiện mỗi lần chạy, mặc định 25 |

Tác vụ dùng TLS, không đi theo chuyển hướng HTTP hoặc proxy từ biến môi trường. Nó tự dựng endpoint cố định `POST /api/ecosystem/sources/{binding}/events` và ký đúng nội dung JSON trong `X-OVF-Signature: sha256=<hex>`. [Bảy trường hợp đồng v1](house-numbering-assignment-events.md) là toàn bộ payload.

## Gửi lại và đối soát

Mỗi lượt gửi giữ cùng event UUID, UUID phân công, phiên bản và thời điểm nguồn. GIS chỉ xác nhận một biên nhận khi Framework trả `201` với `{"status":"recorded"}` hoặc `200` với `{"status":"replay"}`. Nếu kết nối bị ngắt sau khi Framework ghi, lần chạy tiếp theo có thể gửi lại cùng event và Framework giữ một biên nhận. Những lần lỗi giữ sự kiện trong hàng đợi, với lịch gửi lại tăng từ 10 giây đến tối đa 640 giây. Khóa giữ lấy sự kiện hết hạn sau 60 giây khi tác vụ bị ngắt. Biên nhận trễ không ghi đè lượt giữ mới.

Dùng `received`, `retry_scheduled` và `lease_lost` của CLI cùng `received_at`, `attempts`, `next_attempt_at` và `last_http_status` trong `house_numbering.assignment_relay_delivery` để kiểm tra. Mã 401 thường cần kiểm tra khóa ký hoặc ánh xạ nguồn. Mã 409 cần đối chiếu đúng event UUID và phiên bản với Framework. Giữ sự kiện và trạng thái gửi trong lúc xử lý lỗi.

Khi dừng tích hợp, tắt lịch chạy và đặt `enabled=false` cho nguồn đó. Thao tác này ngăn nhận thêm lượt gửi. Một lượt đã bắt đầu có thể đang trên đường tới Framework. Giữ hàng đợi và trạng thái giao khi quay về bản ứng dụng cũ. Down migration sẽ từ chối xóa cấu hình hoặc lịch sử đã có. Cần giữ bản sao lưu được duyệt và đối soát các biên nhận trước khi thay đổi schema lưu trữ.

## Kiểm thử và phạm vi

Job `survey-assignment` của **CI Core - focused development** tạo phân công thật trên GIS/PostGIS riêng, chạy Framework native với một cơ sở dữ liệu riêng, rồi gửi qua HTTPS loopback. Job kiểm chứng từ chối nguồn khác, từ chối khóa sai, lưu lịch gửi lại, hai tác vụ chạy đồng thời, giữ một biên nhận khi mất xác nhận, và ngừng gửi khi thu hồi đăng ký. Rauthy và môi trường Live giữ các cổng nghiệm thu riêng. Phạm vi relay này áp dụng cho `survey_assigned`.
