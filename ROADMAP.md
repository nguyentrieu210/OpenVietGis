> **2026-12-06 active `main` baseline (SPEC 084–099 + Open Core AGPL-3.0):** All 16 active specifications ([`specs/README.md`](specs/README.md)) are now source-integrated on `main`, and the project operates under the **AGPL-3.0-or-later Core + Open Core Enterprise modules + Dual-Licensing** model ([`LICENSING.md`](LICENSING.md) · [`CLA.md`](CLA.md)). Older R001–R015 roadmap details below are historical traceability records linked to immutable Git revisions, not release certification.

# OpenVietGIS — Roadmap tổng thể

**Baseline hiện tại:** 2026-12-06 (sau khi gộp xong đợt SPEC 084–099)

**Định hướng:** [Product](docs/product.md) · **Giấy phép & Open Core:** [LICENSING.md](LICENSING.md)

**Nguyên tắc:** [Constitution](.specify/memory/constitution.md) · [ADR index](docs/adr/README.md) · **Danh mục SPEC:** [specs/README.md](specs/README.md)

## Trạng thái `main` hiện tại (2026-12-06) & Lộ trình v1.0

| Nhóm SPEC | Năng lực đã tích hợp trên `main` | Ghi chú hiện trạng thực tế (không nói quá) |
| --- | --- | --- |
| **084 + 085** | 1 Frontend thống nhất (`apps/frontend`), Backend 100% Rust (`apps/api-rust` + `crates/`), Rauthy OIDC | 4 cờ server (`desktop-auth`, `mobile-auth`, `spec085-rebase`, `e11-candidate`) đang tắt mặc định trong `Dockerfile.api-rust`; `mlt-tiles-candidate` giữ tắt trên Rust 1.89 (dùng MVT). |
| **086 + 089 + 092 + 095** *(Nhóm A)* | VN-2000 đầu-cuối, **31 thuật toán Vector**, Domains/Subtypes/Attribute Rules, Expression Engine, Field Calculator | Web (PostGIS) bật đủ 31/31; **Desktop cục bộ bật 31/31**: 7 thao tác R008 + 23 thuật toán phân tích qua `ovg-mobile-engine::analysis` (`#216`) và `Reproject` làm như QGIS ([SPEC 101](specs/101-desktop-reproject-layer/spec.md), `#224`): layer mới lưu ở CRS đích, CRS lưu trữ theo từng layer ([ADR-016](docs/adr/ADR-016-desktop-layer-crs.md)). |
| **087 + 088 + 090 + `#189`** *(Nhóm B)* | Raster/Terrain (`ovg-terrain`, `ovg-raster-worker`), Desktop GIS parity, OGC API Features / WFS 2.0 / WMS 1.3.0, Managed QGIS Sync | Token OGC gửi qua HTTP header. Đồng bộ QGIS cần tiếp tục QA trên dữ liệu thật cỡ lớn. |
| **091 + 093 + 094** *(Nhóm C)* | Đa định dạng `ovg-formats` (SHP/GPKG/GeoJSON/KML/CSV/FlatGeobuf/GeoParquet/DXF), Cartography PDF/symbols, Point-Cloud 3D analytics | DXF chuyên sâu giao `OpenVietCAD` lo; OpenVietGIS chỉ giữ cầu nối georef và trao đổi DXF R2010 cơ bản. |
| **096 + 097 + 098 + 099** *(Nhóm D)* | Georef UAV khảo sát, COG DSM/DTM/ortho, đồng mức, LAS 1.4/LAZ/PLY, Mesh 3D có texture (OBJ/GLB/3D Tiles), Báo cáo PDF/JSON kiểu Metashape | COLMAP chạy trên **Linux GPU NVIDIA** (dense CUDA) và **Windows CPU** (căn chỉnh và bình đồ xem trước, bật bằng feature `photo-windows-cpu-preview`, `#219`; chưa bật trong bản phát hành). SPEC 100 đã nối `georef.json` vào báo cáo (`#209`) và sản phẩm (`#211`, `#212`, `#214`, `#217`, `#218`). Dense từ kết quả tối ưu camera hiện chỉ nhận camera PINHOLE và CRS UTM, nên sản phẩm VN-2000 từ đường này còn chờ. |

### Kế hoạch khóa phạm vi & hoàn thiện v1.0 (từ 2026-12-06)

Sau khi hoàn tất PR nối `georef.json` (SPEC 100), **khóa cứng phạm vi tính năng** (không đẻ thêm SPEC mới) và triển khai tuần tự 5 pha:

