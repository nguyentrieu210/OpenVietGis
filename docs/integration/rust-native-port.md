# Kế hoạch chuyển Python sang Rust

Baseline b7c44880421a86da2a0650799af61d858e41df8a. SPEC 083 liên kết các lần chuyển đổi với [18 hợp đồng engine](../../specs/064-rust-platform/contracts/engines) và [ma trận parity](../../specs/064-rust-platform/contracts/parity.md). Mọi đường vào phải tiếp tục dùng được trong từng lần chuyển đổi.

## Kiểm kê gốc

Lệnh tái lập danh sách đầy đủ: `git ls-tree -r --name-only b7c44880421a86da2a0650799af61d858e41df8a` rồi lọc hậu tố `.py`. Tổng 783 đường dẫn. Đây là số tệp nguồn và kiểm thử được Git theo dõi. Mốc hoàn tất phải tính thêm Python nhúng, script dựng tại runtime, Docker entrypoint, package và workflow gọi interpreter.

| Owner | Tệp .py | Trình tự và điều kiện thay caller |
|---|---:|---|
| apps | 496 | FastAPI gồm 185 nguồn, 76 migration, 212 test. Còn MCP và worker được nhúng trong API Rust. So hợp đồng HTTP/SSE, xác thực, RLS, revision, artifact và hủy job từng engine. |
| modules | 77 | Đưa nghiệp vụ số nhà và module chuyên ngành về Rust crate của module. So kết quả cũ kể cả dữ liệu đã có và quyền riêng tư. |
| integrations | 13 | Kiểm tra QGIS và MicroStation bằng host thật. Định danh các hook mà SDK host bắt buộc, đưa logic vào native và ghi rõ tình trạng binding. |
| packages | 6 | Giữ hợp đồng SDK, kiểm tra client ngoài repo và tương thích phiên bản cũ. |
| infra | 28 | Port mobile build, công cụ phát hành, CAD relay và fixture vận hành. Đối chiếu artifact, giới hạn đặc quyền và lỗi giữa chừng. |
| tools | 86 | Chuyển CLI, inventory, benchmark và kiểm tra CI cùng caller. So stdout, exit, đầu ra nhị phân và hành vi từ chối. |
| tests | 64 | Chuyển oracle suite theo từng engine sau khi đã lưu golden. Chạy lại hai implementation cùng dữ liệu và so quyền, lỗi, hiệu năng. |
| fixtures / specs | 4 / 9 | Giữ provenance, quyền sử dụng và hash. Thay generator sau khi tái tạo được fixture và schema. |

Tổng của các nhóm trên là 783. Dùng tên đường dẫn do Git trả về để gán owner; không phân loại theo ngôn ngữ dựa trên số lượng dòng.

## Liên kết đăng nhập Android và iOS

`ovg-mobile-build android-identity-links` và `ios-identity-links` thay hai trình cài Python trong `infra/mobile`. Chúng nối callback HTTPS và kho credential của hệ điều hành vào host Flutter đã tạo. Các lệnh và cấu hình ký tương ứng nằm trong [hướng dẫn tích hợp](../../infra/mobile/native/identity/README.md).

Trên Windows, so sánh CLI Rust với hai script ở commit `00c57557` trên 10 mẫu Android và 9 mẫu iOS. So cây XML gồm namespace, thuộc tính và thứ tự node, nội dung Kotlin, Swift và các giá trị plist kể cả đầu vào dạng binary. Kiểm tra tệp trước và sau khi từ chối tên miền, chế độ khởi chạy, liên kết đã xác minh, cấu hình ký, template không phù hợp và lần cài thứ hai. Chạy hồi quy bằng `cargo test --locked --manifest-path infra/mobile/build-tools/Cargo.toml`. Kiểm liên kết đã ký trên thiết bị thật thuộc nghiệm thu SPEC 073.

## Lưới cao độ trong Workbench

**Địa hình kỹ thuật → DEM đã nhập → Tạo lưới phân tích** gọi API Rust để đọc GeoTIFF đã lưu trong PostGIS. API kiểm quyền và khai báo mốc cao độ, ghi tệp vào thư mục tạm riêng, rồi gọi `ovg-raster-worker` cùng thư mục với executable của API. Worker Rust dùng GDAL và PROJ trên máy để chiếu sang EPSG:3857 và lấy mẫu tại tâm pixel. Các ô NoData trả về `null`. Kết quả chỉ có lưới vẽ được nếu tồn tại một ô có đủ bốn đỉnh hợp lệ. API kiểm lại quyền và sự tồn tại của lớp trước khi trả dữ liệu.

