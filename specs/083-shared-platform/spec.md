# SPEC 083 — Component chung, lõi Rust và chức năng từng nền tảng

Parent: ROADMAP R004, R006, R008–R015, v1 thống nhất (030). Baseline b7c44880421a86da2a0650799af61d858e41df8a. Trạng thái đang triển khai. SPEC 064 chịu trách nhiệm parity engine, 070 tìm kiếm, 073–076 mobile/desktop/plugin/UAV, 077 và 080–082 UI. Yêu cầu chi tiết, fixture và gate của từng SPEC tiếp tục áp dụng.

## Prompt triển khai từ hiện trạng

Phát triển OpenVietGIS thành bộ công cụ GIS/CAD đa nền tảng. Dùng QGIS, MapInfo và AutoCAD làm mốc đối chiếu cho từng nghiệp vụ cụ thể. Bắt đầu mỗi đợt bằng một dự án mẫu, một thao tác của người dùng và kết quả có thể mở lại, đo hoặc so với phần mềm tham chiếu. Đọc SPEC, contract và caller đang chạy trước khi sửa. Ghi riêng thao tác đã chạy thành công, lỗi quan sát được và phần chưa có bằng chứng.

Ưu tiên trải nghiệm thao tác trước khối lượng mã được chuyển sang Rust. Web và Studio lấy ArcGIS Pro và QGIS làm mốc cho không gian làm việc bản đồ. Mobile lấy vTools Survey Pro làm mốc cho thu thập hiện trường. Đo ảnh lấy Agisoft Metashape Professional làm mốc cho chuỗi từ ảnh đầu vào, điểm khống chế và kiểm tra độc lập tới sản phẩm đo đạc. Với mỗi luồng, xác định người dùng thao tác ở đâu, cách sửa sai, cách lưu/mở lại và bằng chứng trên host thực tế trước khi đánh dấu hoàn thành.
Web và Desktop dùng một Workbench, cùng bố cục, cây lớp, bảng thuộc tính, hộp công cụ, phím tắt và lệnh plugin. Mở, lưu, lưu bản sao và phục hồi đi qua adapter của từng nền tảng. Với cùng dự án và kích thước cửa sổ, chụp hai giao diện trước và sau khi sửa. Kiểm tra bằng chuột và bàn phím việc chọn lớp, sửa đối tượng, hoàn tác, lưu, đóng và mở lại. Khi đổi panel, giữ vị trí bản đồ, đối tượng đang chọn và dữ liệu đang nhập.

