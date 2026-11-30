# Plan và bằng chứng thực thi SPEC 083

Baseline main b7c44880421a86da2a0650799af61d858e41df8a. Nhánh tích hợp codex/083-shared-platform. Chủ sở hữu và dependency theo A1–A5 trong spec.md. Các thay đổi hiện tại giữ nguyên schema, ABI và tuyến HTTP.

## Các bước triển khai

1. Đối chiếu component theo entry Web/Studio/Flutter và lập bản đồ command, token, trạng thái và callback nghiệp vụ. Tách phần hiển thị dùng chung, giữ riêng persistence và transport của host. Kiểm chứng tùy chọn cũ và trạng thái disabled/busy qua UI.
2. Áp dụng kiểm kê trong docs/integration/rust-native-port.md. Với từng engine, chạy cả ca thành công và từ chối. Cổng E15 đầu tiên gồm so bytes, PostGIS phân quyền, xuất hai dự án, thông tin riêng tư và vòng đời artifact. Luồng native chỉ nhận bản ghi từ storage đã kiểm quyền.
3. Chạy journey GIS, offline/reconnect, navigation, CAD/3D, plugins, AI/MCP và UAV ở từng host trong spec.md. Dùng shared golden cho CRS, revision và dữ liệu; ghi riêng frame, bộ nhớ, semantics và native IPC theo host.
4. Sau khi đủ phạm vi, nghiệm thu integrated HEAD theo hợp đồng của từng module, ký gói và diễn tập rollback. Chỉ công bố capability có đủ bằng chứng ở host tương ứng.

## Development checks

Code head 20c8891aa7f05db87f103be98bc34db71f578847. Commit UI ef4c794d, native API a7600def, Flutter 20c8891a. Máy Windows x64, Node 26.13.1, pnpm 12.21.0, Rust 1.85.1, Flutter 3.50.0. Build và browser thực hiện trên cùng nội dung nguồn trước commit; Rust module test và fmt đã chạy lại tại head.

| ID | Lệnh / kết quả | Phạm vi và giới hạn |
|---|---|---|
| A1-WEB | `VITE_OVG_DESKTOP=0 pnpm --filter @openvietgis/web-next build`; preview rồi `node spec077-baseline-smoke.mjs`, exit 0, build 975eb093a43cb6fb62eddb82 | Chromium: theme/density tài khoản, reload, bảng ảo, bản đồ phụ, đổi layout, CAD, dialog bàn phím. API fixture. |
| A1-STUDIO | `VITE_OVG_DESKTOP=1 pnpm --filter @openvietgis/web-next build`; `node spec077-desktop-appearance-smoke.mjs`, exit 0, build 7f2cbe4afeb5729923660fac | Chromium: mở menu giao diện qua toolbar, chọn dark/light, touch 48px và đọc lại sau reload. IPC giả lập; cần native WebView. |
| A2-CSV | `cargo test --locked -p openvietgis-api-rust --lib house_numbering::`, exit 0, 4/4; `cargo fmt --all -- --check`, exit 0 | public_csv_matches_legacy_bytes, public_csv_limits_input_and_escaped_output và hai test báo cáo. BOM, CRLF, Unicode, quote, formula, trường thiếu và thứ tự theo request. Chưa có parity HTTP / role PostGIS / object store cho revision này. |
| A3-FLUTTER | Trong packages/ui-flutter: `flutter test test/components_test.dart --reporter expanded`, exit 0, 4/4 | Widget busy giữ tên cho screen reader; test registry, layer visibility, layout phone/tablet. Chạy flutter pub get trực tiếp trong apps/mobile-flutter báo thiếu rust_builder (exit 66). Shell cần host tạo bằng FRB 2.11.1; xem spec073-wave1-flutter.yml. |
| A4-PY | Baseline 783 đường dẫn .py; kiểm kê theo owner trong tài liệu port | CSV private, định dạng khác, CAD worker, migrations, kiểm thử và phần còn lại của backlog còn mở. |

## Truy vết gate còn mở

[Bảng nghiệm thu theo quy trình](tasks.md) nối các track của SPEC 030 với điểm vào sản phẩm, engine 064, nền tảng và phép đối chiếu.

A1 còn kiểm tra trên host native, các component ngoài tùy chọn giao diện, khả năng tiếp cận và visual regression theo SPEC 077/082. A3 còn chạy host Flutter được generate, thiết bị thật, profile Web và Desktop cho từng họ tính năng. A2/A4 còn đối chiếu oracle độc lập, thực thi DB/object store và port tiếp các đường Python. A5 đợi các gate nguồn trước khi chạy nghiệm thu toàn hệ thống.

## Kết quả phát triển ngày 30/11/2026

Nguồn ứng dụng đến commit `ab7990ee`. Các kết quả sau ghi phạm vi đã chạy trên Windows x64. Tiêu chí phát hành của từng host tiếp tục theo SPEC nguồn.