1. **Pha 0 — Khép kín tích hợp & dọn bàn:** Hoàn tất `#208` (cache CI Desktop) & `#209` (nối `georef.json` SPEC 100), xử lý phương án hỗ trợ Windows Photogrammetry nếu cần, và khóa phạm vi tính năng.
   - **Xong ngày 2026-12-06:** `#208`, `#209`; SPEC 100 lát 2 (`#211`, `#212`, `#214`, `#217`, `#218`); Windows Photogrammetry CPU chuyển từ `#186` sang `#219`. `#185` và `#178` đã đóng.
   - **Khóa phạm vi tính năng từ ngày 2026-12-06:** không mở SPEC mới; DXF chuyên sâu giao `OpenVietCAD`. Việc còn lại chỉ là bật, sửa và nghiệm thu phần đã có (Pha 1–5).
   - **Ngoại lệ thứ nhất, chủ dự án duyệt ngày 2026-12-07:** [SPEC 101](specs/101-desktop-reproject-layer/spec.md) — `Reproject` trên Desktop làm như QGIS (layer mới lưu ở CRS đích), cần CRS lưu trữ theo từng layer ([ADR-016](docs/adr/ADR-016-desktop-layer-crs.md), đã duyệt 2026-12-07, kể cả UTM 48N/49N cho layer Desktop).
   - **Ngoại lệ thứ hai, chủ dự án duyệt triển khai ngày 2026-12-07:** [SPEC 102](specs/102-cad-gis-cross-reference/spec.md) — mở CAD trong GIS và GIS trong CAD dạng tham chiếu chỉ đọc, không xuất/nhập qua lại, không ghi ngược (R012, R004-A). Không mở thêm SPEC nào khác.
   - **SPEC 101 gộp ngày 2026-12-07 (`#224`):** Desktop cục bộ đủ 31/31. Nghiệm thu đúng SHA `c0c6cd6e`: SPEC 074 Wave 1 Desktop đạt trên macOS và Ubuntu, Windows đạt bước test; SPEC 073 native đạt, kèm SC-009 chạy trên chính bản phát hành trước (`53b6f421`); Flutter (SC-011), Rust Platform, CI Core đều đạt. Lần đo SC-008 đầu tiên sau khi gộp không đạt (470 s; tile 7,9× và tile VN-2000 thiếu đối tượng); `#229` sửa theo `/code-review` và tăng tốc đường ghi, đường tile. SC-008 trên runner Windows, đúng SHA mã cuối `93af4091` (run `47787686919`): reproject 200 000 thửa 20,9 s (≤60 s), bộ nhớ tăng 7 MiB (≤512 MiB), tile VN-2000/WGS 84 1,16× (≤1,5×), hủy giữa chừng không để lại lớp. Trên SHA đó CI Desktop 3 hệ điều hành, native, Flutter, CI Core và Rust Platform (fmt, Clippy, test) đều đạt; Cargo Audit đỏ do RUSTSEC-2026-0649/0650 của `serde_json`, sửa trên `main` ở `#234`. `#229` gộp ở `d8a8e210`.
   - **SPEC 103 (ứng viên, `#235`, chủ dự án duyệt tiếp tục ngày 2026-12-07):** [Cloud Storage and Publication](specs/103-cloud-storage-publication/spec.md) — ghi lại yêu cầu Cloud đã có theo ADR-010 (R005/R010), không mở rộng phạm vi, không phê duyệt ranh giới tin cậy mới; tắt mặc định. Danh sách ngoại lệ cần đối chiếu với `#231` khi gộp.
2. **Pha 1 — Mở khóa phần code đã có sẵn:** Bật & nghiệm thu `desktop-auth-candidate` + `mobile-auth-candidate` trong `Dockerfile.api-rust` (test Rauthy PKCE/refresh/revoke); nối `parameters` IPC trên Desktop sang `ovg-mobile-engine::analysis` để bật nốt 23 thuật toán local; kiểm tra và bật `spec085-rebase-candidate`.
   - **Đã gộp ngày 2026-12-06:** `#216` nối `parameters` IPC, Desktop cục bộ bật 30/31 thuật toán (chỉ còn `Reproject`, xem SPEC 101). Nghiệm thu đúng SHA `48c28798`: Rauthy, CI Desktop and Mobile, Rust Platform, E11, GeoArrow/MLT, SPEC 089 đều đạt; trên `main` `53b6f421`: CI Integration và CI Desktop and Mobile đạt.
