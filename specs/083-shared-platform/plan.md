# Plan và bằng chứng thực thi SPEC 083

Baseline main b7c44880421a86da2a0650799af61d858e41df8a. Nhánh tích hợp codex/083-shared-platform. Chủ sở hữu và dependency theo A1–A5 trong spec.md. Các thay đổi hiện tại giữ nguyên schema, ABI và tuyến HTTP.

## Prompt triển khai từ trạng thái hiện tại

> Web và Desktop phải mở cùng một Workbench. Dùng chung cây thành phần giao diện, lệnh, bảng lớp, canvas, bảng thuộc tính và chợ plugin. Chọn nơi lưu và chế độ Online/Offline ở cấp dự án. Adapter máy chủ làm việc trong đúng tổ chức và quyền dự án. Adapter cục bộ ghi vào kho trên thiết bị. Khi đổi chế độ, giữ lớp, đối tượng đang chọn, vùng nhìn và các bản chỉnh chưa gửi. Kiểm chuyển cả hai chiều, mất mạng trong lúc ghi, xung đột revision và đóng/mở lại. Chỉ công nhận một luồng đã dùng chung sau khi đi qua hai đường vào thực tế và đối chiếu cả trạng thái lẫn dữ liệu.

> Tiếp quản OpenVietGIS trên HEAD thực tế. Mục tiêu là hoàn thành toàn bộ phạm vi v1 đã duyệt cho Web, Studio desktop và Mobile. Dùng QGIS làm mốc cho biên tập, CRS, xử lý và in bản đồ, MapInfo cho trao đổi bảng và truy vấn không gian, AutoCAD cho hình học CAD, đơn vị, bắt điểm và khả năng mở lại bản vẽ. Với mỗi phép so sánh, chốt phiên bản, định dạng, thao tác và dung sai từ SPEC trước khi kết luận tương thích.
>
> Đọc CLAUDE.md, Constitution, roadmap, SPEC, plan, tasks, contract và ma trận nghiệm thu. Kiểm tra main, các PR và SHA thực tế. Với từng yêu cầu, ghi trong ma trận có sẵn nền tảng chịu trách nhiệm, điểm vào người dùng, dữ liệu thử, kết quả chuẩn, bằng chứng hiện có và phần còn thiếu. Phân biệt đã viết mã, đã chạy trên host, đã đối chiếu độc lập và đã đủ điều kiện phát hành. Ghi rõ mục đang bị chặn và điều kiện để kiểm lại.
>
> Bắt đầu bằng một dự án khảo sát xuyên suốt. Nhập GeoPackage, kiểm CRS và kiểu trường, sửa hình học và thuộc tính, đóng và mở lại, truy vấn độc lập, xuất bản đồ A4. Đưa cùng dự án qua Web/PostGIS và Mobile, sửa offline, tạo xung đột, kết nối lại và khôi phục. Đối chiếu ID, hình học, thuộc tính, revision, quyền và nội dung bản in sau từng bước. Sau đó áp dụng cùng cách làm cho CAD/3D, raster/UAV, processing, tìm kiếm/dẫn đường, plugin, nghiệp vụ và AI/MCP theo thứ tự phụ thuộc trong ma trận.
>
> Nghiệm thu cả công việc của người dùng. Giao cho kỹ thuật viên GIS nhiệm vụ tìm đúng lớp, sửa một điểm và in bản đồ. Giao cho người vẽ CAD nhiệm vụ đặt đơn vị, bắt điểm, lưu và mở lại bản vẽ. Giao cho người đo ngoài hiện trường nhiệm vụ lưu khi mất sóng, kết nối lại và xử lý bản chỉnh chưa có biên nhận. Giao cho người duyệt nhiệm vụ nhận diện ai đã sửa gì, so các phiên bản và duyệt đúng bản. Với mỗi hành trình, ghi điểm bắt đầu, dấu hiệu giúp nhận biết đúng dự án/lớp/CRS, cách biết việc đã thành công và cách phục hồi khi thao tác sai.
>
> Thiết kế theo môi trường sử dụng. Web và Studio cần cây lớp, bảng thuộc tính và canvas phối hợp lựa chọn, menu/lệnh/phím tắt nhất quán, focus nhìn thấy và bản nháp còn nguyên khi đổi panel. Mobile cần bản đồ và công việc chính trong tầm chạm, vùng chạm ít nhất 48 logical px cho thao tác chính, phản hồi định vị/lưu/đồng bộ rõ ràng. Cho người dùng phân biệt được “đã lưu trên máy”, “đã gửi”, “chưa rõ máy chủ đã nhận” và “có xung đột”. Mỗi lỗi cần cho biết dữ liệu hiện ở đâu và hành động tiếp theo nào giữ được bản chỉnh. Dùng từ ngữ nghiệp vụ tiếng Việt, đặt mã kỹ thuật ở phần chi tiết.
>
> Với UI của từng host, dùng component và token hiện có theo SPEC 077–083. Kiểm thực tế với màn hình hẹp/rộng, chữ phóng lớn, giao diện sáng/tối, bàn phím và trình đọc màn hình phù hợp. Kiểm thứ tự focus và trả focus khi đóng hộp thoại, thông báo trạng thái, tương phản, thao tác không phụ thuộc riêng màu sắc và giảm chuyển động. Kiểm cả dữ liệu rỗng, đang tải, mạng chậm, mất quyền, hủy, lỗi giữa chừng và mở lại. Tác vụ chỉ đọc cần truy cập trực tiếp. Tác vụ làm mất bản chỉnh cần nêu hậu quả trước khi xác nhận.
>
> Để chấm UX, chụp màn hình tại đúng bước trước và sau khi sửa, rồi thử lại bằng đường vào bình thường. Ghi kết quả hoàn thành tác vụ, thời gian, số lần cần trợ giúp hoặc phải làm lại, khả năng tự khôi phục và lỗi mất dữ liệu. Ghi rõ số người, thiết bị, dữ liệu và điều kiện mạng khi có thử nghiệm người dùng. Tách quan sát tự động, đánh giá chuyên gia và thử với người dùng thật. Mỗi hàng trong ma trận cần có cả bằng chứng chức năng và bằng chứng sử dụng trên host đó.
>
> Với từng bước còn thiếu, chạy ca nhỏ nhất tái hiện vấn đề bằng điểm vào thật. Sửa ở module sở hữu hành vi, tái sử dụng lõi Rust và contract hiện có. Refactor khi có lỗi, hành vi khác nhau giữa host hoặc số đo xác định được nguyên nhân. Chạy lại ca vừa sửa, kiểm caller bị ảnh hưởng và thực hiện gate của module. Ghi SHA, môi trường, dữ liệu, lệnh, kết quả và artifact để người khác chạy lại được.
>
> Giữ PR đang triển khai ở Draft. Khi hoàn tất phạm vi của ứng viên tích hợp, chạy full CI, nghiệm thu độc lập, kiểm bảo mật, cài mới, nâng cấp, khôi phục và rollback theo profile phát hành. Chỉ merge ứng viên đủ điều kiện. Báo cáo bằng các quy trình người dùng đã thực hiện được trên từng nền tảng và những phép thử còn mở.

> Web và Desktop phải dùng cùng một GIS Workbench. Dùng chung mã giao diện cho ribbon, lệnh và phím tắt, cây lớp, canvas, bảng thuộc tính, thanh trạng thái, hộp thoại và chợ ứng dụng. Với cùng kích thước cửa sổ và quyền truy cập, một thao tác phải có cùng tên, vị trí và kết quả trên hai host. Tách nơi lưu dự án qua adapter hiện có. Web lưu qua API dự án, Desktop hỗ trợ mở, lưu, lưu bản sao và mở lại từ đĩa. Mọi thay đổi từ xa phải qua xác thực, quyền dự án và kiểm tra revision. Nghiệm thu bằng cùng một bộ dữ liệu, phím tắt, ảnh và kết quả mở lại trên cả hai host.
>
> Với Mobile, dùng vTools Survey Pro làm mốc thao tác ngoài hiện trường theo SPEC 079. Từ bản đồ, người đo phải tìm được tâm ngắm, hệ tọa độ, độ chính xác GPS, chức năng ghi điểm/đường/vùng, đo và đính ảnh. Thử mất tín hiệu rồi mở lại dự án, đồng bộ và xử lý xung đột. Chấm từng bước trên điện thoại thật, với dữ liệu đo có thể đối chiếu.
>
> Nghiệm thu chợ ứng dụng theo SPEC 075 từ hai phía. Tác giả đóng gói, khai báo quyền, phiên bản và host hỗ trợ, gửi duyệt và phát hành bản cập nhật. Người dùng tìm plugin, xem khả năng tương thích, giấy phép và quyền, cài theo tổ chức, bật cho dự án và chạy lệnh ngay trong workbench. Kiểm lại trên từng host đã khai báo, kể cả sau cập nhật, thu hồi quyền và gỡ plugin. Ghi rõ dữ liệu và thay đổi có thể quan sát được sau mỗi lệnh.
>
> Dùng cùng một Workbench cho Web và Studio. Khi chuyển máy, người dùng tìm lớp, gọi lệnh, quản lý plugin và đọc kết quả ở cùng vị trí. Kiểm bằng cùng một kịch bản trên trình duyệt và bản Studio đóng gói. Nút Lưu phải cho biết tên dự án, nơi dữ liệu được lưu, revision và cách mở lại. Nghiệm thu bằng cách đóng ứng dụng, mở lại, rồi so bản chỉnh thực tế trên PostGIS và SQLite. Khi host chưa hỗ trợ một lệnh, giải thích ngay tại thao tác đó.
>
> Giao cho người dùng nhiệm vụ tìm plugin theo tên tiếng Việt có dấu và không dấu, kiểm nhà phát hành, đọc quyền, cài vào đúng dự án, chạy một lệnh, kiểm kết quả rồi gỡ. Lặp lại trên từng host có hỗ trợ. Với Mobile, thử thao tác một tay trên bản đồ ngoài trời, nhập điểm bằng GNSS, chụp ảnh, lưu khi mất mạng và tìm lại sau khi khởi động lại. Ghi thiết bị, phiên bản VTools Pro dùng đối chiếu, số lần chạm và bước nào người dùng phải nhờ trợ giúp.
>
> Ưu tiên UI/UX và luồng nghề nghiệp. Trên Flycam, thực hiện trọn quy trình đo ảnh theo Agisoft Metashape Professional. Người đo phải biết ảnh nào tham gia, điểm nào dùng để khớp, điểm nào kiểm tra độc lập, sai số bao nhiêu mét và sản phẩm thuộc lần xử lý nào. Chọn bước chuyển Rust theo trở ngại đang gặp trong tác vụ đó. Nghiệm thu bằng cách thực hiện quy trình trên bộ ảnh có quyền sử dụng và kiểm tra lại kết quả từ công cụ đối chứng.
>
> Giao cho tổ khảo sát một chuyến bay từ đầu tới cuối. Trên Mobile, ghi và chia sẻ sổ mốc. Trong Studio, nạp ảnh và sổ mốc, đánh dấu cùng một mốc trên nhiều ảnh, đưa một số mốc sang nhóm kiểm tra độc lập rồi chạy căn chỉnh. Cho kỹ thuật viên tìm điểm có sai số lớn, mở đúng ảnh để sửa và so báo cáo giữa hai lần chạy. Từ cùng Workbench trên Web và Desktop, mở bình đồ và mô hình cao độ, kiểm CRS và đo lại một đoạn chuẩn. Với công cụ chuyên sâu do plugin cung cấp, thử tìm trong chợ, đọc yêu cầu về dữ liệu và phần cứng, cài vào dự án rồi chạy lệnh trên dữ liệu mẫu. Ghi rõ bước nào đã có giao diện, bước nào đã tạo sản phẩm có thể kiểm tra và bước nào còn cần triển khai.
>
> Chuyển toàn bộ Python do dự án sở hữu sang Rust native. Kiểm kê cả nguồn, migration lịch sử, generator, kiểm thử, đoạn nhúng, subprocess, image và workflow. Ưu tiên đường production, thay cả caller và đối chiếu bằng dữ liệu cũ trước khi gỡ Python. Kiểm lại nâng cấp từ DB hiện hữu, rollback, CRS, quyền, giao thức, artifact và hành vi lỗi. Với SDK bên ngoài bắt buộc interpreter, ghi rõ ràng buộc host và thiết kế điểm tích hợp native. Chỉ đánh dấu hoàn tất khi đã kiểm cả mã được Git theo dõi lẫn môi trường dựng và chạy sản phẩm.