Khi dựng trực tiếp, cài bộ phát triển GDAL, đặt cùng `CARGO_TARGET_DIR` cho hai lệnh dưới đây và dùng cùng profile. Image API Rust đã có bước đóng gói cả hai executable.

```sh
export CARGO_TARGET_DIR="$PWD/target"
cargo build --locked -p openvietgis-api-rust
cargo build --locked --manifest-path crates/ovg-raster-worker/Cargo.toml
```

Trên Windows, 19 GeoTIFF tổng hợp được so trực tiếp với hàm lấy mẫu của FastAPI trên cùng GDAL. Kiểm toàn bộ mảng giá trị, giới hạn lưới tại tâm ô, min/max, mã EPSG, số ô thiếu và thông báo từ chối. Bộ mẫu gồm WGS84, Web Mercator, UTM ở hai bán cầu, lưới hẹp, raster 1.080.000 pixel cần thu nhỏ, mask riêng và dải cao độ sai quy ước. Phép so trên Windows chỉ đối chiếu thuật toán của bản Python. Worker Rust chạy trong một Windows Job Object giới hạn tài nguyên. Linux dùng process không phải root với giới hạn CPU và bộ nhớ.

Với PostGIS thử, đăng nhập dự án và mở DEM 12 × 14 trong Chromium trả đúng 166 mẫu hợp lệ và 2 ô NoData. Kiểm thêm CSRF, quyền khác dự án và khai báo đơn vị. Chạy bộ kiểm CLI bằng `cargo test --locked --manifest-path crates/ovg-raster-worker/Cargo.toml`. Job PostGIS Parity trên Linux bật thêm phép so với worker Python. Bài `apps/web-next/spec083-terrain-native-smoke.mjs` dùng một API loopback đang chạy, project có DEM và phiên test được cấp quyền qua các biến `OVG_TERRAIN_*`. Phần đối chứng thuật toán trong CI lấy hai tệp terrain_worker.py và raster_worker.py từ commit gốc b7c44880421a86da2a0650799af61d858e41df8a.

FastAPI cũng gọi binary Rust cho tuyến terrain-preview. Image FastAPI dựng worker cùng bản Debian với runtime và cài vào `/usr/local/bin/ovg-raster-worker`. Khi chạy từ checkout, đặt `OVG_RASTER_WORKER` thành đường dẫn tuyệt đối đến binary. API Rust tìm worker cạnh executable của API. Cả hai tiếp tục kiểm quyền trước và sau khi đọc DEM. Trên Windows, thử qua FastAPI với PostGIS thật và cùng GeoTIFF 12 × 14 cho đúng toàn bộ lưới tham chiếu. Kiểm yêu cầu thiếu CSRF, tài khoản khác dự án, khai báo độ cao sai, đường dẫn worker tương đối, binary bị thiếu và thử lại khi khôi phục binary.

Sau khi gỡ worker sản phẩm, Git còn theo dõi 755 tệp Python. Mốc này chỉ đếm đường dẫn. Phân tích ảnh raster, nắn ảnh và tính zonal vẫn cần chuyển từng tuyến.

## Tạo đường đồng mức E09 — ứng viên nhánh backend native

Baseline `e58dc615`. Tuyến POST raster/reports với method contour gọi `ovg-raster-worker --contour SOURCE BAND INTERVAL` trực tiếp từ Rust API, không fallback Python. Giữ quyền đọc/CSRF và kiểm tra lại quyền sau tính toán, hợp đồng GeoJSON EPSG:4326, quy ước physical Float32/NoData, giới hạn 1 triệu pixel, 100 mức, 50.000 đỉnh, 10.000 feature và thời hạn 65 giây. Báo cáo zonal, xử lý raster lưu bền và FastAPI tham chiếu vẫn dùng đường cũ.

Kiểm thử ứng viên trên VPS1: Rust 1.85.1, GDAL 3.10.3, thực thi không phải root; 11 bài worker pass, 4 bài oracle cũ bỏ qua trong lượt chạy thường. So riêng 6 ca với persistent_raster_worker.py từ baseline (WGS84, Web Mercator, UTM hai bán cầu, scale/offset, mask, NoData, từ chối khoảng quá nhỏ và raster rỗng): 6/6 pass, cùng cấu trúc và thứ tự feature, sai số tọa độ tuyệt đối tối đa 1.42e-14. Lệnh tái lập kiểm worker: `cargo test --locked --manifest-path crates/ovg-raster-worker/Cargo.toml` dưới người dùng thường có GDAL phù hợp. Chưa nghiệm thu HTTP/PostGIS, API workspace check chưa hoàn tất, chưa có CI tổng hợp hoặc bằng chứng release. Không đóng A2/A4 của SPEC 083 hay tuyên bố E09 hoàn tất.