| Quy trình | Cách chạy lại | Kết quả quan sát |
|---|---|---|
| GeoPackage QGIS → Studio → QGIS | Trong manifest `apps/desktop/src-tauri/Cargo.toml`, chạy `cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml qgis_ -- --ignored --nocapture`. Chuẩn bị lockfile và icon theo spec074-wave1.yml. Đặt `QGIS_PROCESS` thành đường dẫn tuyệt đối tới launcher QGIS Processing trên Windows. | Hai bài dùng QGIS 3.44.15 đạt. QGIS tạo GeoPackage từ điểm có tên tiếng Việt và trường số. Host nhập, sửa, từ chối ghi với revision cũ, đóng, mở lại và xuất snapshot. QGIS đọc lại đúng một điểm [106.5, 11.25], stable ID, revision 2 và giá trị thuộc tính. Snapshot giữ thuộc tính nguồn trong một cột JSON. Còn kiểm schema dạng cột dùng để trao đổi, CRS chiếu, dữ liệu nhiều lớp, in bản đồ và đồng bộ Web/Mobile. |
| Chỉnh tọa độ DXF | Lệnh QGIS phía trên chạy cả `qgis_reads_reopened_snapped_coordinate`. Tại `apps/web-next`, chạy `node spec083-cad-snap-smoke.mjs` với Chromium của Playwright. | Chromium xác nhận bốn chế độ bắt điểm, khoảng cách theo pixel, selection, revision và phản hồi đọc đến muộn. SQLite thật lưu bản mới và giữ nguyên bytes bản gốc. QGIS đọc đúng POINT handle A, layer Survey, XY [106.5, 11]. Ca trình duyệt dùng IPC fixture, ca QGIS gọi backend Rust. Còn native WebView, hệ CAD độc lập, đơn vị và các entity ngoài POINT/LINE. |
| Lệnh trong Studio | Build `@openvietgis/web-next` với `VITE_OVG_DESKTOP=1`, rồi chạy `node spec074-studio-edit-smoke.mjs` trong package. | Chromium thực thi lệnh đóng qua menu Tệp trong dự án thứ hai. IPC chỉ nhận đúng handle thứ hai, dự án đầu vẫn mở. Bộ Playwright `@openvietgis/ui-react` đạt 40/40; E17 đạt 5/5. |
| Flutter và Rust FFI | Host được tạo bằng Flutter 3.50.0, FRB 2.11.1 và Rust 1.89.0 theo spec073-wave1-flutter.yml, với lib/test thật của repository. Build thư viện Rust release trước `flutter test`. | `flutter analyze --no-pub lib test` sạch. Rust host đạt 7/7. Flutter đạt 34 bài; một bài symlink có điều kiện bỏ qua trên Windows. Bài native tạo dự án, sửa hình học và mở lại qua DLL thật. Còn Android APK/thiết bị và iOS. |

### GeoPackage bàn giao cho QGIS

Mã ứng dụng `07fa1d45`. Trong Studio dùng **Nhập lớp từ GPKG → Giữ kiểu trường nguồn → Tạo lớp từ bảng**. Sửa điểm rồi chọn **Công cụ khác → Xuất lớp GeoPackage**. Tệp chứa các đối tượng hiện tại và các cột thuộc tính có thể truy vấn. Lệnh **Lưu bản sao GPKG** vẫn phục vụ khôi phục lịch sử của workspace.

Bài Rust `qgis_geopackage_edit_reopen_and_export` dùng QGIS Processing 3.44.15 trên Windows. Hai điểm đều có `rank = 3` và `area = 2.5`. Native Studio sửa một điểm thành [106.5, 11.25] và đổi `rank` thành 7. Sau khi đóng toàn bộ host và mở lại, QGIS chạy `native:extractbyexpression` với `rank = 7 AND area = 2.5`; chỉ điểm đã sửa xuất hiện, với tên tiếng Việt và đúng tọa độ. Bài thử cũng kiểm cột REAL toàn NULL, BOOLEAN bắt buộc, TEXT(40), revision và việc tệp bàn giao chỉ chứa dữ liệu hiện hành. Chạy lại theo lệnh QGIS ở bảng phía trên. Bài Chromium `spec074-studio-edit-smoke.mjs` đi qua hai nút nhập/xuất và kiểm handle của lớp đang chọn bằng IPC fixture.

Profile này xuất WGS84 XY và giữ kiểu logic văn bản, số nguyên, số thực và boolean của schema Studio. Hàng chưa có schema được suy kiểu từ dữ liệu thực; cột không thể xác định kiểu hoặc không thể biểu diễn chính xác cần được xử lý trước khi xuất. Còn nghiệm thu ngày/giờ, blob, ràng buộc SQL nguồn, CRS chiếu đầu ra, MapInfo và quy trình in/đồng bộ đa host.

Android ARM64 debug của commit trước `82b11633` đã build và qua kiểm tra đóng gói trên Linux. Artifact `ovg073-wave1-android-candidate` và receipt thuộc [lượt CI 46439708964](https://github.com/nguyentrieu210/OpenVietGis/actions/runs/46439708964). Nghiệm thu trên thiết bị thực vẫn mở.
