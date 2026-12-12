# Liên kết dự án GIS với phiếu chi khảo sát trong ERP

## Thao tác trên trình duyệt

1. Đăng nhập OpenVietGIS trên trình duyệt và mở bản đồ của dự án được phép đọc.
2. Chọn **Kết nối phần mềm → Mở chi khảo sát trong OpenViet ERP**. Trang ERP mở trong tab mới, giữ nguyên tab bản đồ và bản nháp đang mở.
3. Đăng nhập ERP bằng phiên làm việc của ERP. Trong **Chi khảo sát GIS**, chọn phiếu chi nháp hiện hữu được phép sửa, đối chiếu dự án được gợi ý và xác nhận liên kết. Điều kiện ánh xạ và quyền sửa phiếu do ERP kiểm tra.
4. Dùng liên kết bản đồ từ phiếu chi để quay lại dự án. GIS kiểm tra phiên đăng nhập và quyền truy cập dự án khi mở bản đồ.

GIS hiện liên kết khi build web đã bật cấu hình ERP và danh mục kết nối xác nhận đúng tổ chức và dự án đang mở. Bản GIS Desktop, Flutter và chế độ hiện trường ngoại tuyến dùng các điểm vào riêng. Phiên bản thử nghiệm hỗ trợ luồng trên Workbench Web.

| Bước | Điều kiện | Hệ thống quyết định |
|---|---|---|
| Hiện liên kết từ bản đồ | Phiên GIS đang hoạt động, quyền đọc dự án và danh mục trả về đúng phạm vi | GIS |
| Gợi ý dự án cho phiếu chi | Phiên ERP đang hoạt động và tổ chức ERP có ánh xạ dự án phù hợp | ERP |
| Lưu liên kết | Người dùng có quyền sửa phiếu chi nháp hiện hữu và xác nhận lưu | ERP |
| Mở lại bản đồ | Phiên GIS đang hoạt động và còn quyền đọc đúng dự án | GIS |

## Hợp đồng điều hướng phiên bản 1

- Định danh dự án dùng cặp UUID `organization_id` và `project_id`. Dùng định danh ổn định từ GIS, kể cả khi tên dự án thay đổi.
- GIS mở `/` của origin ERP đã cấu hình, với hai tham số `ovg_org` và `ovg_project`. Phiên bản 1 được ngầm định trong URL điều hướng. Khi lưu tham chiếu, ERP dùng `{version: 1, organization_id, project_id}`.
- ERP xây URL về bản đồ trên origin GIS do ERP phê duyệt, theo đường dẫn `/app/organizations/{organization_id}/projects/{project_id}/map`.
- URL điều hướng chỉ chứa hai UUID dự án. Mỗi ứng dụng dùng phiên riêng để đánh giá quyền. UUID có thể xuất hiện trong lịch sử trình duyệt và nhật ký yêu cầu của ERP. Chỉ bật luồng ở môi trường đã phê duyệt chia sẻ hai định danh này.
- Mở URL là thao tác điều hướng. Việc cập nhật phiếu chi chỉ xảy ra khi người dùng xác nhận trong ERP. Dữ liệu bản đồ, tệp khảo sát, định danh đối tượng và revision nằm ngoài luồng này.

## Bật trên môi trường thử nghiệm

Đặt `VITE_OVG_ERP_ORIGIN` khi build frontend Web GIS. Giá trị là origin HTTPS chuẩn của ERP đã được chủ môi trường phê duyệt, ví dụ `https://erp.example.test`. Dấu `/` ở cuối là tùy chọn. Giá trị có thêm đường dẫn, truy vấn, fragment hoặc thông tin đăng nhập sẽ làm liên kết ẩn. Đây là cấu hình công khai của frontend.

Với bộ dựng web tiêu chuẩn, đặt biến môi trường trước lệnh `pnpm build:web` trong CI. Khi dựng image riêng cho môi trường đã duyệt, truyền cùng giá trị bằng `--build-arg VITE_OVG_ERP_ORIGIN=https://erp.example.test` cho `infra/prod/Dockerfile.web`. Các bản dựng mặc định để biến rỗng và ẩn liên kết.

Trước khi chạy thử, quản trị ERP cấu hình origin GIS được phê duyệt và ánh xạ đúng cặp UUID sang tổ chức ERP thử nghiệm. Chuẩn bị một phiếu chi nháp, một người dùng đủ quyền và một người dùng bị giới hạn ở tổ chức khác. Dùng dữ liệu tổng hợp.

## Nghiệm thu và tắt thử nghiệm

1. Với build đã bật cấu hình và tài khoản đủ quyền, mở **Kết nối phần mềm** bằng bàn phím và kích hoạt liên kết. Kiểm tra tab mới đi đúng origin ERP và có đúng hai tham số dự án. Kiểm tra tab GIS vẫn giữ trạng thái làm việc.
2. Kiểm tra việc mở link, đóng panel hoặc hủy xác nhận không thay đổi phiếu chi. Xác nhận trên nháp thử nghiệm rồi kiểm tra liên kết bản đồ trả về đúng dự án.
3. Dùng UUID của tổ chức khác, bỏ một UUID hoặc dùng tài khoản thiếu quyền ở mỗi hệ thống. GIS phải chặn truy cập dự án và ERP phải từ chối gắn một tham chiếu ngoài ánh xạ hoặc phạm vi quyền của phiếu chi.
4. Kiểm tra build mặc định, origin sai, yêu cầu danh mục thất bại và host ngoài Workbench Web. Liên kết phải ẩn.
5. Lưu SHA của hai bản dựng, kết quả kiểm tra và hai origin đã được duyệt. Chỉ mở rộng sau khi các điều kiện nghiệm thu của cả hai ứng dụng đạt.

Để tắt liên kết phía GIS, xóa giá trị cấu hình khỏi bản dựng web kế tiếp hoặc quay về image đã duyệt có cấu hình rỗng. Quản trị ERP có thể vô hiệu hóa ánh xạ thử nghiệm khi cần chặn các liên kết đã được chia sẻ. Đối chiếu phiếu đã liên kết theo quy trình ERP.
