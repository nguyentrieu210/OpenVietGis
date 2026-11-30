# Plan và bằng chứng thực thi SPEC 083

Baseline main b7c44880421a86da2a0650799af61d858e41df8a. Nhánh tích hợp codex/083-shared-platform. Chủ sở hữu và dependency theo A1–A5 trong spec.md. Các thay đổi hiện tại giữ nguyên schema, ABI và tuyến HTTP.

## Prompt triển khai từ trạng thái hiện tại

> Tiếp quản OpenVietGIS trên HEAD thực tế. Mục tiêu là hoàn thành toàn bộ phạm vi v1 đã duyệt cho Web, Studio desktop và Mobile. Dùng QGIS làm mốc cho biên tập, CRS, xử lý và in bản đồ, MapInfo cho trao đổi bảng và truy vấn không gian, AutoCAD cho hình học CAD, đơn vị, bắt điểm và khả năng mở lại bản vẽ. Với mỗi phép so sánh, chốt phiên bản, định dạng, thao tác và dung sai từ SPEC trước khi kết luận tương thích.
>
> Đọc CLAUDE.md, Constitution, roadmap, SPEC, plan, tasks, contract và ma trận nghiệm thu. Kiểm tra main, các PR và SHA thực tế. Với từng yêu cầu, ghi trong ma trận có sẵn nền tảng chịu trách nhiệm, điểm vào người dùng, dữ liệu thử, kết quả chuẩn, bằng chứng hiện có và phần còn thiếu. Phân biệt đã viết mã, đã chạy trên host, đã đối chiếu độc lập và đã đủ điều kiện phát hành. Ghi rõ mục đang bị chặn và điều kiện để kiểm lại.
>
> Bắt đầu bằng một dự án khảo sát xuyên suốt. Nhập GeoPackage, kiểm CRS và kiểu trường, sửa hình học và thuộc tính, đóng và mở lại, truy vấn độc lập, xuất bản đồ A4. Đưa cùng dự án qua Web/PostGIS và Mobile, sửa offline, tạo xung đột, kết nối lại và khôi phục. Đối chiếu ID, hình học, thuộc tính, revision, quyền và nội dung bản in sau từng bước. Sau đó áp dụng cùng cách làm cho CAD/3D, raster/UAV, processing, tìm kiếm/dẫn đường, plugin, nghiệp vụ và AI/MCP theo thứ tự phụ thuộc trong ma trận.
>
> Với từng bước còn thiếu, chạy ca nhỏ nhất tái hiện vấn đề bằng điểm vào thật. Sửa ở module sở hữu hành vi, tái sử dụng lõi Rust và contract hiện có. Refactor khi có lỗi, hành vi khác nhau giữa host hoặc số đo xác định được nguyên nhân. Chạy lại ca vừa sửa, kiểm caller bị ảnh hưởng và thực hiện gate của module. Ghi SHA, môi trường, dữ liệu, lệnh, kết quả và artifact để người khác chạy lại được.
>
> Giữ PR đang triển khai ở Draft. Khi hoàn tất phạm vi của ứng viên tích hợp, chạy full CI, nghiệm thu độc lập, kiểm bảo mật, cài mới, nâng cấp, khôi phục và rollback theo profile phát hành. Chỉ merge ứng viên đủ điều kiện. Báo cáo bằng các quy trình người dùng đã thực hiện được trên từng nền tảng và những phép thử còn mở.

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

### In bản đồ sau khi mở lại GeoPackage

Mã ứng dụng `35cb7141`. Trong dự án GIS đang mở ở Studio, chọn **In & xuất bản**, đặt tiêu đề, xem khung bản đồ ngang hoặc dọc, rồi chọn **Xuất PDF A4**. Bản in dùng các lớp đang hiển thị, lưới kinh vĩ tuyến tùy chọn, chú giải, hướng Bắc và tỷ lệ gần tâm khi góc nhìn cho phép. Host kiểm tra phiên bản tất cả lớp vector của dự án trước khi lưu và giữ nguyên tệp đích nếu tên đã tồn tại.

Trên Windows với QGIS Processing 3.44.15, bài `studio_prints_reopened_geopackage_as_a4` dùng lại lớp khảo sát đã sửa và mở lại từ đĩa. Chromium chạy giao diện Studio từ bản build desktop, với dữ liệu viewport lấy từ Host thật qua IPC fixture. Trên cả hai ảnh đưa vào PDF, phép chiếu Web Mercator độc lập tìm thấy điểm mới [106.5, 11.25] và điểm đối chứng [105, 10]. Vị trí cũ [106, 11] không còn ký hiệu điểm. Rust đóng gói và ghi hai PDF. Poppler đọc mỗi tệp thành một trang A4 và render được lưới, hai điểm, chú giải, thanh tỷ lệ và hướng Bắc. Hộp thoại lưu của bản cài native, trình in hệ điều hành và bản in vector vẫn cần bằng chứng riêng.

Để chạy lại, chuẩn bị QGIS, Chromium của Playwright và môi trường SPEC 074. Build package web với `VITE_OVG_DESKTOP=1`, đặt `QGIS_PROCESS` thành đường dẫn launcher, rồi chạy từ root:

```sh
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml studio_prints_reopened_geopackage_as_a4 -- --ignored --nocapture
```

Đặt `OVG_STUDIO_PRINT_EVIDENCE` tới một thư mục trống nếu cần giữ các PDF để chạy `pdfinfo -box` và `pdftoppm`. Các kiểm tra lớp đóng, lớp khác dự án, pin trùng và revision cũ chạy trong bộ Rust mặc định. Bài Chromium Studio cũng đã kiểm lại sáu kích thước cửa sổ, thao tác biên tập và đóng đúng dự án. Trên cùng mã nguồn, Web qua 445 bài Vitest và 87 bài Node, SDK qua 103 bài, spatial-workspace qua 54 bài, E17 qua 5 bài.

Android ARM64 debug đã tạo typed bindings, chạy analyzer và native bridge tests, build và upload APK cho `7ffdefe1` trong [CI 46443053624](https://github.com/nguyentrieu210/OpenVietGis/actions/runs/46443053624). Phạm vi của kết quả này là commit Android đã ghi.
