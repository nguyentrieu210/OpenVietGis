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

## Đường production cần xử lý trước

1. **E15 xuất tệp số nhà.** Handler `apps/api-rust/src/house_numbering/files.rs` lấy dữ liệu qua `crates/ovg-storage/src/house_numbering/files.rs`. Chứng minh CSV public theo byte, rồi xử lý CSV private với giá trị cấu trúc, GeoJSON, Shapefile, DXF, import và hồ sơ in. Giữ thứ tự trường, escaping, BOM, miền quyền, audit, giới hạn input/output và slot.
2. **E08–E10.** Theo caller từ `apps/api-rust/src/cad_worker.rs` và adapter raster/processing tới implementation thật. Thu fixture, lỗi provider, timeout, hủy, giới hạn tài nguyên, CRS và hình học. Engine chuyên dụng chạy với adapter tối thiểu.
3. **E01–E07, E11–E14, E16–E18.** Mỗi hợp đồng engine gắn route/CLI thực, service Rust, role PostGIS, owner release và bài parity liên quan. Đưa UI/SDK sang đường native đã kiểm chứng. Bao gồm migration runner, connector, mobile bridge, đóng gói, test và rollback.
4. **Kết thúc.** Rà lại toàn bộ tệp và lời gọi interpreter trong source, generated code, image và CI. Chạy test DB/object storage, native host và profile phát hành trên cùng SHA. Ghi rõ dependency hệ thống nào là engine ngoài, ABI của nó và biên dữ liệu/quyền. Giữ bằng chứng tương đương trước khi retire implementation cũ.
