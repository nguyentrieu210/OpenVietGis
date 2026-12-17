# Tasks: SPEC 102 — phần còn thiếu sau rà soát 2026-12-17

**Input**: `specs/102-cad-gis-cross-reference/spec.md` tại main a1466a6b. Lập theo yêu cầu trực tiếp của chủ dự án ngày 2026-12-17 (lập tasks.md cho phần thiếu rồi giao agent làm). Tài liệu này không thay spec và không phải bằng chứng nghiệm thu.

**Định dạng**: `- [ ] Txxx [P?] <FR/SC> <mô tả> <đường dẫn chính xác> | check: <phép kiểm>`. Tệp thuộc Framework ghi `OpenViet-Framework:<đường dẫn>`.

**Nơi chạy**: build và test trên i7 (`nice -n 10`, kiểm `uptime` và `df -h /` trước) hoặc GitHub Actions. Bộ PostGIS chỉ chạy trên cơ sở dữ liệu dùng một lần.

## Kết quả rà lại so với main a1466a6b (Framework main f54fefb1)

Có và có test xanh:
- FR-004 phía máy chủ, FR-005, SC-002: route `POST …/cad/documents/{id}/versions/{v}/reference` (`apps/api-rust/src/cad_bridge.rs:1477`) và worker `apps/api-rust/src/cad_import/reference.rs`; `spec102_cad_reference_cli` (2 ca) xanh trong `rust-platform.yml` trên main (run 48962959836).
- SC-003: `spec102_cad_reference_http` 5 ca xanh trong `rauthy-migration-trial.yml` (run 48953049533, đầu PR #248).
- FR-008: panel `drawingRef` "Tham chiếu CAD" là panel Dockview của Workbench Framework (`packages/workbench/src/gis/projectPanels.ts:32`), không phải shell thứ hai.

Có một phần (Framework `CadReference.tsx`, `cadFrame.ts`, ca parity COLLAB-02 với API giả):
- CAD trong GIS: chọn phiên bản bất kỳ, kiểm sha256 trước khi mở và lại mỗi 45 s hoặc khi focus, gỡ khi 403; `parseFrame` kiểm thuật toán, EPSG:3857, survey_grade, tài liệu, phiên bản và tham số hữu hạn; báo khi bản vẽ chỉ ánh xạ một phần.
- GIS trong CAD: SVG vẽ đối tượng đang tải trên bản đồ qua nghịch đảo phép đặt.

Giữ (có thật):
- FR-001, FR-003, SC-001: không có hợp đồng tham chiếu kiểu hóa (kind, revision, access, capabilities, lý do từ chối). `packages/spatial-workspace/src/spatial-reference.ts` và test của nó đã xóa ở #248 (f4b07bde). `parseFrame` thiếu kiểm tỉ lệ ±20 % và lưới gốc cùng đơn vị; không có capability `measure`. → Framework 033 T001.
- FR-002: mọi 409 thành một câu "Kiểm tra phép đặt hoặc nhập các điểm khống chế.", không phân biệt missing_placement, stale và các lý do khác. → Framework 033 T002.
- Luồng 1: lớp phủ CAD trên bản đồ có `pointerEvents="none"`, không identify được; Framework không gọi route links (`cad_bridge.rs:60`). → Framework 033 T003.
- FR-006: GIS trong CAD đọc `m.mapLayers` (chỉ đối tượng đang tải, tối đa 1500), không chọn lớp, không ghim phiên bản, không có trạng thái cũ hay làm mới từng lớp. → Framework 033 T004.
- FR-007: không có nền raster dưới bản vẽ; `api.ts` của Framework đã có `rasters` và `rasterTile`. → Framework 033 T005.
- SC-004: không test node nào của Framework nhắc `cadFrame` hay `parseFrame`. → test node trong Framework 033 T001–T005.
- SC-005: `apps/frontend/cad-reference-smoke.mjs` đã xóa; COLLAB-02 chỉ phủ phiên bản, sha lệch, chọn handle trong panel và thu hồi quyền. → Framework 033 T006.
- CI: bộ lọc paths của `rauthy-migration-trial.yml` không có tệp route và worker CAD, nên PR sửa route không chạy lại SC-003. → T001.

Bỏ hoặc sửa lại:
- FR-010: host Desktop đã gỡ ở #248; Tauri của Framework chỉ có `ovf_desktop_info` và chạy cùng bundle Web với cùng API, nên không còn đường CAD native để từ chối. Mở lại khi có host native (SPEC 085 B§03, B§04; SPEC 101 T002).
- Đường dẫn trong FR-001 và SC-005 trỏ tới gói đã xóa; nơi thực hiện mới là OpenViet-Framework SPEC 033. Sửa chữ trong spec ở T002 khi có bằng chứng.
- Rủi ro "PR #215" hết hiệu lực vì shell cũ đã gỡ.
- Dòng trạng thái của spec và dòng 102 trong `specs/README.md`: đã sửa trong cùng commit với tệp này.

## Phase 1: Máy chủ

- [x] T001 [P] SC-003 Thêm apps/api-rust/src/cad_bridge.rs, apps/api-rust/src/cad_import/** và apps/api-rust/tests/spec102_cad_reference_http.rs vào paths của rauthy-migration-trial.yml để PR đổi route hoặc worker chạy lại ca HTTP `.github/workflows/rauthy-migration-trial.yml` | check: rauthy-migration-trial.yml chạy trên PR của task, log có spec102_cad_reference_http passed (đã xanh: PR #255, run 50011680092, tệp có một ca reference_route_is_read_only_scoped_and_fails_closed, 1 passed; con số 5 trong bản lập trước là nhầm)

## Phase 2: Giao diện ở OpenViet-Framework

Làm theo `OpenViet-Framework:specs/033-cad-gis-reference/tasks.md` (spec, plan và spec gate ở đó):
- T001 hợp đồng tham chiếu (FR-001, FR-003, FR-004, SC-001, SC-004); T002 lý do từ chối có kiểu (FR-002); T003 identify và liên kết trên bản đồ (Luồng 1); T004 GIS trong CAD theo lớp (FR-006); T005 nền raster (FR-007); T006 bằng chứng trình duyệt (FR-008, FR-009, SC-005).

## Phase 3: Đóng spec

- [ ] T002 FR-001 SC-005 Sau khi T001 và Framework 033 T001–T006 xanh trên cùng SHA: sửa đường dẫn trong FR-001 và SC-005 sang `OpenViet-Framework:packages/workbench/src/gis/cadFrame.ts` và `OpenViet-Framework:e2e/parity/COLLAB-02.mjs`, ghi SHA và lần chạy vào dòng trạng thái và dòng 102 của chỉ mục `specs/102-cad-gis-cross-reference/spec.md` `specs/README.md` | check: dòng trạng thái có SHA Framework, run node scripts/verify-gis.mjs và run rauthy-migration-trial.yml

## Phụ thuộc

- T001 làm ngay. Framework 033 T001 trước T002–T005; T006 sau T003–T005.
- T002 sau khi mọi task trên xanh. Framework SPEC 029 T066 (COLLAB-02) và T136 dùng chung `CadReference.tsx`, `cadFrame.ts` và ca COLLAB-02; người làm 029 cần rebase theo 033.
