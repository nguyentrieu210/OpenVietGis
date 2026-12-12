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

## Vận hành theo lịch trên Linux

Mẫu [service](../../infra/prod/openvietgis-survey-assignment-relay.service.example) và [timer](../../infra/prod/openvietgis-survey-assignment-relay.timer.example) dành cho một nguồn `survey_assigned` trên systemd có `LoadCredential=`. Timer chạy lần đầu sau 30 giây và kích hoạt lại 30 giây sau khi phiên trước kết thúc. Service chạy mỗi lần một lô. `UnsetEnvironment=` loại cờ gửi hoàn thành khỏi tiến trình kể cả khi cờ có trong tệp môi trường. Môi trường QA dùng quy trình riêng. [systemd.exec](https://www.freedesktop.org/software/systemd/man/latest/systemd.exec.html) · [systemd.timer](https://www.freedesktop.org/software/systemd/man/latest/systemd.timer.html)

Trên máy đã được duyệt, tạo tài khoản hệ điều hành riêng `openvietgis-survey-relay` không đăng nhập. Dùng binary `ovg-ops` có SHA và checksum đã nghiệm thu tại `/opt/openvietgis/bin/ovg-ops`. Sao chép hai mẫu vào `/etc/systemd/system/` và bỏ hậu tố `.example`. Nếu cùng một máy vận hành nhiều nguồn, dùng tài khoản hệ điều hành và cặp unit riêng cho mỗi login PostgreSQL.

Tạo `/etc/openvietgis/survey-assignment-relay.env` và `/etc/openvietgis/survey-assignment-relay.hmac`, cả hai do `root` sở hữu và có quyền `0600`. Tệp môi trường chỉ chứa DSN login relay, origin HTTPS Framework, mã nguồn và biến tùy chọn CA/batch ở trên. Tệp `.hmac` chứa khóa ký. Giữ `OVG_SURVEY_RELAY_SIGNING_KEY_FILE` do unit cấp qua `LoadCredential=`. Cài CA riêng ở đường dẫn chỉ đọc cho tài khoản tác vụ nếu nguồn nhận yêu cầu. Kiểm tra nguồn Framework và binding PostgreSQL trước khi chạy.

```bash
sudo systemd-analyze verify /etc/systemd/system/openvietgis-survey-assignment-relay.{service,timer}
sudo systemctl daemon-reload
sudo systemctl start openvietgis-survey-assignment-relay.service
sudo journalctl -u openvietgis-survey-assignment-relay.service -n 30 --no-pager
sudo systemctl enable --now openvietgis-survey-assignment-relay.timer
systemctl list-timers openvietgis-survey-assignment-relay.timer
```

Nhật ký đếm lượt nhận, gửi lại và hết hạn giữ sự kiện. Đối chiếu `received`, `retry_scheduled`, `lease_lost` và nguyên nhân tổng quát của lỗi trong nhật ký. Lô trống là trạng thái bình thường. Khi cần kiểm tra tồn đọng, người vận hành được cấp quyền chỉ truy vấn tổng đếm và nhóm mã HTTP từ bảng trạng thái. Giữ DSN, chữ ký, thông tin người dùng, tọa độ và nội dung khảo sát ngoài nhật ký và phiếu hỗ trợ.

Để dừng lịch, chạy `sudo systemctl disable --now openvietgis-survey-assignment-relay.timer`. Chờ lô đang chạy kết thúc nếu điều kiện cho phép. Khi cần dừng ngay, tắt binding bằng `enabled=false` và chạy `sudo systemctl stop openvietgis-survey-assignment-relay.service`. Revoke chặn lượt lấy mới. Request HTTPS đã bắt đầu có thể đã ghi biên nhận và được đối chiếu theo cùng event UUID. Giữ outbox và bảng trạng thái. Khi phục hồi, kiểm tra SHA binary, nguồn nhận và biên nhận hiện có trước khi bật lại binding với cùng định danh. Việc phục hồi scheduler độc lập với down migration.
## Kiểm thử và phạm vi

Job `survey-assignment` của **CI Core - focused development** tạo phân công thật trên GIS/PostGIS riêng, chạy Framework native với một cơ sở dữ liệu riêng, rồi gửi qua HTTPS loopback. Job kiểm chứng từ chối nguồn khác, từ chối khóa sai, lưu lịch gửi lại, hai tác vụ chạy đồng thời, giữ một biên nhận khi mất xác nhận, và ngừng gửi khi thu hồi đăng ký. Rauthy và môi trường Live giữ các cổng nghiệm thu riêng. Phạm vi relay này áp dụng cho `survey_assigned`.