## Các bước triển khai

Khi thay một đường chạy Python, lập hai danh sách ngay tại hàng nghiệm thu của chức năng. Danh sách thứ nhất ghi thao tác nào từ Workbench, Desktop, Mobile hoặc plugin đã gọi Rust và dữ liệu nào đọc lại được. Danh sách thứ hai ghi tình huống nào còn khởi chạy interpreter và cách tái hiện. Thử trực tiếp binary Rust với fixture thuộc phạm vi native để phát hiện trường hợp kiểm thử đi vòng qua adapter cũ. Chỉ gỡ adapter khi mọi caller của nó đã chuyển và đã chạy lại với dự án cũ.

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
| A4-PY | Baseline 783 tệp, còn 777 sau khi chuyển bốn bước dựng Android. CSV private dùng Rust và có mẫu so byte từ worker cũ. | Còn đối chiếu API/PostGIS và quyền tải artifact trên SHA mới, các định dạng khác, CAD worker, migration và các nhóm trong kiểm kê. |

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

### Khảo sát ngoại tuyến trên Web và API Rust

Trên Windows với PostGIS thật, cùng tài khoản và gói do API Python phát hành, hai API trả về cùng 942 byte snapshot. Người chưa đăng nhập nhận 401, người ở tổ chức khác nhận 404 và chủ gói nhận 403 sau khi thu hồi. SQLite CLI đã được thay bằng chế độ đọc riêng của binary Rust.

Trong Chromium, người khảo sát mở khóa gói, ngắt mạng, sửa thuộc tính và thêm một điểm. Sau khi đóng hẳn trình duyệt và mở lại khi vẫn mất mạng, cả hai bản nháp còn nguyên. Có thể ẩn, hiện và chọn điểm mới ngay trên bản đồ. Đã kiểm tra bố cục Web ở chiều rộng 1024 và 390 CSS pixel. Nghiệm thu ứng dụng điện thoại cài thật và desktop đóng gói vẫn mở.