3. **Pha 2 — Tinh gọn Frontend (1 agent duy nhất):** Rà UX nối đầu-cuối SPEC 084–099 trên `apps/frontend`, xử lý responsive, ẩn/nhóm bớt menu theo vai trò, cập nhật ảnh chụp thực tế mới trong `apps/frontend/public/brand/product/`.
4. **Pha 3 — Cứng hóa Backend & Chống nghẽn tải:** Tách DB transaction khỏi Rayon execution trong `apps/api-rust/src/processing.rs` (`#227`: nhận job và công bố kết quả trong hai transaction ngắn, phần CPU chạy ngoài transaction, hủy có hiệu lực ngay cả khi job đang chạy); gom kết nối PostgreSQL `LISTEN` (`#230`: mỗi tiến trình API chỉ giữ một kết nối LISTEN dùng chung `AppState.notices`, thay vì một kết nối cho mỗi stream SSE; có ping để phát hiện kết nối chết); `.unwrap()` trên request path đã được rà, không cái nào do dữ liệu request gây ra; handler panic hoặc treo quá 120 s trả về phong bì lỗi JSON kèm request ID (`#228`, quá giờ trả 504). Còn lại của Pha 3: rate-limit chung cho cả API (hiện chỉ có giới hạn riêng ở navigation, extensions, processing, field offline và lifecycle). Workspace gốc đã bỏ hẳn `chrono` để dùng `time` (#221, #222, #223, #225, 2026-12-07); `deny.toml` không còn ngoại lệ RUSTSEC-2026-0543. Còn lại: `crates/ovg-native-providers` (ngoài workspace gốc) vẫn dùng chrono cho feature `ogr` (desktop `native-ogr`); arrow/parquet và các thư viện của desktop như gdal, datafusion vẫn kéo chrono gián tiếp.
5. **Pha 4 & 5 — QA Dữ liệu thật & Đóng gói v1.0:** Kiểm thử tải trên bộ dữ liệu VN-2000 thật (50k–200k thửa, ảnh UAV thật, kết nối QGIS thật), ký số bộ cài Desktop/Mobile, hoàn thiện gói cài đặt self-host Docker Production + Commercial License / Enterprise modules ([LICENSING.md](LICENSING.md)).

---

## Mục tiêu phát hành duy nhất: v1.0 (Lịch sử đối chiếu)

[SPEC 083 — Component chung, lõi Rust và chức năng theo nền tảng](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/083-shared-platform/spec.md) đối chiếu R004, R006 và R008–R015 trên Web, Studio và Mobile. Đang triển khai; phụ thuộc hợp đồng engine 064 và các cổng nền tảng 070, 073–077, 080–082.

[SPEC 084 — Unified Frontend: One Product, Two Hosts](specs/084-product-architecture/spec.md) chốt kiến trúc 8 tầng và nền tảng Arco Design cho Web/Desktop, dựa trên SPEC 077/080–083. Frontend Lab thử nghiệm local cổng 8080; không thay thế frontend hiện tại trước khi đạt parity và nghiệm thu. Mobile Flutter giữ renderer native, chia sẻ Core, contract và token ngữ nghĩa. Trạng thái: đặc tả kiến trúc và nền tảng dependency thử nghiệm, chưa nghiệm thu tích hợp.

[SPEC 085 — Unified Rust Native Backend, Local-First Runtime & Multi-user Collaboration](specs/085-native-identity-kanidm/spec.md) thống nhất R002–R015 về lõi Rust, thực thi Native, định danh và lưu trữ local, Online/Offline, đồng bộ nhiều người, revision/conflict, Region Management và hợp đồng với Frontend SPEC 084. Kế thừa SPEC 064/065/066/073/074/083 và các SPEC nghiệp vụ liên quan. Revision 2: 12 nhóm trách nhiệm, vòng đời dự án/replica/branch, profile quyền Offline từng host, atomic rebase/conflict, chính sách vùng chồng lấn và contract SPEC 084 bất biến. Trạng thái: đặc tả yêu cầu, chưa nghiệm thu triển khai.

**Quyết định 2026-11-24:** gộp toàn bộ phạm vi từng dự kiến cho v1.1 vào **v1.0 thống nhất**. Không duy trì một sản phẩm v1.0 rút gọn và một sản phẩm v1.1 song song. Desktop OAuth, đồng bộ QGIS/Web, offline, GIS nâng cao, CAD/3D, raster, AI/MCP, plugin, cộng tác, quản trị bản đồ nền và vận hành đều thuộc mục tiêu này.

Xem [Spec 030](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/030-v1-unified-release/spec.md) · [Plan](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/030-v1-unified-release/plan.md) · [Tasks](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/030-v1-unified-release/tasks.md). **Đây là phạm vi phải hoàn thiện, không phải tuyên bố đã nghiệm thu.** Các bản đang chạy chỉ được thay thế sau khi ứng viên thống nhất vượt cổng release; giữ dữ liệu và bản rollback. Các ID lịch sử dưới đây vẫn dùng để truy vết kỹ thuật.

## Cách đọc

Đây là baseline phân rã sản phẩm thành các phần có đầu ra kiểm chứng được.
**Chỉ 001 và 002 đã có spec trong repo tại thời điểm ghi nhận.** Các nhãn 003–015
là thứ tự dự kiến cho nhóm năng lực, không khẳng định đã tạo 13 spec hay phải giữ
mỗi nhóm trong đúng một vòng triển khai.

- ID **R001–R015** là khóa truy vết ổn định, không đổi tên khi nhánh/spec được chia hoặc đổi số.
- 003 là ứng viên tiếp theo sau 002, không tự động được tạo bởi việc ghi roadmap.
- Số hàng không tạo phụ thuộc ngầm. Chỉ cột **Phụ thuộc** quyết định thứ tự bắt buộc.
- Nhóm quá lớn phải chia thành spec nhỏ hơn; giữ ID cha và bổ sung ID con cùng liên kết.
- Roadmap điều phối WHAT, ranh giới và phụ thuộc. Thiết kế kỹ thuật nằm trong plan/ADR.
- Tài liệu này không biến chức năng planned thành chức năng đang có.

**Trạng thái**: planned = chưa có spec chi tiết; in-progress = đang đặc tả/lập kế hoạch/
triển khai/kiểm chứng (ghi rõ giai đoạn); done = đã có bằng chứng nghiệm thu và convergence.
Mốc phát hành được đánh giá bằng kịch bản, không bằng số ô task hoặc tỷ lệ số spec.

## Các phần và phụ thuộc

| ID / nhãn dự kiến | Năng lực và đầu ra | Ranh giới phạm vi | Phụ thuộc | Trạng thái | Spec / bằng chứng |
| --- | --- | --- | --- | --- | --- |
| **R001 / 001** | Platform Foundation: khung chạy được, luồng persistence và quality gates | Dữ liệu mẫu dùng một lần; không GIS/tenant/business semantics | — | done | [Spec](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/001-platform-foundation/spec.md) · [Kết quả](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/001-platform-foundation/tasks.md#implementation-validation-results) · [Roadmap link](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/001-platform-foundation/roadmap-reference.md) |
| **R002 / 002** | Identity, Organization & Tenancy: user/org, Workspace/Project, quyền, invite, service actor và bootstrap | GIS, public share, billing và triển khai enterprise thực tế nằm ngoài 002 | R001 | done (tích hợp nội bộ) — CI 44243951469 xanh, review/convergence 118/118; SC-013 hoãn đo thực tế đến trước nghiệm thu/phát hành bên ngoài | [Spec](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/002-identity-organization-tenancy/spec.md) · [Roadmap link](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/002-identity-organization-tenancy/roadmap-reference.md) |
| **R003 / 003** | Spatial Catalog & CRS: đăng ký nguồn/layer tenant-scoped, schema/extent/CRS/capability rõ, đọc được bộ dữ liệu tham chiếu | Layer khác SourceAsset/DB table; chưa làm bộ import đa định dạng hay editor hoàn chỉnh | R002 | done (internal integration) — 64/64 tasks, 9/9 measured SCs, independent review/convergence and full CI 44336830562; final exact CI required before main promotion | [Spec](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/003-spatial-catalog-crs/spec.md), [Plan](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/003-spatial-catalog-crs/plan.md), [Tasks](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/003-spatial-catalog-crs/tasks.md) |
| **R004 / 004** | Map Workspace: mở Project, bản đồ nền, layer order/visibility, extent, chọn/xem feature và thuộc tính, lưu/mở lại cấu hình | Có đọc/query cơ bản và command/capability tối thiểu; query nâng cao ở R007, editor ở R006 | R003 | done (automated verified; T046/SC009 human observation open) | [Spec](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/004-map-workspace/spec.md) |
| **R005 / 005** | Import & Export: đưa dữ liệu hỗ trợ vào Project và xuất kết quả để đối chiếu ở công cụ khác | Chốt ma trận định dạng/CRS; có provenance, change unit/revision, validation và recovery tối thiểu; CAD ở R012 | R003, R004 | done (automated verified; SC-007 2.38s/0.94s, GDAL 3.10.3; T010/SC-008 human observation open) | [Spec](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/005-import-export/spec.md), ứng viên [SPEC 103](specs/103-cloud-storage-publication/spec.md) (`#235`, chưa lên `main`) |
| **R006 / 006** | Editing & Change History: vẽ/sửa hình học và thuộc tính, kiểm tra, commit/cancel, history và phát hiện stale revision | Mở rộng nền change của R003/R005; không giữ DB transaction theo phiên vẽ dài; CAD chính xác nâng cao ở R012 | R005 | done (automated verified) | [Spec](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/006-editing-change-history/spec.md) |
| **R007 / 007** | Attribute & Spatial Query: lọc/tìm/selection nâng cao, kết hợp bảng và bản đồ, truy vấn không gian có semantics rõ | Chỉ các truy vấn và phép kết hợp được spec chọn; không trì hoãn read/select cơ bản của R004 | R004, R005 | done (automated verified) | [Spec](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/007-attribute-spatial-query/spec.md) |
| **R008 / 008** | Processing & Jobs: thuật toán đăng ký, input/output, chạy và theo dõi tác vụ với kết quả kiểm chứng | Chọn ít thuật toán phục vụ workflow; job tối thiểu cần cho import có thể xuất hiện từ R005 | R005, R007 | done (automated verified — Buffer/Clip/Dissolve) | [Spec](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/008-processing-jobs/spec.md) |
| **R009 / 009** | Cartography & Output: ký hiệu/nhãn, legend, bố cục và xuất bản đồ có tỷ lệ/CRS phù hợp | Style cơ bản thuộc phạm vi R004; không ép làm bộ layout ngang desktop ngay lần đầu | R004, R005 | done (automated verified — PNG/PDF 150/300 DPI) | [Spec](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/009-cartography-output/spec.md) |
| **R010 / 010** | External Sources: raster, tile, dịch vụ GIS/OGC với capability và quyền rõ | Spec chọn từng adapter/protocol; không mặc định nguồn ngoài editable/offline; tile tối thiểu cần sớm không phải đợi nhóm này | R003, R004, R005 | done (automated verified — SSRF allowlist + read-only connectors) | [Spec](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/010-external-sources/spec.md), ứng viên [SPEC 103](specs/103-cloud-storage-publication/spec.md) (`#235`, chưa lên `main`) |
| **R011 / 011** | Team Collaboration: nhiều người làm cùng Project với change/conflict và luồng phối hợp/duyệt được chọn | Tái dùng auth/grants R002; không đồng nghĩa phải có live cursors, CRDT hay public sharing | R002, R006, R007 | done (automated verified — reviews/comments/activity/rebase) | [Spec](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/011-team-collaboration/spec.md) |
| **R012 / 012** | CAD Interoperability & Precision: trao đổi bản vẽ và thao tác chính xác phục vụ workflow GIS/CAD cụ thể | Chốt DXF/DWG read/write, entity mapping, đơn vị và mức bảo toàn; không hứa full AutoCAD hoặc DWG chỉ vì tên CAD | R005, R006, R007 | done (automated verified — ezdxf 2D DXF + COGO precision); [SPEC 102](specs/102-cad-gis-cross-reference/spec.md) tham chiếu chỉ đọc CAD ↔ GIS: đang tích hợp, chưa nghiệm thu | [Spec](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/012-cad-precision/spec.md) |
| **R013 / 013** | Field & Offline: gói dữ liệu được phép, thao tác hiện trường, đồng bộ và xử lý xung đột/revocation | Scope offline phải giới hạn theo quyền/capability; đồng bộ ghi cần cơ chế conflict của Core | R005, R006, R011 | done (automated verified — GeoPackage bundle + outbox sync) | [Spec](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/013-field-offline/spec.md) |
| **R014 / 014** | Module Framework & References: extension points/lifecycle, module nghiệp vụ mẫu tách Core | Ít nhất hai module khác nghiệp vụ kiểm chứng trước khi ổn định public SDK; không biến Số nhà thành Core | R006, R007 | done (automated verified — Core extension platform + 2 reference modules) | [Spec](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/014-module-framework/spec.md) |
| **R015 / 015** | Production & Commercial Readiness: vận hành cấu hình phát hành, cloud/self-host parity; thương mại khi cần | Tách operations khỏi billing/entitlement; không bắt chờ CAD/field/modules để phát hành team GIS; không trì hoãn safety baseline | R002, R005, R006, R011 cho bản team có biên tập | done (automated verified — self-host stack + Prometheus + isolated backup/restore) | [Spec](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/015-production-readiness/spec.md) |

Các phụ thuộc trên là baseline ở mức nhóm. Khi tạo spec nhỏ, phải ghi chính xác
contract/capability cần dùng, không chỉ viện dẫn cả một nhóm lớn. Nếu module tham
chiếu cần processing, thêm R008 vào phụ thuộc của slice đó trước khi mở spec.

## Audit độc lập R001–R015

[Spec 018 — Full Product Audit](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/018-full-product-audit/spec.md) đánh giá toàn bộ các mục trên theo từng yêu cầu và bằng chứng chạy thực tế trên đúng candidate. Trạng thái `done` kế thừa trong bảng chưa phải kết luận của audit 018; không được xem các cờ capability tĩnh hoặc smoke test là nghiệm thu sản phẩm. Xem [ma trận sơ bộ](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/018-full-product-audit/status-matrix.md) và [backlog nghi vấn](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/018-full-product-audit/gaps.md). Không thay đổi phạm vi R001–R015 hoặc tự động phát hành.

**Trạng thái phát hành hiện tại — chưa nghiệm thu profile:** các nhãn `done` trong bảng là trạng thái triển khai lịch sử, không phải chứng nhận production của candidate hiện tại. [G006 release gate](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/018-full-product-audit/remediation/G006-release-certification/evidence.md) tách 15 nhóm inventory khỏi số nhóm được nghiệm thu phát hành; [so sánh 016/017 và handoff nghiệm thu](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/018-full-product-audit/remediation/release-convergence.md) ghi các gate còn mở. Không chuyển trạng thái M1/M2/M3 hoặc quảng bá capability release khi thiếu bằng chứng cùng candidate, profile và review.

## Mốc nghiệm thu

| Mốc | Phạm vi tối thiểu | Kịch bản phải chứng minh | Trạng thái |
| --- | --- | --- | --- |
| **M0 — Nền** | R001 | Bootstrap, web/API/persistence, guard kiến trúc và kiểm thử có bằng chứng; xem kết quả 001 | done theo evidence 001 |
| **M1 — Dùng thử GIS local** | R002–R005 | Đăng nhập/chọn đúng tổ chức; tạo Project; nhập dữ liệu thuộc ma trận hỗ trợ; xem layer, chọn feature và thuộc tính; lưu/mở lại; xuất và đối chiếu count/schema/CRS/geometry theo tolerance đã chốt; kiểm tra từ chối truy cập chéo tenant | planned |
| **M2 — Làm việc thực tế** | M1 + R006, R007, R009 | Hoàn thành một workflow tham chiếu bằng Core: sửa dữ liệu, xử lý stale revision, truy vấn, truy vết thay đổi và xuất đầu ra bản đồ; benchmark theo dataset/môi trường được ghi trước khi thực hiện | planned |
| **M3 — Phát hành cho team** | M1 + R006, R007, R011 + operations slice R015 | Hai thành viên có quyền khác nhau cùng làm Project; revocation và concurrent change xử lý đúng; triển khai/upgrade, backup/restore và recovery được diễn tập trên profile phát hành; capability M2 nào được phát hành cũng phải đạt gate M2 tương ứng | planned |
| **Nhánh nâng cao** | R008, R010, R012–R014 theo workflow; commercial slice R015 khi bán dịch vụ | Mỗi nhánh có spec và gate riêng; không dùng tên sản phẩm desktop để thay tiêu chí nghiệm thu | planned |

Mốc M3 không tự bao gồm mọi nhánh nâng cao và không bắt buộc billing. Bản phân tích
chuyên môn cần thêm R008; bản có CAD cần R012. Phải ghi rõ cấu hình capability thực
sự phát hành thay vì coi một mốc là tất cả khả năng dự kiến.

## Các yêu cầu phải xuất hiện sớm

1. **Tenant/actor/permission** theo R002 phải đi xuyên catalog, feature, import/export,
   render, job, artifact, cache, module và đồng bộ ngay khi các đường đó xuất hiện.
2. **CRS và correctness** bắt đầu ở R003, được kiểm chứng lại cho mỗi adapter/transform.
   Không tự chọn storage CRS hoặc tham số VN-2000 bằng roadmap này.
3. **Change/revision/provenance** phải có ngay tại material mutation đầu tiên;
   import không được chờ tới R006 mới có lịch sử/actor và recovery.
4. **Read/select/query và style cơ bản** nằm ở R003/R004; R007/R009 mở rộng khả năng này.
5. **Command/capability contracts** xuất hiện cùng công cụ đầu tiên ở R004;
   R014 mở rộng framework đăng ký module thay vì giới thiệu command contract quá muộn.
6. **Object storage/jobs/tile delivery** được đưa vào khi workflow đầu tiên thực sự cần,
   theo ADR và contract, không tạo service rỗng cũng không trì hoãn vì số roadmap.
7. **Migration, backup/recovery, log, secrets, resource limits và performance budgets**
   là nghĩa vụ của từng tính năng. R015 hoàn thiện vận hành/release, không bắt đầu
   toàn bộ công việc an toàn.

## Chia việc cho agent

- Tiếp tục R002 theo spec/plan hiện có; roadmap không thay đổi ngầm phạm vi 002.
- Trong lúc R002 chưa nghiệm thu, chỉ research/đặc tả phần phụ thuộc trên contract
  được ghi rõ là đã Accepted hay còn draft. Không tuyên bố downstream implementation
  đã ổn định trên một nền đang thay đổi.
- Khi prerequisite đã chốt và có commit nền phù hợp, tách worktree/nhánh riêng cho
  mỗi agent hoặc feature. Giữ active-feature state riêng; checkout nhánh không đủ
  để bảo đảm Spec Kit đang trỏ đúng feature.
- Chốt contract, error semantics và data ownership trước khi FE/BE triển khai độc lập.
- Có thể song song FE–BE–test của cùng slice sau contract; R006/R007/R009/R010 có
  thể chia các luồng sau R005 vì không có phụ thuộc bắt buộc giữa các nhóm đó.
- Thay đổi contract chung, schema hoặc manifest do một đầu mối điều phối.
  Một agent tích hợp đối chiếu diff, migrations, tests và traceability trước khi gộp.
- Chỉ gọi capability done sau Spec Kit convergence và review; planned/spec-ready
  không có nghĩa implementation đã hoàn tất.

## Truy vết và cập nhật

1. Trước khi mở spec, đọc [Product](docs/product.md), roadmap entry và ADR liên quan.
   Chốt ranh giới, prerequisites, benchmark và kịch bản nghiệm thu của slice.
2. Spec mới ghi trong Input/summary: **Parent roadmap: ROADMAP.md, entry Rxxx** và
   liên kết Markdown tới anchor tương ứng. Roadmap phải liên kết trở lại spec thật.
3. 001–002 có companion `roadmap-reference.md` để thêm truy vết mà không sửa nội dung
   spec/plan đang được thực hiện. Không viết lại yêu cầu lịch sử chỉ để khớp roadmap.
4. Cập nhật roadmap trước khi thay cách phân rã; đối chiếu spec/ADR/contract bị ảnh
   hưởng. Constitution và Accepted ADR chỉ được đổi theo quy trình governance.
5. Nếu tách một nhóm, giữ ID cha, thêm ID con, dependencies, scope, trạng thái và link.
   Nhãn số 003–015 có thể đổi; không tái sử dụng ID để gán sang năng lực khác.
6. Ghi trạng thái kèm giai đoạn và bằng chứng. Chỉ chuyển done khi các slice bắt buộc
   đã nghiệm thu; không tính số task thành phần trăm hoàn thành toàn sản phẩm.
7. Trước khi mở spec tiếp theo, resolve các quyết định đến hạn trong
   [Product decision register](docs/product.md#các-quyết-định-phải-được-chốt-ở-spec-liên-quan).
   Không coi những đề xuất định dạng/engine/CRS chưa chốt là quyết định đã Accepted.

## Mốc truy vết ổn định

### R001

[Platform Foundation](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/001-platform-foundation/spec.md).
Bằng chứng và convergence: [tasks](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/001-platform-foundation/tasks.md#implementation-validation-results).
Dữ liệu mẫu của 001 không trở thành Project, Layer hay mô hình nghiệp vụ thật.

### R002

[Identity, Organization & Tenancy](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/002-identity-organization-tenancy/spec.md).
Đang triển khai P1 trên nhánh takeover/002-identity-tenancy; [checkpoint](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/002-identity-organization-tenancy/quickstart.md#21-p1-independent-hardening-checkpoint--2026-11-18) ghi 173 kiểm thử Python, 66 integration + performance, P1 audit/log, CI chuẩn bị, backup/restore và các bản sửa frontend; chưa qua P1 browser gate hoặc convergence. Chưa tích hợp vào main. Phạm vi và tiến độ chi tiết do artifacts 002 quyết định.

### R003

Spatial Catalog & CRS: implemented and converged for internal integration on verified R002 main. All 64 tasks and 9 SCs passed: scoped source/Layer metadata and immutable history, pinned typed feature inspection, six CRS definitions/eight explicit control-verified operations, real RLS/lifecycle/credential boundaries, restart/atomic retry, 10k measured HTTP benchmark and real browser workflows. [Final evidence](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/003-spatial-catalog-crs/quickstart.md#final-runtime-acceptance--2026-11-18), [measured report](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/003-spatial-catalog-crs/evidence/ci-44336830562.json). Exact runtime ea18f13 CI 44336830562 all three jobs green, independent review/convergence no blockers; final documentation commit requires its own full green CI before main promotion. No deployment; R002 SC-013 remains mandatory before external release.

### R004

Map Workspace.

- **R004-A — Unified Spatial Workspace**: [Spec 022](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/022-spatial-workspace/spec.md). In progress (Spec Kit; isolated candidate). Dependencies: R002, R003, R004, R006, R012; integrate after Spec 020 candidate is reviewed and committed. Shared project/session, capability-aware GIS/CAD/3D mode switching, safe draft handling and lazy engine lifecycle. No new CAD or 3D engine promised by this slice.
- **R012-A — CAD Bridge** (planned): authorized linking and explicit georeferencing of native CAD assets; depends on R004-A, R003, R005, R012.
- **R004-B — 3D Viewer** (planned): actual geographic 3D engine adapter, bounded first workflow using project data; depends on R004-A, R003 and R010. Terrain/model support follows measured acceptance; not part of R004-A.


### R005

Import & Export.

### R006

Editing & Change History.

### R007

Attribute & Spatial Query.

### R008

Processing & Jobs.

### R009

Cartography & Output.

### R010

External Sources.

Child [R026 — Integration Hub & Policy Gate](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/026-integration-hub-policy/spec.md): project-scoped, read-only adapter catalog and deny-by-default action policy. Slice 1 only; desktop sync, credential binding and production deployment remain gated.

Child [Spec 052 — Xuất nhiều lớp trong "Kết nối phần mềm"](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/052-integration-batch-export/spec.md): khối "Xuất dữ liệu" chọn nhiều lớp, tải hàng loạt cho QGIS/PostGIS/AutoCAD; dùng lại API xuất từng lớp của R026, không thêm quyền.

Child [R027 — Bidirectional Integration Sync](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/027-bidirectional-integration-sync/spec.md): Spec Kit initialized (spec/research/plan/data model/API draft/tasks) for QGIS-first approved two-way synchronization, durable identity/cursor/inbox-outbox, ACL/CRS, conflicts and rollback. **Foundation Slice A implementation candidate exists on the feature branch** (disabled QGIS binding registry + pure three-way diff; see [evidence](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/027-bidirectional-integration-sync/evidence.md)); no live write connector or automatic two-way sync implied. Depends on R026, R006, R002, R003, R010/R013. [Plan](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/027-bidirectional-integration-sync/plan.md) | [Tasks](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/027-bidirectional-integration-sync/tasks.md).

### R011

Team Collaboration.

- [R011-2 — Project Chat & Tasks](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/024-team-chat-tasks/spec.md): project messages, assigned tasks and map pins; depends on R002/R011 and integrated GIS ACL candidate. Implementation candidate; release validation pending. [V4 feature edit leases](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/024-team-chat-tasks/v4-feature-locks.md) extends R006 changeset conflict protection with renewable per-feature locks; [V5 feature discussion](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/024-team-chat-tasks/v5-feature-discussion.md) adds comments, mentions and feature-linked tasks.

### R012

CAD Interoperability & Precision.

### R013

Field & Offline.

### R014

Module Framework & References.

Child [Spec 019 — House Numbering Plugin](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/019-house-numbering-plugin/spec.md): isolated technical candidate implemented and automated-verified across dynamic module UI, PostGIS workflows, browser/mobile, security, 10k/100k performance and DB+artifact recovery. [Plan](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/019-house-numbering-plugin/plan.md) | [Tasks](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/019-house-numbering-plugin/tasks.md) | [Convergence evidence](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/019-house-numbering-plugin/evidence/convergence.md).

Child [Spec 051 — Số nhà đúng nghiệp vụ Bình Hưng và thuận tay người dùng](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/051-house-numbering-parity/spec.md): đang làm từ 2026-11-25; đợt 1 trạng thái đối chiếu theo điểm, tiến độ và ký khóa theo ấp/đường (FR-025…028). [Plan](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/051-house-numbering-parity/plan.md) | [Tasks](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/051-house-numbering-parity/tasks.md).

Child [Spec 055 — Nút xóa dự án, tổ chức, đối tượng](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/055-delete-controls/spec.md) (R002 + R006): 2026-11-25; xóa mềm dự án/tổ chức có gõ tên, xóa một đối tượng và xóa hàng loạt trong một lớp. [Plan](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/055-delete-controls/plan.md) | [Tasks](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/055-delete-controls/tasks.md).

Child [Spec 021 — AI Copilot / MCP](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/021-ai-copilot/spec.md): isolated MCP adapter, live bridge and remote OAuth candidate, 27 automated tests plus Partner SDK/first-party browser acceptance (R002, R003, R004, R014); real Keycloak/Claude OAuth exchange, merged frontend integration, real-project verification and production release remain open. [Plan](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/021-ai-copilot/plan.md) | [Tasks](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/021-ai-copilot/tasks.md).

### R015

- **R015-WEB — Product website, Download Center & developer documentation**: [SPEC 078](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/078-product-website-docs-redesign/spec.md). Proposed; dependencies SPEC 064, 072/077, 073–076 and existing release policy. Product-first public communication, verified release metadata and bilingual documentation; no engine or release acceptance claim.


Production & Commercial Readiness.

### R031

**Engine-first architecture migration** — in progress (specification / partial baseline inventory). Supports unified v1.0 (R030), depends on R002/R003/R004/R006/R008/R012/R014, R022 and R027/R029. Reuse proven engines through existing contracts; freeze net-new scope, preserve tenant/revision/CRS and data, replace only after measured parity, security/license review and rollback. No deployment or certification implied. [Spec](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/031-engine-first/spec.md) · [Plan](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/031-engine-first/plan.md) · [Tasks](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/031-engine-first/tasks.md) · [Research](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/031-engine-first/research.md).
Cross-cutting [Spec 031 — Product inventory & audit](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/031-product-inventory-audit/spec.md): static baseline and remediation backlog for Spec 030 unified v1.0; [audit evidence](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/031-product-inventory-audit/AUDIT.md). Runtime acceptance remains open; prioritize repository/release consolidation before new features.


Cross-cutting [Spec 032 — Repository and release consolidation](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/032-release-consolidation/spec.md): isolated unified candidate, ref inventory and artifact integrity; [findings](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/032-release-consolidation/AUDIT.md). Live promotion and full runtime certification remain gated.


Cross-cutting [Spec 033 — Core architecture standardization](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/033-core-standardization/spec.md): enforce domain/adapter and package/app boundaries; isolate legacy workbench bridge, generic module discovery and shared spatial math. [Evidence](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/033-core-standardization/AUDIT.md); real parity acceptance remains open.


Cross-cutting [Spec 034 — Spatial data and CRS standardization](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/034-spatial-data-standardization/spec.md): unify CRS registry ownership and enforce coherent native QGIS snapshots; [evidence and limits](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/034-spatial-data-standardization/AUDIT.md). Full geodetic and native runtime acceptance remains open.


Cross-cutting [Spec 035 — Unified API and SDK](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/035-unified-api-sdk/spec.md): single API transport base, managed QGIS URL fix, shared scoped paths and normalized error parsing; [evidence](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/035-unified-api-sdk/AUDIT.md). Full contract coverage and live acceptance remain open.


Cross-cutting [Spec 036 — Identity and access control](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/036-identity-access-control/spec.md): managed-session ownership, management authority, epoch checks and scoped delta fail-closed behavior; [evidence and limitations](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/036-identity-access-control/AUDIT.md). Full cross-client security acceptance remains open.


Cross-cutting [Spec 037 — Unified GIS/CAD/3D workspace](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/037-unified-spatial-workspace/spec.md): independent authorized mode entry, adapter lifecycle isolation and browser regression; [evidence](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/037-unified-spatial-workspace/AUDIT.md). Real CAD/3D acceptance remains open.


Cross-cutting [Spec 038 — Design system and workspace UX](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/038-design-system-ux/spec.md): compact/full tool dock, discoverable ribbon search, consistent command feedback and keyboard/mode isolation; [evidence](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/038-design-system-ux/AUDIT.md). Wider design-system and user acceptance remain open.


Cross-cutting [Spec 039 — Unified Plugin Framework](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/039-unified-plugin-framework/spec.md): exact official manifest/runtime pinning, activation validation and Core fallback; [evidence and rollout limits](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/039-unified-plugin-framework/AUDIT.md). Existing tenant manifest compatibility requires reviewed pre-deploy audit.


Cross-cutting [Spec 040 — Connector & Realtime](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/040-connector-realtime/spec.md): [scope, evidence and open gates](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/040-connector-realtime/AUDIT.md). No automatic live promotion.


Cross-cutting [Spec 041 — AI & MCP](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/041-ai-mcp/spec.md): [scope, evidence and open gates](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/041-ai-mcp/AUDIT.md). No automatic live promotion.


Cross-cutting [Spec 042 — Quality Gate](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/042-quality-gate/spec.md): [scope, evidence and open gates](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/042-quality-gate/AUDIT.md). No automatic live promotion.


Cross-cutting [Spec 043 — Performance](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/043-performance/spec.md): [scope, evidence and open gates](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/043-performance/AUDIT.md). No automatic live promotion.


Cross-cutting [Spec 044 — Security](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/044-security/spec.md): [scope, evidence and open gates](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/044-security/AUDIT.md). No automatic live promotion.


Cross-cutting [Spec 045 — Release & Deployment](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/045-release-deployment/spec.md): [scope, evidence and open gates](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/045-release-deployment/AUDIT.md). No automatic live promotion.


Cross-cutting [Spec 046 — Documentation & Governance](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/046-docs-governance/spec.md): [scope, evidence and open gates](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/046-docs-governance/AUDIT.md). No automatic live promotion.


Cross-cutting [Spec 047 — Stable Acceptance](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/047-stable-acceptance/spec.md): [scope, evidence and open gates](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/047-stable-acceptance/AUDIT.md). No automatic live promotion.

Cross-cutting [Spec 064 — Rust-native platform migration](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/064-rust-platform/spec.md): proposed R031 child; preserve reference behavior, data and contracts, stage Rust core and API, tiles and incremental sync, benchmark and require security/rollback gates. [Plan](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/064-rust-platform/plan.md) · [Tasks](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/064-rust-platform/tasks.md) · [ADR-015 (Proposed)](docs/adr/ADR-015-rust-platform.md). Specification only; no implementation or production promotion implied.

Spec 064 engine decomposition: [18 engine scopes](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/064-rust-platform/engine-scope.md), [90 child tasks](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/064-rust-platform/engine-tasks.md), [pinned static inventory](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/064-rust-platform/contracts/static-inventory.json); runtime inventory and parity remain blocking gates.


## 066 — Core architecture, cleanup and performance
Cross-cutting v1.0 / R001 and R015, preserves R002–R014 contracts. Prerequisites: verified 062, 064 parity and ADR decision, coordination with 065 UX. Status: implementation in progress, slice 01 measured and locally verified, not release certification. [Evidence](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/066-core-performance-cleanup/evidence/implementation-01.md) · [Spec](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/066-core-performance-cleanup/spec.md) · [Plan](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/066-core-performance-cleanup/plan.md) · [Tasks](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/066-core-performance-cleanup/tasks.md).

- **R004/R006/R012 — Native rendering and interaction**: [SPEC 069](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/069-native-rendering-engine/spec.md). Candidate; dependencies SPEC 065/066 and GPU labels. [Acceptance checklist](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/069-native-rendering-engine/tasks.md).

- **R004/R006/R007/R009/R011 — Professional layer and label workspace**: [SPEC 070](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/070-professional-layer-workspace/spec.md) · [Plan](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/070-professional-layer-workspace/plan.md) · [Tasks](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/070-professional-layer-workspace/tasks.md). In progress; dev-only candidate; depends on 056/065/069.

- **R011 — Dynamic Plugin Platform & Industry Workspace**: [SPEC 071](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/071-dynamic-plugin-workspace/spec.md), dev candidate.

- **Unified UI Framework & Design System**: [SPEC 072](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/072-unified-ui-framework/spec.md), dev candidate.
## 070 — Unified Geospatial Search, Places & Navigation

Child slice of R004/R007/R010 (R005/R008 for derived GIS outputs): OSM-backed place search, reverse geocoding and routing, integrated with the existing locator. Depends on configured provider infrastructure and authorization contracts. Stage: implementation candidate; no production qualification. [Spec](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/070-geospatial-search-navigation/spec.md) · [Plan](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/070-geospatial-search-navigation/plan.md) · [Tasks](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/070-geospatial-search-navigation/tasks.md).

- **R004/R014/R015 — OpenVietGIS Studio Desktop & UAV Photogrammetry**: [SPEC 081](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/081-professional-desktop-workbench/spec.md). In progress; integrates 074/075/076/077/080, no release qualification. Desktop/Web interaction follows the shared Workbench, field collection follows the mobile survey workflow, and photogrammetry acceptance uses [the Metashape Professional comparison in SPEC 083](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/083-shared-platform/plan.md#đo-ảnh-và-nghiệm-thu-theo-metashape-professional). [SPEC 100](specs/100-photo-georef-integration/spec.md) (R008/R009) connects the SPEC 096 "Tối ưu camera" result to the processing report (slice 1, in review) and to dense products (slice 2); it depends on SPEC 096, 097 and 099.

### R014 extension — Universal Plugin Ecosystem (SPEC 075)

[Spec](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/075-universal-plugin-ecosystem/spec.md) · [Catalog](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/075-universal-plugin-ecosystem/plugin-catalog.md) · [Tasks](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/075-universal-plugin-ecosystem/tasks.md). Planned/draft: 150 plugin packages, 16 waves; extends existing registry and SDK, depends on R002–R014 and relevant 073/074 interfaces; commercial release gated by R015. No implementation or acceptance claim.

### R004 / R014 — Universal Workbench extension
[SPEC 080](https://github.com/nguyentrieu210/OpenVietGis/blob/e58dc615d81dc967cc2416e16531cc0b98fd5ddb/specs/080-universal-dockview-workbench/spec.md) extends SPEC 077 shared UI and SPEC 075 module contributions, with R006/R007/R008/R009/R012/R013/R015 compatibility. Stage: implementation in progress; no release or qualification asserted.