## Thống kê theo vùng E09 — ứng viên nhánh backend native

Sau ứng viên contour `f1bf78c9`, cả hai method của POST raster/reports đi trực tiếp vào worker Rust, không fallback Python. Zonal dùng cùng bộ đọc GeoTIFF/CRS/band, mặt nạ Polygon/MultiPolygon GDAL, đọc block 512×512, giữ scale/offset, NoData, giới hạn 100 vùng/5.000 đỉnh mỗi vùng/20 triệu pixel cộng dồn và hạn 65 giây. Đầu ra giữ valid, nodata, min, max, mean, std, sum và thứ tự nhãn. Quyền dự án/CSRF và kiểm tra tồn tại sau xử lý không đổi. Đường lưu/derive raster và FastAPI tham chiếu còn Python.

VPS1: worker Rust 1.85.1, GDAL 3.10.3, thực thi không phải root. 14 bài hồi quy thường và 5 bài oracle tùy chọn (gồm zonal mới và 4 oracle đã có) đều pass. Đối chứng riêng 5 raster/25 vùng (EPSG:4326, 3857, 32648, 32748, vùng có lỗ, mask, NoData, ngoài raster, kích thước qua block 512) cho cùng kết quả thống kê, sai số quan sát bằng 0; contour chạy lại 6/6 pass. Kiểm thử tái lập zonal: `OVG_ZONAL_REFERENCE=/path/to/persistent_raster_worker.py cargo test --locked --manifest-path crates/ovg-raster-worker/Cargo.toml --test zonal -- --include-ignored`, cùng `raster_worker.py` từ baseline đặt cạnh oracle, Linux không phải root. Kiểm tra API `cargo check --locked --offline -p openvietgis-api-rust -j1` pass với Rust 1.89.0 trên cache cô lập, còn cảnh báo sẵn có. Toolchain chuẩn 1.85.1 cho API chưa hoàn tất (timeout khi biên dịch dependency); HTTP/PostGIS, hiệu năng, cross-host và CI tích hợp chưa nghiệm thu. Không đóng SPEC 064/083 hoặc tuyên bố E09 hoàn tất.

## Xem trước TIFF khi đặt điểm khống chế

Trong Workbench GIS, lệnh GEOREF mở **Định vị Raster / Vector**. Khi người dùng chọn TIFF và bấm **Đọc ảnh và kích thước**, API Rust gọi `ovg-raster-worker --inspect` để đọc ảnh, tạo PNG band 1 và trả checksum nguồn. Giới hạn đầu vào là 32 MiB, 2 triệu pixel và 16 band. Worker từ chối ảnh đã có thông tin định vị. Bước giải affine và warp vẫn đi qua bộ xử lý hiện có.

Trên Windows, so 19 TIFF tổng hợp với worker Python trên cùng GDAL. Các ca hợp lệ cho cùng PNG từng byte và cùng metadata. Đã thử mask, NoData, pixel không hữu hạn, ảnh rất hẹp/rộng, nhiều band, ảnh đã gắn CRS, affine hoặc GCP và band phức. Chạy lại kiểm thử CLI bằng `cargo test --locked --manifest-path crates/ovg-raster-worker/Cargo.toml`. Với một API loopback và dự án PostGIS thử, `spec083-terrain-native-smoke.mjs` nhận thêm `OVG_TEST_GEOREF_TIFF` để kiểm lệnh GEOREF, checksum và dịch dấu bằng bàn phím qua Chromium.
 ## Kiểm kê và nghiệm thu giao diện QGIS

`qgis-parity` thay hai CLI Python của SPEC 065. Đã sửa 96 đường dẫn nguồn bị cũ sau khi tách các thư mục Web. Trên cùng cây nguồn ở Windows, hai bản sinh tệp JSON trùng từng byte, gồm 105 lần khai báo alias, 157 lần khai báo route và 71 tiêu chí. Chế độ kiểm kê xác nhận đủ ánh xạ. Chế độ nghiệm thu vẫn trả mã lỗi 1 và cùng danh sách 71 tiêu chí thiếu bằng chứng. Sau khi chuyển hai CLI, Git còn theo dõi 760 tệp Python. [Lệnh tái lập](../../specs/065-qgis-ux-parity/quickstart.md).