Tại commit `a9ec4549`, [Flutter ARM64](https://github.com/nguyentrieu210/OpenVietGis/actions/runs/46452290816) và [FRB Android probe](https://github.com/nguyentrieu210/OpenVietGis/actions/runs/46452289187) đều qua.

### Từ đo ngoại tuyến đến biên nhận máy chủ

API Rust phát hành GeoPackage từ PostGIS. Chromium mở gói, ngắt mạng, sửa thuộc tính, thêm điểm rồi đóng hoàn toàn. Khi mở lại và có mạng, hai thao tác được ghi cùng một nhóm. API cũ và API Rust đều trả lại biên nhận đó khi gửi lại. Giao diện hiển thị số điểm mới và số bản sửa, có thể mở chi tiết biên nhận. Khi phiên đăng nhập hết hạn, liên kết về dự án mở được trang đăng nhập. Đây là kết quả của Web và API trên Windows. Kiểm tra trên điện thoại đã cài vẫn thuộc A3.

Android ARM64 tại 858b60a3 đã dựng APK và chạy các bước kiểm thư viện, ABI và chữ ký debug trong [CI 46457574998](https://github.com/nguyentrieu210/OpenVietGis/actions/runs/46457574998).

### Xuất lớp dự án để mở trong GIS khác

Hai lựa chọn **GeoPackage** và **Shapefile** trong hộp thoại xuất toàn lớp dùng API E07. Đã kiểm tra từ HTTP qua PostGIS đến tệp tải xuống và mở lại bằng GDAL trên Windows. Tệp mẫu có điểm ở kinh độ 106.65, vĩ độ 10.75, thuộc tính `Alpha` và EPSG:4326. Bộ đọc độc lập xác nhận kết quả của API Python và Rust. Bộ kiểm thử E07 còn đối chiếu vòng nhập GeoJSON rồi xuất cả hai định dạng nhị phân. Phạm vi này chưa gồm trình nhập tệp nhị phân và ứng dụng cài trên thiết bị.

Android ARM64 đã qua [CI 46462233033](https://github.com/nguyentrieu210/OpenVietGis/actions/runs/46462233033) tại `2ae9b0a5`. CLI dựng host iOS dùng Rust để cấu hình deployment target tối thiểu 15.5 mà MapLibre yêu cầu và khai báo quyền định vị khi sử dụng.

### Chọn lớp và gán CRS khi nhập GeoPackage

Trong **Quản lý nguồn dữ liệu → Vector**, người dùng chọn một lớp từ danh mục, xem tên trường nguồn, mã trường sau khi nhập và kiểu dữ liệu. CRS đã nhận diện được khóa. Với lớp thiếu thông tin hệ tọa độ, người dùng chọn CRS nguồn và kiểm tra lại. Xác nhận chỉ mở sau khi báo cáo khớp lựa chọn hiện hành.

Trên Windows, Chromium đã nhập hai điểm vào PostGIS bằng API Rust, từ một GeoPackage có bốn mục gồm hai lớp đủ điều kiện. Đã mở bảng thuộc tính ở 390 và 1280 CSS pixel. Bài đối chiếu E07 còn kiểm 401 khi chưa đăng nhập, 403 khi thiếu CSRF, 404 giữa hai tenant, 409 khi fingerprint cũ, gửi lại cùng thao tác, xuất và nhập lại.

Để tái lập phần giao diện, build `apps/web-next` rồi chạy `node spec083-geopackage-import-smoke.mjs` trong thư mục đó. Dùng một dự án thử có quyền ghi. Khai báo `OPENVIETGIS_API_PROXY_PORT` cho API loopback, `OVG_IMPORT_ORG`, `OVG_IMPORT_PROJECT` và cookie phiên thử qua `OVG_IMPORT_SESSION`. Nếu cần giữ ảnh chụp, đặt `OVG_IMPORT_EVIDENCE` tới thư mục kết quả. Script tự tạo GeoPackage từ cùng fixture SQL đã dùng để đối chiếu hai bộ đọc.

Web và hai điểm nhập lớp cục bộ của Studio dùng cùng component **Lớp trong tệp**. Khi chỉ có một lớp phù hợp, ứng dụng chọn sẵn; với nhiều lớp phù hợp, người dùng chọn đích danh lớp cần nhập. Studio dùng thông tin chiều hình học và mã nguồn do native host trả về để khóa mục ngoài khả năng nhập. Bài Chromium `spec074-studio-edit-smoke.mjs` dùng bản build desktop và IPC fixture, kiểm cả bảng nguồn và dự án nhận lệnh tạo lớp. Việc khai báo CRS còn thiếu hiện chỉ được nghiệm thu trên Web. Native host cục bộ còn yêu cầu mã SRS đã đăng ký trùng với mã EPSG.

### Nhập Shapefile có thuộc tính tiếng Việt

Trong **Quản lý nguồn dữ liệu → Vector**, chọn ZIP rồi chọn lớp cần nhập. Khi tệp không khai báo bảng mã và DBF có chữ ngoài ASCII, Workbench yêu cầu chọn UTF-8, Windows-1258, Windows-1252 hoặc Latin-1. **Kiểm tra lại tệp** cập nhật báo cáo trước khi xác nhận. Bảng mã đã nhận diện từ CPG được hiển thị chỉ đọc.

Cùng bài Chromium `spec083-geopackage-import-smoke.mjs` thực hiện thêm luồng Shapefile ZIP từ mẫu khảo sát của bộ đọc Rust. Bài thử đổi giữa hai lớp có và thiếu CPG, kiểm việc khóa xác nhận khi thay bảng mã, rồi đọc lại các thuộc tính tiếng Việt và tọa độ từ lớp mới trong PostGIS. Nghiệm thu ở đây bao phủ Web và API E07 trên Windows. Luồng nhập Shapefile vào dự án cục bộ của Studio và ứng dụng điện thoại vẫn cần kiểm tra trên host tương ứng.

### QGIS · Tải và mở bản chỉ xem

Nút **Mở bản chỉ xem** tải GeoPackage trong một QgsTask. QGIS tiếp tục xử lý sự kiện trong khi tải và kiểm tra checksum. Mỗi lần mở nhận một tệp riêng trong thư mục đã chọn. Khi người dùng đóng hộp thoại hoặc đổi kết nối, kết quả cũ bị hủy trước khi thêm vào bản đồ. Plugin chỉ ghi nhận revision sau khi QGIS mở được lớp bằng OGR. Adapter lấy danh sách lớp và xuất lớp qua cùng cơ chế xác thực cho khóa dịch vụ, đồng thời kiểm quyền dự án và phạm vi GIS ở máy chủ.

Trên Windows, đã chạy gói ZIP của plugin bằng Qt/QGIS 3.44.15 ở chế độ offscreen, với API Rust và PostGIS riêng. Dùng credential viewer, chọn lớp có hai điểm và bấm nút hai lần. Cả hai lớp mở ở chế độ chỉ đọc, đúng EPSG:4326 và đúng thuộc tính. Tệp thứ nhất giữ nguyên checksum. Kiểm thử native `tools/smoke_qgis_native.py` còn hủy lượt tải đang chạy và kiểm tra việc dọn tệp tạm cùng revision của dự án cũ. Kết quả này bao phủ QGIS trên Windows; các host khác và phát hành plugin vẫn cần nghiệm thu theo SPEC.

### CAD · Xuất DXF và mở lại trên Web và Desktop

Cùng một yêu cầu xuất đường khảo sát bằng milimét nằm trong `fixtures/community-qa/cad-r2010-mm-export.json`. Trên Chromium, trình xem DXF của Web đọc đúng polyline, tên lớp **Đường_đo** và đơn vị **mm**. Một bản vẽ R12 do người dùng tạo được sửa, chuyển qua GIS rồi quay lại CAD, khôi phục bản nháp sau khi đóng trang và lưu thành phiên bản 3. Khi nhận biên nhận lưu, trình chỉnh sửa đợi tác vụ ghi nháp đang chạy trước khi dọn bản nháp của phiên bản cũ.

Trên Windows, ca `native_api_export_reopens_as_edited_project_asset` chạy bộ xuất API Rust, mở DXF bằng lõi CAD của Desktop, sửa đỉnh thứ hai, lưu thành phiên bản con rồi đóng và mở lại kho dự án. QGIS Processing đọc lại handle, tên lớp tiếng Việt và đỉnh cuối (11872100025, 1204100050) mm. Bản cha giữ nguyên từng byte. Cả hai luồng có thể chạy lại bằng cách đặt `OVG_TEST_API_BINARY` tới binary API đang nghiệm thu. Bài Desktop còn cần `QGIS_PROCESS`. Ca giao diện Studio trong `spec083-cad-snap-smoke.mjs` dùng Chromium và IPC mô phỏng để kiểm cách hiển thị đơn vị.

Web hiện cho xem tệp R2010 nhập vào và chỉnh sửa DXF R12 thuộc phạm vi đã duyệt. Đường sửa đỉnh trên Desktop dùng kho dự án cục bộ. Hai phép thử trên không bao phủ toàn bộ giao diện Desktop đóng gói, thiết bị di động hoặc các lệnh định vị và nhập DXF của E10.

### Nhập DXF từ Workbench

Trên Windows với PostGIS riêng, chạy `tests/rust-parity/e10_cad_dxf.py --candidate <binary> --browser` bằng môi trường parity và Chromium của Playwright. Bộ kiểm gọi CLI Rust với DXF R2010, R2013 và R2018 rồi đối chiếu thứ tự và loại hình học, tọa độ, tên lớp, handle, báo cáo mất dữ liệu, dung sai đường cong và fingerprint với API tham chiếu. Qua HTTP, xem trước trả 200, nhập thiếu xác nhận trả 422, nhập sau xác nhận trả 201. Các ca định vị, xuất bản nháp và so sánh bản vẽ cũng chạy trong bộ E10.

Từ dòng lệnh GIS trên Web, nhập `DXF`, chọn tệp có hai điểm và 26 chú thích, kiểm đơn vị và EPSG. Người dùng xem được handle và lớp CAD của cả 26 chú thích qua hai trang trước khi quyết định chấp nhận. Thay tệp làm mất hiệu lực xác nhận cũ. Sau khi xác nhận lại, API trả 201 và đọc lại được hai ID điểm từ lớp vừa tạo. Bài này dùng Chromium và API thật trên Windows. Việc mở cùng dự án trong Desktop đóng gói và trên điện thoại còn ở hàng nghiệm thu A1/A3.

### Menu và dòng lệnh GIS

Web và Studio dùng chung menu, bộ tìm công cụ, dòng lệnh và bảng ánh xạ mã nghiệp vụ. Ví dụ `ATTR` và `view.attributes` mở bảng thuộc tính. Nút nằm trong menu **Lớp** ở cả hai bản. Cụm từ tiếng Việt có thể tìm bằng chữ không dấu. Enter chỉ chạy trong ô tìm công cụ khi nhập đúng mã. Người dùng cũng có thể chọn kết quả bằng phím mũi tên. Mỗi host cung cấp danh sách lệnh và kiểm tra quyền, dự án và capability khi thực thi.

Hai bản build Vite chạy trên Chromium của Windows. Với Web, dùng fixture loopback của `qgis-parity-keyboard-smoke.mjs` và đặt `OVG_RIBBON_ONLY=1`. Với Desktop, dùng `spec074-studio-edit-smoke.mjs`, `spec074-studio-layer-smoke.mts` và `spec082-studio-resize-smoke.mjs` với `OVG_STUDIO_DIST` trỏ tới bản build Desktop. Ca thử mở bảng, trả focus về nút menu, giữ đúng dự án đích sau khi đóng tab và kiểm ở sáu kích thước cửa sổ. Fixture Desktop ghi từng lời gọi IPC. Ở màn hình chưa mở dự án, lệnh ATTR cho biết chưa khả dụng.

Với plugin Số nhà trên Web, chạy lại fixture với `OVG_PLUGIN071_ONLY=1 OVG_DIALOG072_ONLY=1`. Kiểm mở công cụ từ menu, di chuyển khung, đóng và mở lại, tìm theo “so nha” và `house_numbering`, chuyển giữa danh sách và thẻ, thu hồi kích hoạt. Dialog đã được kiểm từ rộng 360 đến 1920 px. Ca này dùng dữ liệu fixture, còn cài đặt plugin đã ký trên Desktop và điện thoại thuộc SPEC 075.

Trên Windows, `spec083-studio-webview2-smoke.mjs` đã chạy với EXE Tauri và IPC Rust thật. Ca thử tạo dự án, tạo lớp “Mốc nghiệm thu”, bấm lên bản đồ để ghi một điểm, nhấn Ctrl+K rồi nhập ATTR để đọc UUID, revision và tọa độ. Sau khi lưu cấu hình và đóng dự án, ca thử khởi động tiến trình Studio thứ hai, mở lại từ đĩa và đọc đúng ba giá trị qua **Lớp → Bảng thuộc tính**. GDAL 3.13.3 đi kèm QGIS 3.44.15 đọc độc lập tệp GeoPackage của lớp và xác nhận EPSG:4326 cùng đối tượng vừa lưu. Phạm vi là ứng dụng standalone Windows dựng ở chế độ dev với giao diện production nhúng, chưa nghiệm thu bộ cài.

Để tái lập ở thư mục gốc trên Windows, chuẩn bị icon và lockfile theo `spec074-wave1.yml`, dựng `apps/web-next/dist` với `VITE_OVG_DESKTOP=1`, rồi chạy PowerShell bên dưới. Mỗi lượt dùng mã ứng dụng QA riêng để bảo vệ kho dự án cá nhân. Có thể đặt `OVG_STUDIO_OGRINFO` tới `ogrinfo.exe` của QGIS để kiểm tệp độc lập.

```powershell
$env:OVG_STUDIO_QA_ID = "cloud.openvietgis.qa.ribbon." + [guid]::NewGuid().ToString("N")
$env:TAURI_CONFIG = @{ identifier = $env:OVG_STUDIO_QA_ID } | ConvertTo-Json -Compress
$env:CARGO_TARGET_DIR = Join-Path $env:TEMP "ovg-studio-qa-build"
$env:CARGO_PROFILE_DEV_DEBUG = "0"
cargo +stable build --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --features tauri/custom-protocol
if ($LASTEXITCODE) { throw "Dựng Studio thất bại" }
$env:OVG_STUDIO_QA_EXE = (Resolve-Path "$env:CARGO_TARGET_DIR/debug/openvietgis-desktop.exe").Path
node apps/web-next/spec083-studio-webview2-smoke.mjs
```

## Mở dự án từ Workbench

Trong menu **Dự án**, chọn **Mở dự án**, hoặc nhập `OPEN` vào dòng lệnh. Web và Studio GeoPackage dùng cùng hộp thoại tìm dự án và cùng ID `project.open`. Trên Web, chọn tên tổ chức để xem danh sách dự án được cấp quyền. Chọn một dự án để chuyển sang làm việc, hoặc nhấn Escape để quay lại bản đồ. Với tổ chức chưa có dự án, **Mở tổ chức** cho phép sang đó để tạo dự án. Studio đọc danh sách từ máy và dùng quy trình lưu, bỏ thay đổi hoặc hủy trước khi chuyển khỏi tài liệu có bản nháp.

Chạy `OVG_RIBBON_ONLY=1` với `apps/web-next/qgis-parity-keyboard-smoke.mjs` trên bản Web. Bài thử giữ bảng thuộc tính đang mở và URL hiện tại khi người dùng xem một tổ chức khác rồi hủy, sau đó mở một dự án thuộc tổ chức đó. Với bản Studio, `spec074-studio-edit-smoke.mjs` kiểm tìm kiếm, hủy và giữ bản vẽ đường, rồi bỏ bản nháp và mở dự án thứ hai qua IPC fixture. Bài WebView2 Windows ở phần trên dùng `OPEN` để mở lại dự án từ đĩa sau khi khởi động lại.

## Bàn giao số nhà từ Workbench

Trong menu **Plugin**, mở **Quản lý và đánh số nhà → Mở không gian → Nghiệp vụ số nhà → Tra cứu & bàn giao**. Các ô chọn xác định đúng trường gửi lên API. Danh sách trường công khai và trường hộ dân hạn chế được lưu riêng trong phiên mở hộp thoại. Khi đổi phạm vi, trường, định dạng hoặc mục đích, liên kết tải cũ biến mất. Có thể đối chiếu kích thước và SHA-256 ngay cạnh liên kết tải mới.

Trên Windows, chạy `tests/rust-parity/e15_full_parity.py --candidate <binary> --export-browser` với PostGIS thử riêng, API tham chiếu FastAPI, API Rust, kho artifact trên đĩa, Node 26 và Chromium. Hai API dùng cùng công trình tại (120.5, 42.25) trong EPSG:3857. Đối chiếu CSV công khai, GeoJSON và CSV hạn chế từng byte. Với DXF, ezdxf kiểm cấu trúc, tọa độ, đơn vị, nhãn tiếng Việt và chiều cao chữ 2.5. Cả hai API đọc lại được tệp do bên kia tạo. Sửa thửa đất tăng revision, lần tải cũ vẫn trả nguyên CSV, lần xuất tiếp theo chứa giá trị mới.

Bộ thử kiểm tài khoản khác tổ chức, người chỉ có quyền xem, yêu cầu thiếu mục đích và trường hạn chế trong gói công khai. So SHA trong nhật ký xuất và tải, tra nhật ký truy cập hạn chế theo mục đích và trường. Trên trình duyệt thật, tải DXF và Shapefile ZIP rồi mở lại, sau đó chọn riêng trường liên hệ và tải CSV hạn chế. Trường đã chọn và nội dung tệp khớp. Có thể chạy riêng phần đối chiếu API bằng `--native-exports-only`. Profile này dùng máy chủ và kho tệp cục bộ. Bản desktop đóng gói, thiết bị di động và các worker E15 còn lại cần bằng chứng riêng.

Shapefile ZIP gồm SHP, SHX, DBF, PRJ và CPG UTF-8. Với lớp có điểm, các tọa độ phải cùng hệ quy chiếu và có WKT trong PostGIS. Tên cột DBF tối đa 10 byte và phải phân biệt được sau khi rút gọn. Giá trị văn bản tối đa 254 byte, giữ nguyên ranh giới ký tự tiếng Việt. Biên nhận phân biệt số bản ghi được chọn và số điểm có tọa độ được ghi. Dùng thêm `--shapefile-30k` để dựng 30.000 công trình, xuất qua cả hai API, đọc từng tọa độ, thuộc tính, thứ tự và mã định danh rồi đối chiếu. Đây là phép thử độ đúng trên Windows. Chỉ tiêu độ trễ, bộ nhớ và đồng thời của toàn module vẫn theo ma trận E15.

Trên máy Windows thử nghiệm, đặt `OVG_OGRINFO` trỏ tới `ogrinfo.exe` của QGIS 3.44.15 để đọc trực tiếp ZIP do Chromium tải qua `/vsizip/`. GDAL đọc được EPSG:3857, tọa độ (120.5, 42.25) và giá trị “Thửa mới”. Một lượt POST xuất 30.000 điểm mất 6,29 giây với Rust debug và 2,02 giây với FastAPI trên cùng máy. Phép đo gồm truy vấn và ghi artifact, chưa xác định chi phí của từng bước.

## Nhập chứng cứ GeoJSON

Trong **Nghiệp vụ số nhà → Nhập & đối soát**, chọn tệp, khai báo mã EPSG của tọa độ nguồn và nhập tên cột chứa số nhà. Chọn **Nhập vào dự án** để ghi lô. Biểu mẫu hiển thị số dòng đã nhận, đã loại và lý do để người dùng tìm lại đối tượng trong tệp. Gửi lại cùng tệp, cùng ánh xạ, nguồn và CRS trả về biên nhận của lô cũ. Tệp gốc và quyền sửa dự án vẫn do API quản lý.

Chạy `tests/rust-parity/e15_full_parity.py --candidate <binary> --native-imports-only --export-browser` với PostGIS dùng riêng. Hai API lần lượt nhận GeoJSON UTF-8 có BOM và Windows-1258. Phép thử đối chiếu fingerprint, mã EPSG, thuộc tính tiếng Việt, ánh xạ tọa độ điểm, số chứng cứ trong PostgreSQL và kết quả gửi lại giữa hai API. Ca lỗi gồm mã hóa sai, thiếu EPSG, cấu trúc thuộc tính sai, hơn 50.000 đối tượng và tài khoản tổ chức khác. Kiểm thêm gửi lại lô CSV đã được API tham chiếu ghi.

Chromium đi từ menu Plugin đến biểu mẫu Workbench, chọn cột **Số khảo sát**, sửa mã EPSG sai rồi gửi lại. Tệp chứa hai đối tượng. Máy chủ ghi một chứng cứ **Cổng 12B**, báo thiếu số nhà cho đối tượng thứ hai. Nghiệm thu này dùng Web trên Windows, API Rust và PostGIS. Bản cài Studio và thiết bị di động còn cần kết quả riêng trong ma trận.

## Nhập bảng tính số nhà

Từ **Nhập & đối soát**, chọn tệp XLSX và ghép tên cột trên trang tính đầu tiên. Workbook có nhiều trang được đọc theo thứ tự khai báo trong Excel. Ô văn bản giữ số 0 ở đầu và ô công thức trả về giá trị đã lưu. Rust giữ nguyên tọa độ cột khi XML bỏ qua ô trống. Trang tính có tiêu đề trùng tên được trả về để người dùng sửa.

Mẫu [survey-sparse.xlsx](../../apps/api-rust/src/house_numbering/file_codec/fixtures/survey-sparse.xlsx) được tạo và mở lại bằng Microsoft Excel trên Windows. Mẫu có hai trang, tiêu đề tại B4 và D4. D6 chứa nguồn nhưng B6 trống. Trên Chromium, Workbench báo thiếu số nhà tại **dòng 6**, ghi **Số 12A** cùng nguồn **Sổ 12** từ công thức ở D8, và giữ nguyên **0017** cùng **Sổ địa chính** ở dòng 12. Kiểm trực tiếp bốn giá trị trong PostGIS sau khi gửi tệp lần hai.

Chạy `tests/rust-parity/e15_full_parity.py --candidate <binary> --native-imports-only --export-browser --xlsx-30k` với PostGIS riêng. Bài thử đổi tên XML của trang tính và bảng chuỗi trong gói, đối chiếu mã lô giữa hai API và kiểm từng số nhà trong lô 30.000 dòng sau khi gửi lại. Bài unit Rust kiểm giới hạn 50.000 dòng và tệp XLSX đời cũ chỉ chứa XML trang tính. Phạm vi hiện tại gồm API và Workbench Web trên Windows. Nghiệm thu Studio đóng gói và Mobile vẫn theo ma trận từng host.

## Nhập CSV số nhà

Từ **Nhập & đối soát**, chọn tệp CSV, ghép tên cột và nhập vào dự án. API Rust đọc trực tiếp UTF-8 và Windows-1258. Với tệp có nhiều dòng trong một ô, thông báo từ chối chỉ tới dòng bắt đầu bản ghi trong tệp nguồn. Dấu phân cách được nhận diện từ mẫu đầu tệp, tương thích với các tệp dùng dấu phẩy, chấm phẩy, tab và gạch đứng.

Chromium trên Windows đã nhập số **0009** từ tệp có BOM, một dòng trống và tham chiếu có dấu chấm phẩy cùng dấu xuống dòng trong ngoặc kép. Workbench báo thiếu số nhà ở **dòng 5**. PostGIS lưu nguyên số nhà và nội dung tham chiếu. Gửi lại tệp trả về lô cũ, và gỡ/cài lại plugin giữ lịch sử nhập.

Chạy `cargo test --locked -p openvietgis-api-rust --lib house_numbering::file_codec::csv_import` và `tests/rust-parity/e15_full_parity.py --candidate <binary> --native-imports-only --csv-30k --export-browser` với PostGIS thử nghiệm. Cả FastAPI và Rust đã tạo lô 30.000 số nhà trên cùng máy Windows rồi đọc lại lô của nhau. Đối chiếu từng giá trị sau khi gửi lại. Lần đo cục bộ gồm đọc tệp, ghi chứng cứ và trả biên nhận mất 6,12 giây với Rust debug và 15,28 giây với FastAPI. Bộ này chưa đo Desktop đóng gói hay Mobile.

## Nhập Shapefile số nhà

Từ **Nhập & đối soát**, chọn gói ZIP có một lớp, khai báo EPSG của tọa độ nguồn và ghép cột số nhà với trường DBF. Hệ thống kiểm tra mã EPSG trong PostGIS. Tọa độ điểm giữ nguyên đơn vị nguồn. Người dùng đối chiếu mã EPSG với hồ sơ đo hoặc PRJ đi kèm. CPG khai báo bảng mã của DBF. Khi thiếu CPG, bộ đọc dùng UTF-8.

SHP và DBF ghép theo vị trí vật lý. Nếu dòng thứ hai đã đánh dấu xóa, thuộc tính dòng thứ tư vẫn đi với điểm thứ tư. Có SHX thì kiểm từng vị trí và độ dài. Mỗi gói nhận tối đa 1.024 mục và 64 MiB sau giải nén. Mỗi lần nhập tối đa 50.000 bản ghi còn hiệu lực. Mẫu [ogr-survey.zip](../../apps/api-rust/src/house_numbering/file_codec/fixtures/ogr-survey.zip) được tạo bằng GDAL trên Windows, gồm một PointZ, một hình học rỗng, mã có số 0 đầu, chữ tiếng Việt và thuộc tính số, logic.

Chạy `cargo test --locked -p openvietgis-api-rust --lib house_numbering::file_codec::shape_import` và `tests/rust-parity/e15_full_parity.py --candidate <binary> --native-imports-only --shape-import-30k --export-browser` trên PostGIS thử nghiệm. Bài HTTP kiểm UTF-8 và Windows-1258, chỉ mục hỏng, hai lô 30.000 số nhà và gửi lại giữa hai API. Chromium xuất Shapefile từ plugin số nhà, thử một ZIP lỗi, nhập lại gói vừa xuất và đối chiếu **Số 12A** cùng **Thửa mới** trong PostGIS. Phạm vi kiểm tra là Web và API trên Windows. Desktop đóng gói và Mobile có cổng nghiệm thu riêng.

## Phát hành danh mục plugin v1

Trong **Xét duyệt Marketplace**, chọn một hồ sơ đã duyệt rồi **Xuất bản ghi đã duyệt**. Trình duyệt hiển thị đúng tên tệp vừa tải và hai lệnh Rust để chạy trên máy giữ khóa vận hành. Mặc định lệnh gộp yêu cầu danh mục đang phát hành và khóa công khai để xác minh. Chọn **Tạo danh mục đầu tiên** khi thiết lập mới. Tệp đầu ra là `catalog-next.json`. Cổng đọc chữ ký và nội dung danh mục đang phục vụ để xác định trạng thái **Đã phát hành**.

Bài `test_developer_portal_real_browser` theo hai tài khoản thử trên Chromium và PostGIS. Tác giả ký và gửi phiên bản, tài khoản có quyền xét duyệt xuất tệp, CLI gộp vào danh mục thử và ký. Sau khi thay tệp trong môi trường thử, tác giả làm mới trang để xem trạng thái. Dùng `cargo test --locked -p plugin-key-rotation --test marketplace_sign_cli` và ba bộ kiểm tra `test_marketplace_developers.py`, `test_partner_platform.py`, `test_marketplace_developer_browser.py` trong `apps/api/tests/integration/m3`. Bài trình duyệt cần `OVG_DEVELOPER_BROWSER_URL` trỏ tới bản Web thử. Nghiệm thu cài đặt và thu hồi plugin trên Desktop và Mobile tiếp tục theo ma trận 075.

Bài E14 đổi khóa bằng hai chữ ký qua API Rust sau khi phê duyệt. Cả hai API phải trả revision mới cho hồ sơ hiện tại và khóa lúc ký cho bản đã duyệt. So cùng các mốc thời gian UTC trên PostGIS đặt múi giờ Việt Nam.

Để chạy toàn bộ hành trình trên API Rust, đặt `OVG_DEVELOPER_BROWSER_URL` trỏ đến Web thử cục bộ rồi chạy `tests/rust-parity/e14_full_parity.py --candidate <api-binary> --review-browser <marketplace-sign>` với PostGIS thử nghiệm. Chromium tải bản ghi đã duyệt. CLI Rust gộp vào danh mục đang có, ký bằng khóa vận hành thử, rồi portal tải lại trạng thái. Bài thử so nội dung và thứ tự tất cả phiên bản cũ sau khi thêm phiên bản mới.

## Nhập chứng cứ số nhà từ DXF

Trong Workbench, mở plugin Số nhà, chọn **Nhập nguồn chứng cứ**, chọn tệp DXF và nhập EPSG nguồn. Với nhãn TEXT/MTEXT, cột số nhà mặc định là `raw_number`. Với block INSERT, người dùng có thể nhập tên thuộc tính của block. Các cột `_x` và `_y` là tọa độ chèn gốc. Điểm độc lập, nội dung định nghĩa block và nhãn của trang in không tạo chứng cứ. Hồ sơ vẫn giữ tệp gốc, cấu hình ghép cột và CRS của lô.

Chạy `cargo test --locked -p openvietgis-api-rust --lib house_numbering::file_codec::dxf_import`, dựng binary API, rồi chạy `tests/rust-parity/e15_full_parity.py --candidate <binary> --native-imports-only --dxf-30k --export-browser` với PostGIS thử nghiệm, môi trường parity và Chromium. Trong ca này, cấu hình của API Rust trỏ tới đường dẫn worker CAD Python không tồn tại. FastAPI dùng interpreter riêng để đối chiếu. Các tệp do ezdxf sinh ở R12, R2000, R2004, R2007, R2010, R2013 và R2018 kiểm tra từng hàng đầu ra, thứ tự, định dạng MTEXT, thuộc tính block trùng tên và tọa độ. Hai API được đối chiếu với dữ liệu UTF-8 và Windows-1258, EPSG bị thiếu, tệp hỏng và lỗi từng dòng.

Trên Windows, lô 30.000 nhãn mất 10,79 giây khi ghi qua FastAPI và 6,32 giây khi ghi qua Rust trong một lần chạy với cơ sở dữ liệu thử. Sau khi gửi lại qua API còn lại, truy vấn đủ 30.000 số nhà đúng giá trị, giữ các số 0 đầu và dùng lại cùng mã lô. Bài Workbench xuất một tệp DXF rồi nhập chính tệp đó vào EPSG:3857, kiểm biên nhận và dữ liệu đã ghi trong PostGIS. Phạm vi là nhập chứng cứ số nhà từ DXF dạng văn bản. Nghiệm thu chỉnh sửa bản vẽ CAD, DXF nhị phân và các host phát hành khác nằm ngoài kết quả này.

## Sổ cấp số nhà theo phương án

Trong plugin Số nhà, mở **Phương án**, chọn một dòng trong hàng đợi rồi chọn **Xuất danh sách số nhà Excel**. Workbench ẩn các liên kết của phương án trước ngay khi mở dòng khác. Khi quyền đọc bị từ chối, người dùng thấy thông báo lỗi và không thể dùng liên kết cũ. Tệp `numbering-register.xlsx` giữ tên tuyến, số 0 đầu, trạng thái nghỉ hiệu lực và dấu tiếng Việt.

Trên Windows, chạy `tests/rust-parity/e15_full_parity.py --candidate <api-binary> --native-exports-only --export-browser` với PostGIS thử. API Rust chạy với đường dẫn Python của worker trỏ đến tệp không tồn tại. So năm thành phần XML của sổ với API tham chiếu ở từng trạng thái dự thảo, chờ duyệt và đã duyệt nội bộ. Kiểm quyền khác tổ chức và tệp thực tải từ Chromium. Bài CLI riêng trong cùng lệnh so toàn bộ sổ 5.000 công trình, bằng giới hạn của một phương án, gồm giá trị bắt đầu bằng dấu công thức và số nhà dự kiến.

## In dự thảo và phụ lục số nhà

Trong Workbench, chọn phương án rồi tải quyết định hoặc phụ lục. Dự thảo giữ cảnh báo chưa ký kể cả khi phương án đã được duyệt nội bộ. Một phụ lục chứa tối đa 100 hồ sơ, 27 dòng trên một trang. Nếu phương án có hơn 100 hồ sơ, chọn khoảng cần tải trong **Phạm vi phụ lục**. Số thứ tự in bắt đầu từ 1 trong từng lô theo mẫu hiện hành. Người dùng có thể sao chép hoặc tìm tên đường và số nhà trong PDF.

Trên Windows, thêm `pypdf==7.2.0` vào môi trường kiểm thử, chạy `tests/rust-parity/e15_full_parity.py --candidate <api-binary> --packet-pdfs --export-browser`. Bộ thử so kích thước giấy và toàn bộ nội dung in trên một quyết định và bốn trang phụ lục với các trường mà mẫu FastAPI vẽ. Chạy API Rust với đường dẫn Python của worker không tồn tại. Dùng hai tổ chức, thử cả ba trạng thái duyệt, yêu cầu lô rỗng và tải hai tệp từ Chromium. Trên PostGIS, tạo phương án dự thảo có 101 công trình. Hai lần tải với offset 0 và 100 trả đủ 101 thửa đúng thứ tự, lần đầu bốn trang và lần sau một trang. Dùng Poppler dựng lại các trang mẫu để đọc dấu tiếng Việt, kiểm cột, lề và cảnh báo.

Bài `apps/web-next/house-numbering-proposal-packet-smoke.mjs` chạy với Web đã build và hai phương án mô phỏng 101 hồ sơ. Chọn hồ sơ 101 ở phương án dự thảo, đổi phạm vi phụ lục độc lập với lô QR ở phương án đã duyệt và kiểm tra phạm vi trở về đầu khi mở phương án khác. Các kiểm tra này bao phủ Workbench trên trình duyệt Windows. Nghiệm thu trên từng host phát hành vẫn theo ma trận chung.

## Quét tem số nhà từ bản in

Trong phương án đã duyệt nội bộ, chọn **Lô tem QR** khi có hơn 24 công trình. Workbench hiển thị số tem và số trang A4 thực tế. Mỗi trang có tối đa sáu tem. Bộ in theo lô tối đa 100 tem ở API. Cả API và tiến trình in kiểm tra quy tắc có căn cứ và số nhà còn hiệu lực. Khi số đã thay đổi hoặc bị thu hồi, người dùng phải rà soát lại trước khi in. URL giữ định danh tổ chức, dự án, nguồn và đối tượng. Khi mở URL, Workbench dùng quyền của người đang đăng nhập để đọc đối tượng.

Trên Windows, chạy `tests/rust-parity/e15_full_parity.py --candidate <binary> --scan-qr` cùng PostGIS thử. Môi trường đối chiếu dùng Poppler (`pdftoppm` trên PATH), pypdf 7.2.0 và zxing-cpp 3.2.0.post1. Đường dẫn Python của worker API Rust trỏ đến tệp không tồn tại. Bài thử dựng 17 trang ở 300 dpi và giải mã 100 tem theo đúng ô trên từng tờ, kể cả mã đối tượng có dấu, khoảng trắng, ký tự truy vấn và 128 ký tự Unicode ngoài BMP. Bài kiểm tra trên trình duyệt tải một PDF, quét ảnh trang ở 180 dpi rồi mở liên kết bằng phiên đăng nhập trên máy chủ thử. Bảng thông tin đối tượng phải hiện lớp “Công trình QR” và mã hệ thống `survey-1`. Chạy riêng Chromium với bộ dữ liệu 101 hồ sơ để kiểm lô cuối gồm 5 tem trên một trang. Đây là bằng chứng quét ảnh của bản in, còn kiểm bằng camera điện thoại và máy in vật lý trong nghiệm thu thiết bị.

## Hồ sơ theo từng công trình

Trong **Hồ sơ & biển số**, chọn công trình, loại hồ sơ và phiên bản biểu mẫu. Phiếu kiểm tra dùng được cả khi nhà chưa có số đã duyệt. Với biển số, định dạng là PDF. Khi chuyển công trình, lịch sử và liên kết tải thuộc về công trình đang chọn, kể cả khi lượt đọc trước trả về muộn.

Chạy `tests/rust-parity/e15_full_parity.py --candidate <binary> --documents` với PostGIS thử, Chromium và pypdf. Chromium phát hành ba hiện vật, đối chiếu SHA-256 khi tải, chuyển sang công trình thứ hai, thử in biển chưa duyệt rồi tạo phiếu kiểm tra dự thảo. Bài thử đọc lại phần chữ trong DOCX bằng XML, so với FastAPI, kiểm kích thước vật lý của biển và kiểm tài khoản ngoài dự án. Với đường trong EPSG:3857 và điểm GPS trong EPSG:4326, kiểm tra vị trí vòng tròn trên ảnh từng sơ đồ. Ảnh trong DOCX và PDF của cùng hồ sơ phải có cùng pixel.

PDF hồ sơ gồm phần thông tin có thể tìm kiếm và ba sơ đồ. DOCX giữ phần thông tin có thể chỉnh sửa, chèn ba ảnh PNG trong khổ giấy A4. Trên Windows, một bộ mẫu tiếng Việt đã mở lại bằng Microsoft Word và xuất ra bốn trang. Bản in vật lý và các host khác tiếp tục được kiểm theo ma trận phát hành.


## Đổi dự án SQLite trong Studio

Từ CAD, 3D, Phân tích, Plugin và In & xuất bản, mở hộp **Mở dự án** bằng menu hoặc `OPEN`. Tìm theo mã đầy đủ rồi nhấn Enter khi còn một kết quả. Studio đọc danh mục lớp và tài nguyên của kho đích trước khi đóng phiên hiện tại. Hủy thao tác hoặc bị trình CAD từ chối đóng phiên phải giữ bản nháp tại dự án nguồn.

Bài `apps/web-next/spec074-studio-edit-smoke.mjs` chạy Chromium với IPC fixture, kiểm bản nháp khi hủy, khi bị từ chối và sau khi chuyển thành công. Bài `apps/web-next/spec083-studio-webview2-smoke.mjs` chạy EXE Windows với hai kho SQLite thật. Giữ một handle trên kho đích, kiểm lỗi trong hộp chọn, mở lại khi handle được trả và chuyển về kho đầu từ Plugin. Bài Web `qgis-parity-keyboard-smoke.mjs` ở chế độ `OVG_RIBBON_ONLY=1` kiểm đổi tổ chức, lọc dấu tiếng Việt và mở bằng mã.

## Chợ plugin từ Workbench đến Studio ngoại tuyến

Web và Studio dùng chung thành phần danh mục, tìm kiếm, chế độ danh sách/thẻ, quyền và lệnh. Trong Chromium với phản hồi API mô phỏng, nhập `do dac duong` tìm được plugin đối tác, lọc theo trạng thái cài của dự án và thử lại sau khi tải lỗi. Trên Studio Windows đã đóng gói thử, mở danh mục trước khi chọn dự án, từ chối rồi đồng ý chạy lệnh, đọc tên lớp từ schema SQLite và số lớp trong dự án. Các lệnh trên máy dùng plugin đi kèm với Studio. Cài plugin đối tác trên Studio còn mở.

Android/iOS dùng tên hiển thị và tên nhà phát hành từ kết quả tìm kiếm của API Rust. API lọc theo host và phiên bản SDK trước khi trả kết quả. Đã kiểm Flutter analyzer và truy vấn metadata tổng hợp. Bằng chứng thao tác trên điện thoại và cài gói đối tác trên từng host vẫn cần bổ sung.

## Đo ảnh và nghiệm thu theo Metashape Professional

Dùng một chuyến bay và cùng dữ liệu camera, điểm khống chế, điểm kiểm tra, CRS và mốc cao độ cho cả hai bộ công cụ. Lưu phiên bản phần mềm, tham số, phần cứng và sai khác có giải thích. Mốc tính năng dựa trên [bộ công cụ Agisoft Metashape Professional](https://www.agisoft.com/features/professional-edition/) và [hướng dẫn Metashape Pro 2.3](https://www.agisoft.com/pdf/metashape-pro_2_3_en.pdf). Theo dõi phần đã chạy trên host trong [SPEC 076](../076-tile-native-photogrammetry/closure-status.md).

| Nhóm công cụ | Việc người dùng cần làm được | Bằng chứng nghiệm thu |
|---|---|---|
| Chuyến bay, camera và căn chỉnh ảnh | Nhập ảnh, xem nhóm camera, hiệu chuẩn, EO/RTK/PPK khi có, xem cặp ảnh và tie points, tìm ảnh bị loại, chạy tiếp sau gián đoạn | Đối chiếu số ảnh đăng ký, mô hình camera, sai số chiếu lại, CRS và phiên bản lần xử lý sau mở lại |
| Marker và kiểm tra độc lập | Chọn GCP hoặc checkpoint bằng tên ngay trên ảnh, tìm các ảnh có dấu đó, sửa từng phép đo, lưu và đọc báo cáo | So tọa độ pixel, đơn vị, vai trò, số điểm khớp, RMSE mặt bằng/cao độ, sai số 3D lớn nhất và điểm bị loại trên cùng mô hình |
| Bề mặt và mô hình 3D | Dựng depth maps, đám mây điểm, phân lớp mặt đất, dựng mesh, texture và tiled model | So mật độ/độ phủ, phân loại, lỗ hổng, kích thước, CRS và khả năng mở sản phẩm trong trình xem độc lập |
| Bản đồ và đo đạc | Tạo DSM/DTM, bình đồ ảnh, chỉnh seamline, xem contour, đo khoảng cách, diện tích và thể tích | So độ phân giải mặt đất, mặt nạ NoData, sai số điểm kiểm tra, đường nối và kết quả đo với dung sai của dự án |
| Cảm biến và xử lý hàng loạt | Quản lý RGB, ảnh đa phổ/nhiệt hoặc LiDAR khi bộ xử lý hỗ trợ; xử lý theo lô, hủy/khôi phục và xuất báo cáo | Dùng dữ liệu có hiệu chuẩn và đơn vị rõ ràng. Kiểm điều kiện thiếu GPU/provider, hủy giữa chừng và mở lại đúng sản phẩm |
| Trao đổi đa nền tảng | Mobile ghi mốc, ảnh hiện trường và điểm kiểm tra; Studio xử lý ảnh; Web/Studio cùng xem lớp kết quả và nguồn gốc | Dùng cùng mã điểm, CRS, revision, quyền và tệp sản phẩm khi chuyển host; thử mất mạng trên Mobile và mở lại cả ba host |

Trong Studio, điểm khống chế và điểm kiểm tra hiện có nhãn chọn được trên từng ảnh. Lọc ảnh đã đánh dấu, dịch 1 hoặc 10 pixel bằng bàn phím và bỏ một phép đo chỉ thay bản nháp cho điểm/ảnh được chọn. Báo cáo kiểm tra và tệp JSON tải xuống lấy số liệu từ lần căn chỉnh gắn với đúng mô hình thưa và SHA-256 của mô hình. So chỉ tiêu trên chuyến bay thật, phân loại/biên tập mây điểm, mesh có texture, seamline, đa phổ và nghiệm thu thiết bị vẫn mở.

### Các công cụ chuyên sâu cần đưa ra giao diện

| Tác vụ | Cách người dùng kiểm kết quả |
|---|---|
| Tự nhận bia mã hóa và bia thường, gán khoảng cách chuẩn giữa hai mốc | Xem và sửa từng bia nhận nhầm, so khoảng cách tái dựng với một đoạn chuẩn độc lập. |
| Hiệu chuẩn nhiều camera, ghép các khối ảnh và nhập quét laser | Kiểm phần chồng phủ giữa hai khối, kiểm sai số tại các bia không dùng để ghép và thử mở lại hệ tọa độ. Với ảnh vệ tinh dùng bộ dữ liệu có RPC. |
| Sửa DSM/DTM bằng đường gãy, lấp khoảng thiếu, sửa đường ghép bình đồ | So mặt cắt trước/sau, kiểm ranh NoData và mở GeoTIFF ở QGIS để đối chiếu diện tích, cao độ và thể tích. |
| Ảnh đa phổ/nhiệt, panorama, số hóa stereo, mô hình nhiều thời điểm | Chuẩn bị dữ liệu và phần cứng cho từng chế độ. Với đa phổ, so chỉ số NDVI tại pixel kiểm tra. Với stereo và nhiều thời điểm, so tọa độ và thời điểm thu. |
| Trích đường dây điện và xuất đường 3D | Kiểm đường bị bỏ sót hoặc nhận nhầm so với tuyến khảo sát và mở lại polyline 3D trong CAD/GIS. |
| Xử lý nhiều máy, hàng đợi từ xa, tích hợp plugin | Từ Workbench gửi một lô có nhiều khối ảnh, xem tiến độ, hủy hoặc chạy tiếp sau mất kết nối. Đối chiếu quyền theo dự án, phiên bản plugin và checksum khi nhận kết quả. |
| Ảnh phim quét và hiệu chuẩn bằng dấu khung | Đặt và sửa dấu khung trên bản quét có số liệu hiệu chuẩn. Mở lại dự án, so tọa độ dấu và sai số chiếu lại trên ảnh giữ riêng. |
| Bình đồ công trình, hiệu chỉnh màu và xuất theo ô | Chọn hình chiếu phẳng hoặc hình trụ, xem hai ảnh chồng phủ, kiểm vùng có vật thể di chuyển. Ghép các ô đã xuất trong một trình GIS độc lập và đối chiếu ranh, độ phân giải và vị trí chi tiết. |
| Đổi mốc cao độ bằng lưới geoid | Chọn lưới và đơn vị cao độ cho sản phẩm. So cao độ kết quả với mốc thủy chuẩn độc lập. Kiểm thông báo khi bộ lưới chưa có trên máy. |
| Bình đồ đa kênh và chỉ số thực vật | Chọn đúng dải đỏ và cận hồng ngoại, tính NDVI rồi xuất raster giữ tham chiếu không gian. So giá trị pixel với phép tính độc lập, kể cả pixel NoData và mẫu có mẫu số bằng không. |
| Texture HDR/UDIM và công bố mô hình phân cấp | Kiểm đúng vật liệu ở ranh ô texture bằng trình xem 3D độc lập. Mở mô hình phân cấp trong Cesium, kiểm vị trí, mức chi tiết và quyền truy cập sau công bố. |

Danh mục mở rộng lấy từ [Agisoft Metashape Professional](https://www.agisoft.com/features/professional-edition/). Ghi phiên bản và bộ dữ liệu đối chứng riêng cho từng công cụ.

### Chuyển sổ mốc từ Mobile sang Studio Flycam

1. Chọn điểm trên bản đồ cục bộ của Mobile, mở **Mốc đo ảnh** và nhập mã, vai trò, EPSG WGS 84 UTM, mốc cao độ, E/N/Z và độ lệch chuẩn từ sổ khảo sát. Vị trí WGS 84 của điểm trên bản đồ, cao độ và độ chính xác do điện thoại báo vẫn là các quan sát riêng. Lưu dùng revision của điểm đã mở.
2. Trong **Khảo sát GPS**, chọn **Chia sẻ sổ mốc Flycam** rồi chọn nhóm EPSG và mốc cao độ. Tệp GeoJSON chứa vị trí bản đồ và các trường sổ mốc của nhóm được chọn. Các thuộc tính khác và các điểm GPS thông thường nằm ngoài bản chia sẻ này. Giới hạn ảnh chụp dữ liệu của bộ xuất Mobile hiện tại là 4.096 đối tượng và 16 MiB cho toàn bộ dự án.
3. Trong trình xem GCP của Studio, mở **Nhập bảng mốc từ sổ đo → Mở GeoJSON từ Mobile**. Kiểm số mốc mới/cập nhật và xem số liệu từng mốc trước khi áp dụng. Mô hình và sổ phải khớp cả EPSG lẫn mốc cao độ. Một mốc sai làm dừng cả lần nhập. Mốc trùng mã với bản nháp giữ các tọa độ pixel trên ảnh.
4. Để tái lập phép thử, đặt biến môi trường `OVG_PHOTO_MOBILE_BOOK` thành cùng một đường dẫn GeoJSON thử mới cho cả hai lệnh. Trong host Flutter đã tạo bindings và build thư viện Rust, chạy `flutter test --no-pub test/native_edit_test.dart`. Sau đó tại `apps/web-next`, chạy `node spec083-photo-markers-smoke.mjs`. Bài Flutter nhập checkpoint K01, thử lại sau lỗi ghi, mở lại kho native và xuất sổ đã lọc. Chromium đọc chính tệp này, đối chiếu XYZ, sigma, vai trò và hai phép đo ảnh trước khi lưu bản nháp. Cần nghiệm thu thêm hộp chia sẻ hệ điều hành trên điện thoại thật và xử lý chuyến bay bằng Studio đã đóng gói.

### Dữ liệu đối chứng cho độ chính xác mặt đất

Bộ EuroSDR Wards Hill v2 có ảnh UAV, mốc khảo sát và các kết quả Metashape đã công bố. Khi chuẩn bị sổ mốc ngày 01/12/2026, đã đối chiếu MD5 của bảng `GCPsandCPs_coords.xlsx` và `Phase3.7z` với bản ghi Zenodo. Bảng có cả tọa độ địa tâm ETRS89, tọa độ địa lý trên ellipsoid GRS80 và tọa độ OSGB36/ODN. Dùng hệ và mốc cao độ đã xác minh khi chuyển vào Studio. [Dữ liệu gốc](https://zenodo.org/records/10059050), [nghiên cứu đối chứng](https://doi.org/10.5194/isprs-archives-XLVIII-1-W3-2023-107-2023)

Đã so ba cột OSGB36/ODN trong Sheet1 với tám mốc có mã trong `Phase3/EuroSDR-Phase3-GCPs.txt`. Cả tám dòng mang cùng mã trong bảng tính đều có tọa độ khác tệp văn bản. Với GA1, hai dòng mang mã GA1 lệch nhau 341,348 m theo 3D. Tọa độ của bảy mã đầu khớp ở dòng kế tiếp, còn GF8 không có bộ ba tọa độ khớp ở bất kỳ dòng nào. Ô mã ở dòng tiêu đề thứ hai chứa A1 và dòng tọa độ cuối không có mã. Tệp Phase 3 cung cấp trực tiếp mã và tọa độ của tám GCP. Việc ghép các checkpoint với tọa độ và dấu ảnh cần nguồn đối chứng riêng trước khi dùng để chấm độ chính xác. Chưa tính RMSE mặt đất từ bảng này.

### Ghi thuộc tính và hình học trong một lần sửa

Trên Studio Windows, mở lớp điểm, chọn một dòng ở bảng thuộc tính và sửa cả thuộc tính lẫn tọa độ. Nút **Ghi thay đổi đối tượng** và lệnh **Dự án → Lưu dự án** dùng cùng thao tác lưu. Khi cả hai phần có thay đổi, IPC `desktop_update_feature` ghi một lệnh vào nhật ký GeoPackage với revision mà người dùng đã mở. Hình học chỉ chấp nhận kiểu và số chiều mà bộ biên tập cục bộ hỗ trợ.

Ca WebView2 trong `apps/web-next/spec083-studio-webview2-smoke.mjs` nhập thuộc tính mới cùng một điểm XYZ vào lớp XY. Windows từ chối, giữ bản nháp để sửa. Nhập lại điểm XY rồi lưu từ menu dự án, revision tăng đúng một. UNDO khôi phục cả hai giá trị ban đầu, REDO áp dụng lại. Sau khi đóng và khởi động lại EXE Tauri dev với giao diện production, Studio và OGR của QGIS 3.44.15 đọc lại điểm [106.75, 11.125] và hai thuộc tính name, rank. Bài Rust `combined_feature_edit_rejects_invalid_and_stale_drafts_without_partial_writes` so toàn bộ đối tượng sau lỗi hình học, lỗi thuộc tính và xung đột revision.

### Sửa từng trường thuộc tính của đối tượng

Web và Studio dùng chung thành phần nhập văn bản, số và boolean. Trên Studio, chọn đối tượng ở bảng thuộc tính để mở biểu mẫu. Kho Rust trả về định nghĩa trường của chính lớp đang mở. Biểu mẫu hiển thị cả trường tùy chọn chưa có giá trị, kiểm kiểu, giới hạn và cho phân biệt NULL với false. Lớp tự do cho thêm thuộc tính theo tên và kiểu. Mục **Thuộc tính dạng JSON** cho phép xem, sửa dữ liệu lồng nhau.

Ca Windows WebView2 thêm hai trường vào một mốc bằng biểu mẫu, thử nhập 2.5 vào trường số nguyên, sửa lại thành 2 rồi lưu cùng tọa độ. Sau khi thử undo/redo và khởi động lại, bài thử áp cấu trúc trường cho lớp qua IPC Rust, kiểm giới hạn rank từ 1 đến 5 và đặt verified từ NULL thành false. OGR đọc lại GeoPackage và đối chiếu kiểu cùng giá trị của ba thuộc tính. Bài Chromium Web dùng API mô phỏng để thử sửa trường số, nhập lại sau lỗi lưu và tạo đối tượng với trường nullable. Chạy `apps/web-next/spec083-studio-webview2-smoke.mjs` và `apps/web-next/qgis-parity-keyboard-smoke.mjs`. Nghiệm thu luồng Web với PostGIS và các bản cài phát hành vẫn mở.

### Tạo đối tượng trên lớp có trường bắt buộc

Từ bản đồ Studio chọn **Vẽ điểm**, đặt vị trí và chọn **Ghi đối tượng**. Hộp thoại lấy định nghĩa trường trực tiếp từ lớp GeoPackage đang mở. Nút **Trở lại bản đồ** giữ tọa độ và thuộc tính đã nhập. Nếu chọn **Lưu dự án** khi thuộc tính còn sai, Studio trở lại biểu mẫu để sửa. Phần nội dung có thể cuộn riêng, còn hai nút nằm ở chân hộp thoại phía trên các bảng của Workbench.

Bài `spec083-studio-webview2-smoke.mjs` trên EXE Windows Tauri dev kiểm trường bắt buộc, thử rank bằng 6 khi giá trị lớn nhất là 5, trở lại bản đồ rồi lưu dự án. Bài thử kiểm nút quay lại nhận được nhấp chuột tại vị trí hiển thị và bảng vẫn chỉ có một đối tượng. Sau khi sửa rank thành 4 và tạo, OGR đọc trực tiếp GeoPackage có thêm đúng một điểm với name “Mốc mới”, rank 4 và revision 1. Bài Chromium `spec074-studio-edit-smoke.mjs` kiểm thao tác ghi qua hộp thoại với lớp tự do và tọa độ bắt điểm.

### Đối chiếu hai lần căn chỉnh và mở lại ảnh có mốc bị loại

Trong **Flycam → Điểm khống chế và kiểm tra → Báo cáo kiểm tra độ chính xác**, mục **Đối chiếu với** đặt hai kết quả của cùng mô hình cạnh nhau. Cả mã lần dựng và SHA-256 của mô hình phải khớp. Mỗi cột ghi hệ tọa độ, mốc cao độ, số mốc khống chế và kiểm tra, RMSE mặt bằng và cao độ, sai số 3D lớn nhất và mã mốc bị loại. Hai lần có thể dùng hai sổ mốc khác nhau. Nút tải xuất báo cáo của lần đang chọn.

Chọn mã mốc bị loại để mở mốc trong bản nháp hiện tại. Trình xem chọn ảnh đã đánh dấu, lọc danh sách ảnh theo mốc và đưa tiêu điểm tới ô chọn điểm. Người dùng có thể dịch dấu trên một ảnh rồi lưu bản nháp. Nếu mã đã mất, bị trùng hoặc đã đổi vai trò, Studio báo lý do ngay ở báo cáo. Điều chỉnh bản nháp có hiệu lực trong lần xử lý tiếp theo sau khi xuất GCP và chạy lại căn chỉnh.

Bài Chromium `apps/web-next/spec083-photo-markers-smoke.mjs` dùng ba ảnh tổng hợp và IPC mô phỏng. Bài thử mở G02 bằng bàn phím sau khi đã lọc Flight-1, xác nhận Flight-2 có dấu, dịch 1 px rồi kiểm Flight-3 giữ tọa độ cũ. Bài thử cũng đối chiếu hai lần có số checkpoint và mốc cao độ khác nhau, loại kết quả sai SHA, tải lại JSON và so với số liệu gốc. Nghiệm thu trên chuyến bay có checkpoint khảo sát độc lập còn mở.

### Đọc sai số của từng checkpoint

Mở **Flycam → Báo cáo kiểm tra độ chính xác → Sai số từng điểm**. Dòng thu gọn nêu mã điểm có sai số 3D lớn nhất. Bảng xếp điểm theo khoảng cách 3D giảm dần và ghi chênh lệch Đông, Bắc, cao độ bằng mét. Dấu dương nghĩa là tọa độ mô hình lớn hơn tọa độ sổ đo theo trục tương ứng. Chọn mã để mở ảnh hiện có trong bản nháp với đúng vai trò điểm kiểm tra. Có thể tải danh sách gốc kèm báo cáo JSON để tính lại chỉ tiêu.

Rust lấy các chênh lệch từ chính phép tính RMSE và sai số lớn nhất, sau khi khớp mô hình bằng các điểm khống chế. Ca `robust_control_outlier_and_independent_gate` xen một checkpoint giữa các điểm khống chế và áp chênh lệch có đáp án. Kết quả trả đúng mã, ΔE −3 m, ΔN 0 m, ΔZ +4 m và 3D 5 m, đồng thời đánh trượt ngưỡng chất lượng. Studio hiện lưu báo cáo khi lần căn chỉnh vượt qua kiểm tra chất lượng. Báo cáo cũ chỉ có số liệu tổng hợp vẫn mở và so sánh được.

Bài `spec083-photo-markers-smoke.mjs` dùng ba ảnh tổng hợp, mở đúng ảnh của checkpoint K07, kiểm thứ tự, chiều sai lệch, tệp JSON và cách hiển thị báo cáo cũ. Ca Rust desktop `alignment_receipts_reopen_with_and_without_per_point_errors` kiểm việc đọc lại biên nhận cũ và biên nhận có 509 checkpoint.

Trên Windows, bài WebView2 mở hai biên nhận mẫu từ kho dự án bằng IPC Rust, tìm đúng K02 và so ba thành phần với khoảng cách 0,050 m. Hộp thoại dùng chiều rộng cửa sổ Studio để các con số đọc được trọn vẹn khi bảng Flycam đang gắn ở cột hẹp.

### Khung dự án và chế độ lưu dùng chung

Web, Studio Windows và trang khảo sát ngoại tuyến của Web dùng `ProjectWorkbenchFrame`. Bộ chọn dự án Web và Desktop dùng cùng nút hiển thị phạm vi và tên dự án. Cả hai kho dùng cùng định nghĩa cho panel bản đồ, cây lớp bên trái và bảng thuộc tính phía dưới. Mỗi host tiếp tục đọc bố cục đã lưu theo phạm vi dự án của mình.

Trong bản Web, chọn **Online → Mở gói khảo sát offline** rồi **Offline → Mở dự án online** để trở lại đúng tổ chức và dự án. Gói đã tải được đọc trên thiết bị khi trình duyệt mất mạng. Kiểm tải lại, sửa đối tượng, nối mạng và nhận biên nhận trong `tests/offline-client/r013-client.spec.ts`. Nút mở chế độ thuộc dự án đang chọn, còn trạng thái kết nối mạng được hiển thị trong trang khảo sát. Trên bản Studio standalone, kho cục bộ đang hoạt động. Host hiện khai báo managed và cloud đều tắt.

Còn cần hợp nhất nội dung cây lớp, các thanh công cụ và biểu mẫu trong panel, giữ vùng nhìn và đối tượng đang chọn khi chuyển giữa hai chế độ trên Web, và nối adapter dự án máy chủ cho Desktop. Việc đọc được bản ghi trên máy và kết quả bài thử với dịch vụ mô phỏng chưa nghiệm thu chuyển Online/Offline giữa hai thiết bị.

### Cây lớp trên Web và Desktop

Hai host dùng `ProjectLayerTree.tsx` để vẽ hàng lớp, ô hiển thị, nút chọn lớp và bộ lọc. Tìm kiếm nhận tiếng Việt có hoặc không dấu. Các phím ↑, ↓, Home và End đi qua các lớp đang hiện trong cây. Trên Desktop, chỉ chuyển tiêu điểm sau khi ứng dụng đã mở thành công lớp đích. Khi có bản nháp chặn đổi lớp, dự án giữ lớp đang làm việc.

Trên Web, Chromium kiểm tra lọc và xóa lọc, chọn nhiều lớp bằng bàn phím, menu ngữ cảnh và bảng thuộc tính. Trên Windows, `spec083-studio-webview2-smoke.mjs` tạo lớp “Mốc nghiệm thu”, lọc bằng “moc nghiem”, đổi lớp bằng phím, bật/tắt lớp nền rồi ghi và mở lại đối tượng trong GeoPackage. Hai kịch bản dùng bộ dữ liệu khác nhau. Các nhóm lớp, nguồn raster, công cụ biên tập và nội dung bảng thuộc tính vẫn còn đường triển khai riêng.

Ca cũ `qgis-workspace-smoke.mjs` dừng trước thao tác cây lớp ở bước chờ 300 đối tượng. Fixture trả HTTP 404 cho yêu cầu xác minh quyền dự án. Đây là hạng mục sửa fixture còn mở, ca này chưa đạt.

### Bảng thuộc tính trên cùng một điểm đo

Web và Desktop dùng chung `AttributeTableToolbar`, `AttributeGrid` và `AttributePager`. Từ bảng, người dùng lọc thuộc tính, chọn một dòng bằng chuột hoặc Enter và chuyển trang bằng cùng điều khiển. Lệnh tìm công cụ trên Web nhường phím Enter cho dòng đang có tiêu điểm. Bộ lọc Web làm việc trên dữ liệu đã nạp hoặc trang máy chủ đang xem. Trên Desktop, bộ lọc đọc GeoPackage của lớp đang mở.

Để đối chiếu, chạy `spec083-studio-webview2-smoke.mjs` trên bản QA với OGR và đặt `OVG_STUDIO_POINT_FIXTURE` thành đường dẫn tệp GeoJSON tạm. Ứng dụng tạo và sửa điểm, đóng, mở lại dự án. OGR kiểm tra mã đối tượng, phiên bản, hình học và thuộc tính trên đĩa trước khi ghi tệp. Chạy `qgis-parity-keyboard-smoke.mjs` với cùng tệp để mở bảng Web trong Chromium, lọc theo tên, đọc lại cùng UUID, số nguyên, giá trị boolean và nhấn Enter để chọn điểm. Có thể lưu ảnh hai bảng qua `OVG_STUDIO_ATTRIBUTE_SCREENSHOT` và `OVG_WEB_ATTRIBUTE_SCREENSHOT`. Dữ liệu Web trong phép thử này đi qua API giả lập trên loopback.

Trên Windows, lọc ra trang trống trong khi sửa vẫn giữ nội dung biểu mẫu. Con trỏ trang tiếp trong GeoPackage chỉ xuất hiện khi còn dòng phù hợp. Ca trình duyệt dùng bộ đọc giả lập kiểm tra chuyển tới dòng 101, lùi về trang đầu, đổi bộ lọc khi yêu cầu cũ còn chạy và đọc lại từ đầu khi phiên bản dữ liệu đổi. Luồng sửa trên Web, đồng bộ với máy chủ và phục hồi phiên làm việc sau khi chuyển Online/Offline vẫn cần nghiệm thu riêng.

Trong một lần chạy WebView2, ca chợ plugin thấy một bảng ở bước yêu cầu không có bảng. Lần chạy lại trên kho QA mới đã qua. Hai bước kiểm tra đóng hộp đồng ý và lọc plugin nay có thông báo lỗi riêng để phân biệt nguyên nhân nếu lỗi lặp lại.

### Sửa thuộc tính khi kết nối bị gián đoạn

Chọn một dòng trong bảng thuộc tính rồi bấm **Sửa thuộc tính**. Web và Desktop mở cùng hộp thoại, hiển thị lớp và ID đối tượng, dùng cùng điều khiển kiểu dữ liệu, giá trị NULL, thông báo lỗi liên kết với trường và xác nhận khi bỏ thay đổi. Người dùng có thể mở phần JSON để kiểm tra kiểu và giá trị sắp lưu. Bộ chọn giá trị quan hệ trên Web và công cụ sửa phối hợp thuộc tính với hình học của GeoPackage tiếp tục dùng quy tắc của nguồn dữ liệu tương ứng.

Trong ca Windows WebView2, sửa điểm có schema thật, nhập giá trị ngoài giới hạn, tiếp tục sửa, thử bỏ thay đổi rồi kiểm tra giá trị ban đầu. Ghi bộ thuộc tính khi WebView2 báo mất mạng. OGR đọc trực tiếp GeoPackage và đối chiếu UUID, revision, hình học và các giá trị đã ghi. Trong ca Chromium, mở điểm này qua API loopback, ngắt mạng khi đang nhập và sửa tiếp. Web cho lưu khi kết nối trở lại. API thử nghiệm ghi thay đổi rồi ngắt đường truyền trước khi trả biên nhận. Biểu mẫu giữ giá trị, khóa nội dung đã gửi và cho thử lại cùng mã thao tác. Bảng đọc lại phiên bản mới sau khi nhận biên nhận.

Lưu hai ảnh của cùng điểm đo bằng `OVG_STUDIO_EDIT_SCREENSHOT` và `OVG_WEB_EDIT_SCREENSHOT` khi chạy cặp kịch bản ở mục bảng thuộc tính. Ở mật độ mặc định, phép thử đo hộp thoại rộng 640 px và cả ba ô nhập đều rộng 584 px, cao 32 px trên hai bản. Hộp thoại vừa màn hình Web rộng 390 px. Trên WebView2, phép thử kiểm tra trực tiếp phần tử nhận chuột tại tiêu đề và nút Lưu. Khi thu hồi quyền sửa lớp trong API thử nghiệm, dòng vẫn đọc được và lệnh sửa bị vô hiệu hóa. Ca mất mạng giữ bản nháp trong cửa sổ đang mở. Khôi phục bản nháp sau khi khởi động lại Web, đồng bộ hai máy với một máy chủ thật và giải quyết xung đột còn mở.
