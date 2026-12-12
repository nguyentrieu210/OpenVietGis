# Nghiệm thu vòng đời khảo sát GIS trong staging

Nghiệm thu dùng job GitHub Actions riêng, PostGIS của job và dữ liệu tổng hợp từ hai nguồn tham chiếu có sẵn. Runner tạo một dự án GIS qua API. Hai phiên riêng biệt đại diện cho quản lý và người khảo sát. Phiên được cấp qua fixture định danh SPEC 085 trực tiếp trong cơ sở dữ liệu tạm. Phần này kiểm thử quyền, phiên và CSRF thực tế của GIS; đăng nhập Rauthy liên ứng dụng có job riêng.

API đăng ký dữ liệu tham chiếu, tạo lớp bản đồ, tuyến và công trình. Người khảo sát đọc `point-000001` qua API đối tượng bản đồ với `content_revision`, `schema_revision` và CRS được xác định rõ. Điểm kiểm soát tổng hợp `(106.6, 10.7)` theo EPSG:4326 nằm trên tuyến mẫu. Người khảo sát ghi trực tiếp tọa độ đã đọc, với độ chính xác GPS tổng hợp 3 m. Runner đọc lại hồ sơ GIS để đối chiếu người ghi, người gửi, tọa độ và độ lệch. Quản lý duyệt, gắn hồ sơ và chốt một công trình. Người khảo sát nhận 403 khi tự duyệt hoặc chốt. Gửi lại yêu cầu chốt trả biên nhận cũ.

## Chạy trong GitHub Actions

Khởi động Docker Compose `postgres-test` với `COMPOSE_PROJECT_NAME` riêng của job. Dùng `OPENVIETGIS_TEST_DATABASE_URL` của database `openvietgis_test` trên `127.0.0.1:54330`, `OVG_HN_TEST_ADMIN_URL` cho role `openvietgis`, `OVG085_TEST_RUNTIME_URL` cho role `openvietgis_runtime` và `OVG085_TEST_ISOLATED=1`. Giữ các mật khẩu tổng hợp trong phạm vi job.

```bash
export OVG_GIS_STAGING_ENV=qa
export OVG_GIS_STAGING_WITNESS="$RUNNER_TEMP/gis-witness.json"
export OVG_GIS_STAGING_HOOK="$RUNNER_TEMP/integration-hook.sh"
bash tests/house-numbering/ecosystem-gis-stage.sh
```

Lệnh bọc migration native trong `run-with-test-database`, dùng môi trường `test` và chỉ đặt `OPENVIETGIS_HOUSE_NUMBERING_COMPLETION_CANDIDATE=1` cho tiến trình fixture này. Khóa cờ sản phẩm vẫn theo [quy tắc riêng cho hoàn thành](house-numbering-assignment-completion.md). Đường dẫn witness phải tuyệt đối, nằm dưới `RUNNER_TEMP` và dành cho một lượt chạy. Hook tùy chọn khi chỉ kiểm thử GIS. Workflow liên ứng dụng cần hook để chờ biên nhận thật ở từng mốc.

## Hợp đồng fixture

GIS cập nhật tệp witness JSON nguyên tử. Sau mỗi mốc, GIS gọi `bash "$OVG_GIS_STAGING_HOOK" "$phase" "$OVG_GIS_STAGING_WITNESS"` từ gốc checkout GIS. GIS chờ mã 0 trong tối đa 300 giây. Hook lỗi hoặc hết thời gian làm job thất bại.

| Mốc | Trường có trong witness | Việc của workflow chung |
| --- | --- | --- |
| `project-ready` | `version:1`, `phase`, `gis_organization_id`, `gis_project_id`, `gis_route_id`, `gis_building_id`, `gis_map_layer_id`, `coordinate:{x,y,crs_code}` | Đăng ký nguồn nhận Framework, ánh xạ dự án ERP, cấp login và chạy relay QA. |
| `survey-assigned` | Thêm `gis_assignment_id`, `assigned_event_id`, `assigned_revision` | Chờ Framework lưu đúng sự kiện giao việc trước khi GIS gửi khảo sát. |
| `survey-completed` | Thêm `gis_survey_id`, `completed_event_id`, `completed_revision` | Chờ Framework lưu biên nhận hoàn thành trước khi đối chiếu các bước ERP. |

Witness là bằng chứng giữa các bước CI. Framework và ERP áp dụng chính sách quyền và ánh xạ của từng ứng dụng. Chỉ [event v1 bảy trường](house-numbering-assignment-events.md) đi qua HTTPS và HMAC. UUID dự án, tuyến, công trình, người khảo sát, ảnh và tọa độ không thuộc sự kiện.

## Đăng ký relay QA

Tại `project-ready`, workflow tạo mật khẩu tạm bằng `openssl rand -hex 24` trong tệp riêng dưới `RUNNER_TEMP`, khai báo `OVG_GIS_RELAY_PASSWORD_FILE`, rồi gọi `bash tests/house-numbering/ecosystem-gis-relay-enroll.sh "$witness"`. Lệnh cấp đúng quyền cho login PostgreSQL `gis_ecosystem_relay_ci`, với một tổ chức GIS và `allow_completion=true` trong database tạm. Mã nguồn `OVG_SURVEY_RELAY_BINDING` mặc định là `gis-ecosystem-ci` và phải khớp cấu hình Framework.

Workflow chạy `ovg-ops survey-assignment-relay` theo lịch ngắn của job, với `OPENVIETGIS_ENVIRONMENT=qa`, `OVG_SURVEY_RELAY_COMPLETION_CANDIDATE=1`, DSN login riêng và [các biến HTTPS/HMAC](house-numbering-assignment-relay.md). Hook kiểm tra biên nhận theo ID, loại, tenant, resource và revision, rồi trả mã 0. Khi job kết thúc, workflow dừng tác vụ và xóa cụm PostGIS của job. Cấu hình phát hành và dịch vụ Live giữ cờ mặc định.