## Ký gói plugin trên máy của nhà phát triển

`marketplace-sign` thay hai CLI Python của SDK đối tác. Lệnh `publisher` đọc manifest, tài nguyên và tạo gói v2. Nhà kiểm duyệt dùng `review` với khóa riêng biệt. Lệnh `assemble` kiểm kỳ phát hành, chữ ký, nội dung và định danh phiên bản trước khi ghi catalog. Cổng nhà phát triển hiển thị lệnh theo vai trò. Với danh mục v1, cùng binary chạy `merge-reviewed` để gộp các bản ghi đã duyệt và `publish-reviewed` để ký bằng khóa vận hành. SDK và API Rust dùng chung hợp đồng kiểm manifest và chữ ký.

Chạy `cargo test --locked -p plugin-key-rotation --test contribution_cli` để dựng lại catalog bốn plugin và so từng chữ ký với fixture SPEC 075. Trên Windows, chạy lại cả hai CLI từ phiên bản Python trước đó và binary Rust với cùng bốn gói, khóa thử và kỳ phát hành 2 cho cùng nội dung catalog và mọi chữ ký. Bài tích hợp `test_standalone_signing_and_safe_catalog_merge` kiểm chữ ký v1 do binary tạo qua bộ xác minh API hiện có. Sau khi chuyển hai CLI, nhánh còn 763 tệp Python được Git theo dõi.

Công cụ v1 kế thừa danh mục đã xác minh, giữ thứ tự các phiên bản và từ chối thay đổi nội dung của cùng mã plugin và phiên bản. Lỗi đọc, gộp hoặc ký giữ nguyên tệp đích. Một danh mục mới có tối đa 100 nhà phát hành và 500 phiên bản để FastAPI và Rust đều đọc được. Hai API giới hạn tệp ở 2.000.000 byte. Khi ký, dùng khóa vận hành riêng với các khóa nhà phát hành của danh mục.

