# SPEC 079 — OpenVietGIS Mobile Survey Workbench

Input: Mobile tương đồng vTools Survey 1:1 về bố cục và thao tác; mở rộng SPEC 073 (native mobile), 075 (plugin), 077 (universal frontend), nhóm roadmap field/offline và GIS workspace.

## Mục tiêu
Giữ duy nhất ứng dụng Flutter hiện có, Rust Core, SDK, quyền và hợp đồng native. Không tạo engine hoặc app song song. Tương đồng vị trí điều khiển và quy trình khảo sát vTools Survey, dùng tài nguyên nhận diện riêng OpenVietGIS. Tham chiếu công khai: https://bandolamnghiep.com/api/media/file/word-image-8.jpg . Tương đồng từng pixel cần đối chiếu thiết bị thật.

## Bản đồ chính
Mở thẳng bản đồ local, không bắt buộc tài khoản, AppBar lớn hay bottom navigation. Thanh nổi trên gồm menu, camera, tìm kiếm, layer và tùy chọn. Tâm ngắm cố định giữa map; tọa độ tâm theo camera, phân biệt GPS thực. Cụm phải có la bàn, GNSS, zoom +/− và mức zoom. Góc dưới phải nút (+) và GPS; góc dưới trái tọa độ, CRS, tỷ lệ, độ chính xác và trạng thái track nếu có. Hỗ trợ safe area, màn hình dọc/ngang, tablet, chữ lớn, nhãn trợ năng, sáng/tối, thao tác một tay.

## Menu và biên tập
Menu trái gồm dự án, dữ liệu, điểm mốc, điểm/đường/vùng, tracklog, lớp, nền/offline, CRS, GNSS, ảnh, biểu mẫu, nhập/xuất, processing, plugin, đồng bộ, thiết lập. Nút (+) mở tạo điểm/đường/vùng, đo vẽ, waypoint và tracklog. Biên tập trực tiếp bằng chạm, tâm ngắm, GPS hoặc nhập XY; snap, thêm/xóa/di chuyển đỉnh, undo/redo, lưu/hủy; giữ draft khi lỗi, xác nhận trước bỏ draft. Không nhập JSON cho thao tác nghiệp vụ thông thường. Tìm kiếm tọa độ, địa chỉ, thuộc tính; điều hướng camera. Công cụ chưa có capability phải ghi rõ chưa hỗ trợ.

## GPS, đo vẽ, track
Xin quyền theo thao tác; báo từ chối, tắt GPS, timeout và fix cũ. Hiển thị tọa độ, accuracy, độ cao, tốc độ, hướng, vệ tinh/RTK nếu nguồn cung cấp thật. Không suy đoán RTK. Marker GPS độc lập với tâm ngắm; định vị map, dẫn hướng waypoint, đo khoảng cách/diện tích/chu vi/phương vị theo phương pháp phù hợp. GNSS ngoài Bluetooth/USB, NMEA/NTRIP theo adapter thực. Tracklog bắt đầu/tạm dừng/tiếp tục/kết thúc, lưu và GPX; ghi nền chỉ khi quyền và runtime hỗ trợ.

## Layer, nền, CRS, offline
Layer tree bật/tắt, nhóm, thứ tự, zoom extent, opacity, style, nhãn, thuộc tính, lọc và lớp đang sửa. Nền street/satellite/terrain, XYZ/TMS/WMS/WMTS/vector tile, MBTiles/PMTiles và nguồn riêng theo quyền. Tải vùng theo zoom, dung lượng, tiến độ, hủy/tiếp tục; offline mở, định vị, sửa, lưu và xuất. WGS84, UTM, VN-2000 múi 3°/6° và kinh tuyến địa phương, HN-72, EPSG/WKT/PROJ theo năng lực CRS đã kiểm chứng. Không tự gán CRS nguồn.

## Dữ liệu và nghiệp vụ
Native drivers cho GeoPackage, GeoJSON, Shapefile, KML/KMZ, GPX, TAB/MIF, DXF/DGN, CSV/TXT, Excel, GeoTIFF, GeoPDF, MBTiles/PMTiles, GML theo khả năng đọc/ghi cụ thể. Bảng thuộc tính dạng bảng/form, chọn đối tượng chồng lấn, tìm/lọc/sửa, Unicode và mã tiếng Việt cũ khi nhập. Form động text, số, ngày, danh sách, ảnh, chữ ký, QR, ràng buộc. Camera EXIF/GeoTag, thời gian, tọa độ, accuracy, hướng, liên kết đối tượng, giữ ảnh gốc và bảo vệ riêng tư. Processing Buffer/Clip/Intersect/Union/Dissolve/Difference/Spatial Join/Reproject/Centroid/Simplify/Topology/Validation qua Rust, biểu mẫu trực quan. CAD bảo toàn entity/Handle/layer/style theo driver. 3D, DEM, point cloud, 3D Tiles, Landsat/Sentinel, NDVI/NDWI theo capability.

## Workspace, plugin, AI, sync
Local không cần Internet; Connected theo quyền server, tenant isolation, revision, audit, hàng đợi offline, xung đột không tự ghi đè. Khôi phục dự án, viewport, layer theo phạm vi an toàn; không tự di chuyển dữ liệu. Plugin đăng ký command/menu/form/layer/task qua SDK và sandbox; không hardcode nghiệp vụ. AI/MCP mở theo yêu cầu, sử dụng dữ liệu và quyền thật.

## Chất lượng
Flutter hiển thị, Rust xử lý; không khóa UI bởi tác vụ lớn; giữ dữ liệu khi mất mạng/đóng bất ngờ. Mỗi nút hoạt động qua hợp đồng thật hoặc bị vô hiệu hóa có giải thích. Không báo thành công giả. Người dùng hoàn thành khảo sát từ mở bản đồ đến xuất và đồng bộ mà không phải chuyển ứng dụng. Không thay đổi Web/Desktop ngoài hợp đồng cần thiết.