Mở rộng Studio Flycam theo chuỗi thao tác của Agisoft Metashape Professional. Người đo mang sổ mốc từ hiện trường vào dự án, xác nhận CRS và datum, đối chiếu điểm trên nhiều ảnh, hiệu chỉnh mô hình rồi mở sản phẩm trong Workbench. Với từng công cụ nâng cao trong [kế hoạch đo ảnh](plan.md#đo-ảnh-và-nghiệm-thu-theo-metashape-professional), ghi đầu vào, màn hình thao tác, engine đang phục vụ, đầu ra và phép so độc lập. Phân công rõ Mobile thu số liệu, Desktop xử lý cục bộ và Web/Studio khai thác hoặc gọi tác vụ từ xa theo quyền. Dùng số đo độc lập và phiên bản phần mềm tham chiếu để quyết định nghiệm thu.

Trên điện thoại, lấy quy trình hiện trường của vTools Pro làm tham chiếu. Từ màn hình bản đồ, người đo có thể thu điểm GPS, ghi thuộc tính, lưu khi mất mạng, mở lại điểm và xem kết quả đồng bộ. Kiểm tra bằng thao tác chạm ngoài hiện trường, kể cả lúc mất quyền GPS hoặc mất mạng giữa chừng. Với chợ ứng dụng, đi từ tìm plugin, xem khả năng và quyền cần cấp, cài đặt, chạy lệnh trên dữ liệu dự án, cập nhật rồi thu hồi. Kiểm từng host đã khai báo hỗ trợ.

Kiểm tra lệnh mở dự án với hai dự án mà người dùng có quyền truy cập. Đang sửa bản đồ A, mở hộp tìm kiếm, xem dự án B rồi nhấn Escape. Xác minh bản đồ A, bản nháp và tiêu điểm bàn phím. Chọn B lần nữa, kiểm tra quyết định lưu hoặc bỏ bản nháp và mở lại B sau khi tắt ứng dụng. Trên Web, thêm ca B thuộc tổ chức khác và ca quyền đã bị thu hồi. Trên Desktop, chạy ca mở lại bằng bản đã đóng gói với cơ sở dữ liệu trên đĩa.

Chuyển toàn bộ Python do repo sở hữu sang Rust native, kể cả Python nhúng, migration, công cụ build và bộ thử. Ưu tiên luồng production mà người dùng đang gọi. Với mỗi lần chuyển, giữ mẫu đầu vào và kết quả tham chiếu, đổi caller thật, kiểm đầu ra, quyền, CRS, hiệu năng và phục hồi, rồi gỡ đường Python đã thay thế. Với lệnh xuất tài liệu, chạy ứng dụng khi worker không thể khởi động Python, tải tệp từ giao diện và mở lại để kiểm nội dung. Chọn liên tiếp hai hồ sơ có nội dung khác nhau, làm chậm hoặc từ chối lần đọc đầu và kiểm tra tệp tải xuống luôn thuộc hồ sơ đang xem. Theo dõi cả số tệp và số luồng còn gọi interpreter. Bàn giao bằng commit, lệnh tái lập và kết quả theo từng host trong ma trận dưới đây.

Nghiệm thu chợ ứng dụng bằng hai hành trình. Người quản trị tìm plugin theo tên tiếng Việt, xem quyền và lệnh, cài vào một dự án rồi chạy lệnh trên dữ liệu thật. Sau khi gỡ, kiểm tra quyền truy cập và mở lại cùng dữ liệu sau khi cài lại. Nhà phát triển ký phiên bản bằng Rust trên máy của mình, người duyệt dùng khóa riêng biệt, người dùng nhìn thấy đúng phiên bản đã duyệt trên từng host hỗ trợ. Chạy lại với tài khoản chỉ đọc, bản đã cài lệch phiên bản, cập nhật bị gián đoạn và thao tác bằng bàn phím hoặc cảm ứng. Ghi bằng chứng riêng cho Web, cửa sổ Desktop đã đóng gói và điện thoại thật.

Với tem số nhà, bắt đầu từ phương án đã duyệt trong Workbench. Chọn lô cuối, tải PDF, quét một tem trên trang đó và xác nhận bản đồ chọn đúng công trình trong đúng dự án. Kiểm cả đường dẫn có tiếng Việt, tài khoản ngoài dự án và số đã bị thu hồi trước lúc in. Dùng cùng bộ hồ sơ khi nghiệm thu bằng Chromium, máy in và camera điện thoại. Ghi kết quả riêng cho mỗi thiết bị.

### Một Workbench, hai cách chạy

Phát hành trên trình duyệt và dưới dạng ứng dụng Desktop. Cả hai mở cùng một Workbench. Khi mở cùng dự án với cùng quyền, chế độ, kích thước cửa sổ và tùy chọn, người dùng thấy cùng cây lớp, bản đồ, bảng thuộc tính, lệnh, phím tắt, hộp thoại, trạng thái chỉnh sửa và chợ plugin. Một thay đổi giao diện ở một trong các vùng này phải có hiệu lực ở cả hai bản qua cùng component.

Tách nơi lưu dự án khỏi trạng thái kết nối. Hiển thị nơi lưu trong luồng Mở/Lưu và hiển thị Online/Offline của dự án ở cùng một vị trí trên cả hai bản. Khi rớt mạng giữa lúc sửa, giữ nguyên bản đồ, lớp đang chọn, bản nháp và lịch sử thao tác. Cho biết dữ liệu nào đã lưu trên thiết bị, thay đổi nào còn chờ đồng bộ và cách giải quyết xung đột sau khi có mạng lại. Chỉ báo “đã đồng bộ” khi máy chủ xác nhận. Một lệnh phụ thuộc mạng giữ nguyên vị trí và giải thích điều kiện để chạy.

Nghiệm thu bằng cùng một bộ dữ liệu trên cả bốn tổ hợp Web/Windows Desktop × Online/Offline. Với mỗi tổ hợp, mở dự án, tìm lớp, chọn và sửa đối tượng, hoàn tác, lưu, đóng rồi mở lại. Ngắt mạng giữa lúc sửa và nối lại khi bản trên máy chủ đã thay đổi. Đối chiếu ảnh cùng kích thước, trạng thái lựa chọn, số đối tượng, hình học, thuộc tính và kết quả đồng bộ. Chạy lại trên các hệ điều hành Desktop được hỗ trợ trước khi phát hành.

## Hợp đồng dùng chung

Khi nghiệm thu bản in GIS, dùng một công trình đo bằng GPS và một tuyến lưu bằng hệ tọa độ phẳng. Mở bản in trong trình đọc PDF và trình soạn thảo DOCX. Đối chiếu vị trí công trình với tuyến trên cả sơ đồ tổng thể, chi tiết và lân cận. Trên Workbench, đổi công trình khi lịch sử đang tải, kiểm đúng tên và mã hồ sơ sau khi tải tệp, rồi thử cùng thao tác bằng tài khoản thiếu quyền.

| Thành phần | Nguồn sở hữu | Hành vi cần nghiệm thu |
|---|---|---|
| Theme, tương phản, mật độ, chuyển động | packages/design-tokens; preferences trong packages/ui-react; packages/ui-flutter | Giá trị cũ tiếp tục đọc được. System theo OS. Kiểm tra light/dark, scale, focus và touch trên từng host. |
| Button, input, select, menu, dialog, bảng, cây lớp, trạng thái | primitives, overlays, data, gis của ui-react; widget ngữ nghĩa tương ứng của ui-flutter | Web và Studio dùng cùng component. Mobile dùng Flutter native với cùng ý nghĩa, focus/semantics và hành động. Toolbar desktop 32px, padding 8–12px; mobile ít nhất 48 logical px cho thao tác chính. |
| Command, toolbar, palette, panel và plugin | packages/spatial-workspace/commands.json, SDK plugin và host registry | Một ID và điều kiện capability/permission cho mọi điểm gọi. Host kiểm tra quyền ở nơi thực thi. Hủy đăng ký khi thu hồi. |
| Workbench | ui-react/workbench cho Web/Studio, OvgAdaptiveWorkspace cho Flutter | Một chủ sở hữu layout mỗi host. Giữ bản nháp, camera và selection qua đổi panel; cảnh báo trước khi rời tài liệu bẩn. Nội dung nghiệp vụ bắt đầu dưới thanh điều hướng. |
| Dữ liệu, thuật toán và job | crates/ovg-core, ovg-spatial, ovg-storage, ovg-processing, ovg-sync; Rust module sở hữu nghiệp vụ dọc | CRS rõ ràng, revision, quyền, giới hạn tài nguyên, giao dịch và phục hồi. HTTP, IPC và FFI chỉ chuyển dữ liệu theo contract đã version. |

## Ma trận chức năng đích và bằng chứng

| Nhóm | Web | Studio | Mobile | Phép thử quyết định |
|---|---|---|---|---|
| Dự án, tổ chức, quyền | Session phía server, project qua API | Dự án cục bộ hoặc phiên managed | Local offline hoặc managed | Mở lại đúng dự án; thu hồi phiên/quyền; kiểm tra cách ly cache và dữ liệu |
| GIS 2D, CRS, bảng, biên tập | Lớp, chọn, truy vấn, sửa, undo, xuất | GeoPackage, snap, bảng và chỉnh sửa cục bộ | Map-first, thu GPS, sửa thuộc tính/hình học | GeoPackage → sửa → lưu/mở → xuất → QGIS; so schema, CRS, hình học, revision và audit |
| Tìm kiếm, dẫn đường, cộng tác | Tìm kiếm có quyền, route, bookmark và đồng bộ | Chế độ kết nối chỉ dùng provider có quyền | Locator offline và đồng bộ khi có mạng | Hủy request cũ, xử lý mất mạng, bản ghi stale và xung đột cùng đối tượng |
| Raster, CAD, 3D, xử lý | Renderer và job theo capability | Bộ đọc cục bộ, GPU/native adapter theo dữ liệu hỗ trợ | Lớp, tiles và công cụ đã khai báo cho thiết bị | Đối chiếu tọa độ, chọn đúng đối tượng, mở lại, kiểm tra sai số và hủy job |
| UAV | Xem sản phẩm địa lý đã được cấp quyền | Ảnh, GCP, sparse/dense, DSM/DTM, orthomosaic, báo cáo | Thu điểm kiểm tra và xem sản phẩm đủ khả năng | Chuyến bay 320 ảnh, holdout độc lập, độ chính xác theo SPEC 076; từ chối provider thiếu |
| Đầu ra, in, nghiệp vụ | Báo cáo, xuất theo trường được phép, số nhà | Xuất tệp, layout và kiểm tra lại | Phiếu hiện trường và xuất phạm vi hỗ trợ | So cả bytes/metadata khi contract yêu cầu; đối chiếu quyền với PostGIS và object store thật |
| Plugin, AI/MCP, QGIS | Extension có quyền, SDK và dịch vụ | Plugin đã xác minh và native adapter | Plugin khai báo, thao tác theo quyền | Cùng ID nghiệp vụ, kiểm tra revoke, cache, offline và dữ liệu gửi provider theo policy |
| Phân phối | Web image định danh digest | Bộ cài Windows/macOS/Linux | Gói Android/iOS | Cài sạch, upgrade, backup/restore, rollback, signing và smoke trên thiết bị theo profile |

Ma trận là phạm vi đích. Khả năng hiển thị cho người dùng lấy từ host và quyền hiện hành. Mỗi trường hợp chưa hỗ trợ phải có lý do và owner. Hành vi plugin, nhà cung cấp và nền tảng được kiểm chứng riêng theo profile trước khi công bố.

## Chuyển đổi Rust native

Bao phủ toàn bộ Python do dự án sở hữu, gồm service, module, codec, migration runner, công cụ, connector, benchmark và test. Dùng Rust cho implementation và kiểm thử native; kiểm thử trình duyệt dùng TypeScript. Kiểm kê bằng git ls-files '*.py', truy ngược caller từ HTTP, subprocess, CLI, job, Dockerfile và CI. Gắn từng đường thực thi với engine trong SPEC 064 và owner. Ưu tiên codec/worker được gọi từ chính API Rust và đường chạy production. Engine ngoài chỉ qua adapter giới hạn quyền/dữ liệu/thời gian. Trình tự cho từng luồng: đo oracle, tạo fixture tổng hợp, port, so kết quả và lỗi, đổi caller, kiểm lại failure/rollback rồi mới xóa Python. Không thay API/DB dùng chung nếu thiếu duyệt tích hợp.

## Nghiệm thu và điều phối

| ID | Phụ thuộc | Owner và đường dẫn | Bằng chứng cần có |
|---|---|---|---|
| A1 | Baseline 077 tokens/primitives | packages/ui-react và apps/web-next | Component dùng tại entry thực; browser kiểm theme/density, keyboard, dữ liệu preference cũ |
| A2 | Hợp đồng E15 và fixtures nguồn | apps/api-rust/src/house_numbering | Bytes CSV, BOM, escaping, trường thiếu/rỗng, giới hạn; kiểm caller và transaction/audit |
| A3 | A1, hợp đồng 073–082 theo host | apps/web-next, desktop, mobile-flutter | Ma trận tính năng theo host, fixture Web/Studio, thiết bị thật, quyền và lifecycle |
| A4 | Parity riêng từng engine | crates, apps, tools, infra, modules, integrations | Kiểm kê theo file và caller, hoàn thành port có parity, chạy negative/performance, xác nhận rollback |
| A5 | A1–A4 và gate module | QGIS, PostGIS, object storage, bộ cài | Một SHA tích hợp, lệnh/exit/artifact, dữ liệu đối chiếu, thiết bị và reviewer độc lập |

Constitution check: giữ module dọc ngoài core, dữ liệu có CRS, tenant isolation, revision/audit, adapter theo capability. Thay đổi có thể triển khai riêng theo dependency. Evidence cũ dùng làm baseline. Trạng thái hoàn thành dựa trên kết quả của chính commit ứng viên.


Khi đổi dự án bằng menu hoặc lệnh `OPEN`, người dùng có thể tìm bằng tên tiếng Việt không dấu hoặc mã dự án đầy đủ. Chỉ kết thúc phiên hiện tại khi dự án đích đã đọc được và người dùng đã xác nhận xử lý bản nháp. Nếu kho đích đang bận, giữ khung làm việc, dữ liệu đang nhập và kết quả tìm để người dùng có thể thử lại.
