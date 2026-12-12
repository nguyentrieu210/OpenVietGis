# Xử lý bản nháp QGIS bằng Rust

Chạy từ thư mục gốc của OpenVietGIS trên hệ điều hành và kiến trúc CPU của QGIS đích.

~~~sh
cargo build --locked --release -p ovg-qgis-snapshots -p qgis-plugin-packager
cargo run --release --locked -p qgis-plugin-packager -- --native --output dist/connector-native.zip
~~~

Gói native chứa thư viện Rust cùng nền tảng với trình đóng gói. Đối chiếu SHA-256 của ZIP trước khi cài trên hồ sơ thử nghiệm. Cài sạch vào thư mục riêng để tránh dùng nhầm thư viện từ bản cũ. Bỏ tùy chọn `--native` để tạo ZIP Python dùng chung cho các nền tảng.

PyQGIS giữ đối tượng và ID, sắp xếp thứ tự, so sánh giá trị gốc và truyền các cờ một byte qua `ovg_snapshot_v1`. Rust trả quyết định cho từng đối tượng khi đối chiếu ba phiên bản hoặc lập danh sách thay đổi, chặn xóa chưa xác nhận và kiểm tra giới hạn số thao tác. Trình kết nối chỉ dùng đường xử lý Python khi thiếu thư viện cho nền tảng hiện tại. Lỗi tải, sai phiên bản ABI hoặc lỗi xử lý của thư viện sẽ dừng thao tác. Máy chủ vẫn kiểm tra quyền và phiên bản trước khi ghi.

Chạy `cargo test --locked -p ovg-qgis-snapshots -p qgis-plugin-packager` và `python -m pytest -q tools/tests`. Quy trình qgis-connector kiểm thử cả mã Python và gói Linux có thư viện. Kiểm thử PyQGIS cần môi trường QGIS thật.