Trên Windows, dùng danh mục mẫu do Python ký gồm bốn bản phát hành rồi thêm một plugin với nhãn tiếng Việt. Với cùng khóa và nội dung, CLI cũ và Rust trả cùng bằng chứng đăng ký, chữ ký nhà phát hành, thứ tự của cả năm phiên bản và chữ ký vận hành. Bộ đọc FastAPI xác minh cả năm. Sau khi chuyển các caller của công cụ vận hành, Git còn theo dõi 762 tệp Python. [Các lệnh trên cổng xét duyệt](../../specs/083-shared-platform/plan.md#phát-hành-danh-mục-plugin-v1).

## Bước dựng camera, GNSS và ảnh khảo sát

`ovg-mobile-build media-provider` cài mã cầu nối Rust, Kotlin và Swift vào host Flutter đã tạo. `vendor-pubspec` điều chỉnh các đường dẫn package, kể cả renderer của plugin. Lệnh dựng mobile và hai workflow SPEC 073 gọi trực tiếp các lệnh Rust. Khi chạy lại, trình cài giữ nguyên nội dung đã cấu hình, gồm quyền camera, Bluetooth, USB, quy tắc ProGuard và khai báo callback iOS.

So với `infra/mobile/install-media-provider.py` ở commit `3be39231` trên 11 trường hợp Android, iOS, host kết hợp, tên thư viện tùy chỉnh và lỗi template. Đối chiếu cây XML, plist, TOML và nội dung từng tệp nguồn. Kiểm cùng bộ đầu vào lần thứ hai và kiểm dữ liệu ban đầu khi một trong hai host sai cấu trúc. Bài `generated_host_installs_native_media_after_vendoring_and_shared_core` chạy các lệnh từ CLI với nguồn FFI của repo. Trên Windows, Rust 1.89.0 đã qua toàn bộ 11 bài kiểm của crate. Lần thử dựng APK tại máy này dừng ở bước kiểm tra công cụ vì thiếu `flutter_rust_bridge_codegen`. Camera, thiết bị GNSS thật và liên kết đăng nhập đã ký vẫn cần nghiệm thu trên máy đích.

## Bước dựng Android đã chuyển sang Rust

**Nghiệm thu gói Android.** Năm lệnh Rust trong `infra/mobile/release/tooling` thay các script Python đọc ELF, kiểm APK với Android SDK, so nội dung giữa hai bản dựng, lập danh mục Cargo/Pub và kiểm ma trận SPEC 073. Năm workflow đã chuyển caller. Sau khi bỏ tám tệp triển khai và kiểm thử Python, Git còn theo dõi 765 tệp `.py` trên nhánh này.

Đối chứng trên Windows dùng Android Build Tools 36.0.0 và APK debug 126.454.576 byte từ commit `2ae9b0a5b89b57686075964d1b596611469b6c39`, SHA-256 `e9b7480f6717c3141f112328e1c645717b93a23aaa5771c876cfc8ecae61a979`. Toàn bộ JSON khớp với báo cáo CI lưu trữ, gồm 592 mục nội dung, 8 thư viện ARM64 với 25 đoạn PT_LOAD và 363 thành phần Cargo/Pub. Bộ so payload trả lần lượt 0, 1 và 2 khi hai báo cáo giống nhau, có mục đổi và thiếu dữ liệu bắt buộc. Cùng APK bị từ chối ở chế độ release kể cả khi cung cấp đúng fingerprint của chữ ký debug. Báo cáo ma trận rỗng và báo cáo có dòng sai khớp bản Python. Cần nghiệm thu riêng việc cài và chạy bản dựng mới trên thiết bị 4/16 KiB. [Artifact CI dùng để đối chứng](https://github.com/nguyentrieu210/OpenVietGis/actions/runs/46462233033)

`infra/mobile/android_template.rs` xử lý SDK của flutter_rust_bridge, bộ lọc ABI ARM64, CargoKit cho Gradle 9 và quyền định vị foreground trong manifest. Workflow Android và lệnh build mobile dùng cùng CLI. Trên Windows, bốn đầu ra từ mẫu Flutter/FRB khớp byte với công cụ Python cũ. CLI trả mã lỗi và giữ nguyên tệp khi gặp phiên bản compile SDK ngoài mẫu. Bốn bài Rust chạy bằng rustc 1.89.0. Một lần chạy có thể kiểm lại bằng `rustc --edition=2021 --test infra/mobile/android_template.rs -o android-template-tests` rồi chạy binary vừa tạo.

Đợt này gỡ bốn script cùng hai tệp kiểm thử Python đã chuyển sang Rust. Kiểm kê bằng `git ls-files '*.py'` còn 777 đường dẫn. Các bước tạo native host, media provider, cấu hình kết nối tile cục bộ, đóng gói và kiểm chứng artifact vẫn có caller Python. Số tệp đã gỡ không đo được tỷ lệ hoàn thành các đường production.

## Đường production cần xử lý trước

CLI `ovg-mobile-build local-tiles HOST` cấu hình truy cập tile nội bộ cho host Flutter được tạo trên Android và iOS. Lệnh dựng sản phẩm và hai workflow SPEC 073 đã dùng Rust cho bước này. Trên Windows, năm ca đối chứng so cấu trúc Android XML, nội dung plist hoặc kết quả từ chối với script cũ ở `105e566a`: hai host cùng có mặt, cấu hình sẵn, HTTP tổng quát trên Android, policy Android khác và ngoại lệ ATS tổng quát trên iOS. Hai bài kiểm Rust xác minh chạy lại được và đầu vào xung đột giữ nguyên manifest. Ca cài và tải tile trên thiết bị thuộc gate Mobile. Sau khi gỡ script còn 773 tệp Python được Git theo dõi.

CLI Rust `infra/mobile/build-tools` chuẩn bị Rust host cho Flutter Android/iOS và kiểm tra cây phụ thuộc mà Cargo thực sự giải quyết. Đã so cấu hình TOML và SHA-256 của cả sáu tệp nguồn với host tạo bằng Python. Hai công cụ cho cùng kết quả khi kiểm tra cây SQLite thường và cây SQLCipher. Năm bài kiểm Rust thay thế các bài kiểm Python cho manifest, mã nguồn và workflow. Sau đợt này còn 774 tệp `.py` được Git theo dõi.

**E07 · Xuất lớp từ dự án.** Các thao tác xem trước, xác nhận và tải GeoPackage hoặc Shapefile ZIP đi qua API Rust. Bộ ghi dùng revision, mapping và CRS của lượt xem trước. Với GeoPackage, E07 ghi lớp vector thường, còn E13 dùng cùng bộ ghi và bổ sung snapshot riêng. Shapefile ZIP gồm SHP, SHX, DBF, PRJ và CPG UTF-8. Hàng đợi giới hạn hai tác vụ ghi đồng thời.

Trên Windows/PostGIS, bộ đọc Python và GDAL của QGIS 3.44.15 đọc lại hai tệp xuất từ lớp có tên tiếng Việt. Tọa độ, thuộc tính, EPSG:4326 và tên bảng khớp bản tham chiếu. Gửi lại cùng operation ID trả cùng job; tài khoản tổ chức khác nhận 404 khi tải. Bài Rust so phần bản ghi SHP/SHX/DBF cho điểm, đường, vùng có lỗ và kiểm tra lớp rỗng. Bộ ghi Python tham chiếu đã sửa trường ký tự thiếu giá trị: pyshp 3.1.9 từng ghi chữ `None`; cả hai bộ ghi nay để trống theo disclosure `DBF_TEXT_NULL_EMPTY`.

**E07 · Nhập GeoPackage.** Binary API chạy chế độ `--inspect-geopackage` trên bản sao chỉ đọc trong thư mục riêng, với giới hạn bộ nhớ, CPU, thời gian và dung lượng báo cáo. API chính kiểm tra quyền, fingerprint, revision và ghi PostGIS. Bộ đọc Rust liệt kê các lớp và chỉ giải mã lớp đã chọn. Với lớp thiếu CRS, người dùng có thể gán một trong bốn hệ tọa độ của hợp đồng E07 rồi kiểm tra lại.

Fixture SQL và JSON đối chứng nằm trong `apps/api-rust/src/transfers/geopackage/fixtures`. Chạy `cargo test --locked -p openvietgis-api-rust --lib transfers::geopackage` để kiểm bảng thuộc tính, EPSG, WKB hai thứ tự byte, polygon có lỗ, chọn lớp, giới hạn đầu ra và vị trí lỗi. Trên Windows, bài E07 qua HTTP/PostGIS đã kiểm tải, xác nhận, gửi lại, xuất và nhập lại GeoPackage; revision nội dung và schema khớp bản tham chiếu Python. Tại giới hạn 50.000 điểm, bộ đọc trả đủ ID và thuộc tính; khi thêm một điểm, danh mục ghi rõ số lượng vượt giới hạn.

**E07 · Nhập Shapefile ZIP.** API chạy `--inspect-shapefile` trong tiến trình Rust dùng cùng giới hạn với GeoPackage. E07 đã bỏ bước chép module Python và gọi interpreter. Bộ đọc mở ZIP trong bộ nhớ, giới hạn 64 mục và tổng 50 MiB sau giải nén, đối chiếu chỉ mục SHX với bản ghi SHP và giữ vị trí dòng DBF khi bỏ bản ghi đã xóa. Người dùng chọn lớp, gán CRS và chọn một trong bốn bảng mã khi nguồn thiếu CPG. Nếu CPG xác định được bảng mã, Workbench hiển thị giá trị chỉ đọc.

Mẫu `apps/api-rust/src/transfers/shapefile/fixtures/survey.zip` có lớp điểm Windows-1258 thiếu CPG, polygon có lỗ, đường đơn và đa phần, cùng một lớp thiếu thành phần. `expected.json` lưu danh mục và báo cáo lớp từ adapter Python. Rust đối chiếu trường, giá trị, ID, hình học, extent và finding. Các ca riêng kiểm DBF đã xóa, offset SHX sai và polygon nhiều vòng ngoài. Chạy `cargo test --locked -p openvietgis-api-rust --lib transfers::shapefile`. Ở ngưỡng 50.000 điểm, CLI trả đủ ID và thuộc tính cuối. Với 50.001 điểm danh mục từ chối chọn lớp.

Trên Windows với PostGIS thử riêng, `tests/rust-parity/e07_transfers.py` qua toàn bộ ca đối chiếu ba định dạng về quyền, revision, xác nhận, gửi lại, xuất và nhập lại. Gate cũng từ chối tệp ZIP sai đường dẫn, liên kết tượng trưng, tên trùng và dữ liệu nén hỏng. Chromium đã chọn Windows-1258 cho lớp thiếu CPG, xác nhận nhập và đọc lại hai tên có dấu cùng tọa độ bằng API danh mục.

**E10 · Xuất lớp GIS ra DXF.** `POST /cad/export` dùng tiến trình Rust giới hạn tài nguyên. Điểm, đường và vùng một vòng giữ tọa độ gốc theo đơn vị người dùng chọn. E10 giới hạn 10.000 đối tượng mỗi tệp. Bộ ghi E12 sử dụng cùng bảng lớp, block model space, handle và subclass R2010, với giới hạn riêng của connector. Tên lớp tiếng Việt dùng UTF-8. Header ghi mã trang 65001. Khi dùng một bản GDAL không nhận mã trang đó, tùy chọn mở `ENCODING=UTF-8` cho phép đọc thẳng văn bản. [Tài liệu trình đọc DXF của GDAL](https://gdal.org/en/stable/drivers/vector/dxf.html#character-encodings)

Chạy `tests/rust-parity/e10_cad_dxf.py --candidate <binary> --export-only` trên PostGIS thử riêng. Ca thử tạo dự án bằng API tham chiếu, xuất qua cả hai API, kiểm SHA, phiên bản DXF, đơn vị, tọa độ, thuộc tính lớp, tính hợp lệ bằng ezdxf và các yêu cầu bị từ chối khi revision cũ hoặc chưa chấp nhận mất thuộc tính. Chế độ mặc định vẫn chạy toàn bộ bài E10, gồm cả nhập và định vị.

**E12 · Xuất lớp và đồng bộ QGIS.** Tuyến integration-hub có bốn định dạng xuất gồm GeoPackage, GeoJSON, PostGIS SQL và DXF R2010. Bốn bộ ghi và bước tính diff khi QGIS đồng bộ GeoPackage chạy trong tiến trình Rust với bộ nhớ 512 MiB, thời gian chờ 20 giây và tối đa bốn tác vụ đồng thời. Tiến trình chỉ nhận các hàng đã lọc quyền hoặc tệp người dùng tải lên, cùng các revision liên quan. API tính SHA-256 trên nội dung trả về và ghi audit. QGIS kiểm checksum trước khi nhận tệp.

`tests/rust-parity/e12_adapter_transfer.py` kiểm API Rust và API tham chiếu trên PostGIS riêng. Ca kiểm tra bao gồm credential chỉ đọc, credential thiếu grant, GeoPackage, nội dung GeoJSON và SQL, tọa độ DXF sau chuyển sang UTM, diff SHA-256 với cùng revision và chặn ID nguồn trùng. Đối tượng vắng trong tệp được liệt kê ở bản xem trước. Chỉ yêu cầu xóa tường minh mới tạo thao tác xóa. Cần chạy thêm `e12_profiles.py` và `e12_catalog.py` cho quyền theo vùng và các adapter đã công bố.

**E13 · Gói khảo sát và đồng bộ.** API Rust tự tạo lớp vector GeoPackage, nhúng snapshot cùng giao dịch SQLite, xác minh checksum khi đọc, kiểm dữ liệu bản nháp và tính hash để gửi lại. Phạm vi phát hành gói gồm Point, LineString, Polygon và bốn CRS được phép.

Trên Windows với PostGIS, ba bài đối chiếu tại `tests/rust-parity/e13_packages.py`, `e13_download.py` và `e13_field_offline.py` dùng cùng tùy chọn `--candidate` trỏ vào binary API. Bài cuối gửi lại biên nhận đã ghi giữa hai phiên bản API theo cả hai chiều, so toàn bộ JSON kể cả thời điểm tạo. Các mốc thời gian trong phản hồi HTTP của phiên bản cũ được xuất về UTC để hai phiên bản trả cùng chuỗi bất kể múi giờ của PostGIS. Snapshot của gói đã phát hành giữ checksum gốc.

Bài Rust `vector_export::tests::registered_crs_typed_columns_and_legacy_geometry_bytes` so byte WKB với bộ ghi trước đó, WKT của danh mục CRS, phạm vi, lỗ trong polygon, trường số, boolean, ngày giờ, tiếng Việt và null. Có ca gói rỗng cho cả 12 cặp kiểu hình học và CRS. Trên GeoPackage từ HTTP, GDAL của QGIS 3.44.15 đọc được lớp điểm EPSG:4326 với đúng tọa độ và thuộc tính.

1. **E15 xuất tệp số nhà.** CSV, GeoJSON, DXF R2010 và Shapefile ZIP chạy bằng binary API trong tiến trình riêng, giới hạn hai lượt xuất đồng thời, 64 MiB mỗi yêu cầu và mỗi tệp. Rust giữ thứ tự trường người dùng chọn và thứ tự khóa đối tượng JSONB khi ghi tệp. Với DXF, điểm và nhãn giữ tọa độ gốc. Nhãn dùng số nhà hoặc mã công trình nếu người dùng đã chọn trường tương ứng. API chính kiểm tra quyền, dùng kho artifact theo dự án và ghi nhật ký. Shapefile lưu tọa độ nguồn, khai báo UTF-8 và hệ quy chiếu. Biên nhận cho biết số điểm thực ghi. Khi nhập chứng cứ, Rust tính fingerprint từ tệp gốc và cấu hình ghép cột, sau đó tra lô đã ghi trong cùng dự án. Với lô mới, cả năm định dạng CSV, GeoJSON, XLSX, Shapefile ZIP và DXF đi qua bộ đọc Rust. Với Shapefile, mỗi thuộc tính DBF được ghép với bản ghi SHP ở cùng vị trí, kể cả khi tệp chứa bản ghi đã đánh dấu xóa. CSV giữ số nhà như 0009, dấu xuống dòng trong trường có ngoặc kép và dòng bắt đầu bản ghi để sửa lỗi. Bộ đọc XLSX giữ tọa độ ô và số dòng gốc trên trang tính. Với DXF dạng văn bản, Rust đọc nhãn TEXT, MTEXT và thuộc tính INSERT trong không gian mô hình. Sổ cấp số nhà XLSX trong gói quyết định chạy bằng Rust ngay cả khi máy thiếu Python. Dự thảo quyết định và phụ lục PDF dùng Rust với phông Noto Sans nhúng và nội dung tìm kiếm được. Rust tạo cả biển QR cho phương án đã duyệt. Cả bốn loại tệp của gói phương án đã chạy native và ảnh API Rust đã bỏ yêu cầu cài gói python3-qrcode trong Dockerfile. Hồ sơ theo từng công trình dùng cùng tiến trình Rust. Workbench xuất phiếu kiểm tra, hồ sơ xác nhận, phiếu số nhà và biển số. Bộ tạo DOCX/PDF nhúng bằng Python đã được gỡ khỏi API Rust. [Kiểm tra hồ sơ công trình](../../specs/083-shared-platform/plan.md#hồ-sơ-theo-từng-công-trình). [Kiểm tra tem QR](../../specs/083-shared-platform/plan.md#quét-tem-số-nhà-từ-bản-in). [Đối chiếu mẫu PDF và phạm vi phụ lục](../../specs/083-shared-platform/plan.md#in-dự-thảo-và-phụ-lục-số-nhà). [Đối chiếu sổ cấp số nhà](../../specs/083-shared-platform/plan.md#sổ-cấp-số-nhà-theo-phương-án). [Đối chiếu nhập DXF](../../specs/083-shared-platform/plan.md#nhập-chứng-cứ-số-nhà-từ-dxf). [Luồng bàn giao và phép đối chiếu](../../specs/083-shared-platform/plan.md#bàn-giao-số-nhà-từ-workbench).
2. **E08–E10.** Với DXF chữ R2010/R2013/R2018 và CRS mặt phẳng đã biết, `apps/api-rust/src/cad_import.rs` đọc POINT, LINE, LWPOLYLINE, ARC và CIRCLE có cấu trúc chuẩn. Rust tính hình học, sai lệch xấp xỉ, đối tượng bị loại và fingerprint trong tiến trình giới hạn tài nguyên. Ngưỡng là 10.000 đối tượng, 4.096 điểm cho một đường cong và 200.000 vị trí cho toàn bản vẽ. Các cấu trúc cần bộ giải mã tương thích, định vị bằng điểm khống chế, bản nháp và delta còn gọi Python qua `cad_worker.rs`. Trên Windows đã đối chiếu cả đường Rust và adapter qua bộ E10. [Nghiệm thu nhập DXF từ Workbench](../../specs/083-shared-platform/plan.md#nhập-dxf-từ-workbench).
3. **E01–E07, E11–E14, E16–E18.** Mỗi hợp đồng engine gắn route/CLI thực, service Rust, role PostGIS, owner release và bài parity liên quan. Đưa UI/SDK sang đường native đã kiểm chứng. Bao gồm migration runner, connector, mobile bridge, đóng gói, test và rollback.
4. **Kết thúc.** Rà lại toàn bộ tệp và lời gọi interpreter trong source, generated code, image và CI. Chạy test DB/object storage, native host và profile phát hành trên cùng SHA. Ghi rõ dependency hệ thống nào là engine ngoài, ABI của nó và biên dữ liệu/quyền. Giữ bằng chứng tương đương trước khi retire implementation cũ.
