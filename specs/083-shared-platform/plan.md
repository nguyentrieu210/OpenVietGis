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

A1 còn kiểm tra trên host native, các component ngoài tùy chọn giao diện, khả năng tiếp cận và visual regression theo SPEC 077/082. A3 còn chạy host Flutter được generate, thiết bị thật, profile Web và Desktop cho từng họ tính năng. A2/A4 còn đối chiếu oracle độc lập, thực thi DB/object store và port tiếp các đường Python. A5 đợi các gate nguồn trước khi chạy nghiệm thu toàn hệ thống.
