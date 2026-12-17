# Tasks: SPEC 101 — phần còn thiếu sau rà soát 2026-12-17

**Input**: `specs/101-desktop-reproject-layer/spec.md` tại main a1466a6b. Lập theo yêu cầu trực tiếp của chủ dự án ngày 2026-12-17 (lập tasks.md cho phần thiếu rồi giao agent làm). Tài liệu này không thay spec và không phải bằng chứng nghiệm thu.

**Định dạng**: `- [ ] Txxx [P?] <FR/SC> <mô tả> <đường dẫn chính xác> | check: <phép kiểm>`. [P] chạy song song được. [CHẶN] là việc chờ chủ dự án.

**Nơi chạy**: build và test trên i7 (`nice -n 10`, kiểm `uptime` và `df -h /` trước) hoặc GitHub Actions. `ovg-local-storage`, `ovg-mobile-engine` và `ovg-mobile-ffi` là workspace riêng (`--manifest-path`), không cần build workspace OVG.

## Kết quả rà lại so với main a1466a6b

Có và có test xanh (`spec073-wave1.yml` chạy bằng workflow_dispatch trên main, run 49999575078, 2026-12-17):
- FR-001, FR-002, SC-002: `crs::native_catalog_tests::reproject_matches_postgis_reference_points_within_one_centimetre` và `layer_crs_geometry_uses_the_national_route_and_keeps_untouched_vertices` trong `crates/ovg-mobile-engine/src/crs.rs`.
- FR-005, FR-012, SC-009 (ý 1 và 3): `created_store_records_its_crs_and_older_builds_refuse_it`; bước "SPEC 101 SC-009 previous release refuses a VN-2000 layer file" chạy `tests/pre101/sc009.rs` trên bản 53b6f421.
- FR-007, SC-006: `map_edits_keep_untouched_vertices_and_undo_exactly`, `split_and_merge_on_a_projected_layer_keep_stored_vertices`.
- SC-010 ở mức thư viện: `feature_layer_export_keeps_the_layer_crs` kiểm `gpkg_spatial_ref_sys` EPSG:5897 và WKB trùng bản lưu.

Giữ (có thật):
- CI: `spec073-wave1.yml` chỉ chạy khi push nhánh `073-native-mobile-platform` (đã không còn) hoặc khi gọi tay, nên PR sửa các crate trên không chạy lại những ca vừa kể. `ovg-mobile-engine` còn chạy trong `spec089-vector-analysis.yml`, `ovg-local-storage` thì không. `ovg-mobile-ffi` có `local_workspace_opens_wgs84_stores_only` (FR-013) nhưng không workflow nào chạy, và crate chưa có `Cargo.lock` cho bước `cargo tree --locked`. → T001.
- FR-003, FR-004, FR-009, SC-003, SC-004, SC-008: lệnh Reproject (`f4b07bde^:apps/desktop/src-tauri/src/host.rs:341`), ca `reproject_publishes_a_vn2000_layer_or_nothing` (:1094) và `spec101_reproject_benchmark` (:1276) đã bị xóa cùng host Desktop ở #248. → T003, T004 sau T002.
- FR-008, SC-007: `to_crs` của host (`f4b07bde^:apps/desktop/src-tauri/src/processing/local_processing.rs:204`) đã xóa; `ovg_mobile_engine::processing::run` từ chối đầu vào khác CRS chạy, chưa có ca SC-007. → T005 sau T002.
- FR-006, FR-010 (giao diện), FR-011, FR-014, SC-001, SC-005, SC-009 (ý 2): sổ đăng ký 31/31, panel xử lý, hiển thị bản đồ, giao diện xuất, sao lưu, khôi phục, snapshot (`project_backup.rs`, `snapshot_restore.rs`, `platform/unified.rs`) đều là mã host và giao diện đã xóa. Không còn host: không thành viên workspace OVG hay mã Framework nào phụ thuộc `ovg-local-storage`, `ovg-project-store`, `ovg-mobile-ffi`; `apps/desktop/src-tauri` của Framework chỉ có lệnh `ovf_desktop_info`; hướng cục bộ của Framework là WASM/OPFS (`tools/project-store`, SPEC 113/114), không có CRS lưu theo lớp. → T002.

Bỏ hoặc sửa lại:
- SC-011 phần Flutter: ứng dụng Flutter đã gỡ ở #248, không còn test Flutter để chạy; host Mobile nằm trong cùng quyết định ở T002 (SPEC 085 B§03, B§04). Phần FFI Rust giữ ở T001.
- "Reproject của Framework là job Web": đúng, và spec loại job Web khỏi phạm vi. Tách CRS lưu, dự án và hiển thị trên Workbench web thuộc OpenViet-Framework SPEC 029 FR-060 (T062, T135), không lập task ở đây.
- Dòng trạng thái của spec và dòng 101 trong `specs/README.md` ghi "Integrated", lỗi thời từ #248: đã sửa trong cùng commit với tệp này.

## Phase 1: Giữ bằng chứng đang có

- [x] T001 [P] FR-005 FR-012 FR-013 SC-002 SC-006 SC-009 SC-010 SC-011 Cho spec073-wave1.yml chạy trên pull_request và push main khi đổi crates/ovg-spatial, ovg-mobile-engine, ovg-local-storage, ovg-mobile-ffi, ovg-project-store hoặc chính workflow (bỏ nhánh 073 đã mất); thêm ovg-mobile-ffi vào ma trận (cargo test cùng graph guard) và commit Cargo.lock của nó tạo bằng cargo generate-lockfile. Nếu ovg-mobile-ffi không biên dịch thì ghi lỗi và lập task riêng, không sửa ở đây `.github/workflows/spec073-wave1.yml` `crates/ovg-mobile-ffi/Cargo.lock` | check: spec073-wave1.yml xanh trên PR của task với ba job; log có local_workspace_opens_wgs84_stores_only, feature_layer_export_keeps_the_layer_crs, reproject_matches_postgis_reference_points_within_one_centimetre và bước SC-009 (đã xanh trừ ca FFI: PR #255, run 50011680157 có ba job, các ca còn lại và bước SC-009; ovg-mobile-ffi không biên dịch nên ca local_workspace_opens_wgs84_stores_only chuyển sang T006 như task yêu cầu)
- [ ] T006 FR-013 SC-011 [CHẶN: T002] Lập từ T001: ovg-mobile-ffi không biên dịch ngoài Flutter, `cargo test` báo E0583 "file not found for module frb_generated" (spec073-wave1 run 50009702184, PR #255) vì `mod frb_generated` chỉ được flutter_rust_bridge_codegen 2.11.1 sinh cùng dự án Flutter đã gỡ ở #248. Từ T001 job ovg-mobile-ffi chỉ chạy graph guard. Sau T002: hoặc sinh và commit frb_generated.rs ứng với host đã chọn, hoặc gỡ crate cùng FR-013; rồi bật lại cargo test cho ovg-mobile-ffi `crates/ovg-mobile-ffi/src/lib.rs` `.github/workflows/spec073-wave1.yml` | check: job native (ovg-mobile-ffi) của spec073-wave1.yml chạy cargo test xanh, log có local_workspace_opens_wgs84_stores_only

## Phase 2: Quyết định host

- [ ] T002 FR-004 FR-006 FR-008 FR-010 FR-011 FR-014 SC-001 SC-005 SC-011 [CHẶN: quyết định của chủ dự án] Chọn host cho dự án GIS Desktop sau #248, cùng quyết định host Standalone/Native của SPEC 085 B§03, B§04: (a) Tauri của OpenViet-Framework liên kết ovg-local-storage và ovg-mobile-engine qua IPC, giữ ADR-016 và toàn bộ SPEC 101; hoặc (b) nhận runtime WASM/OPFS của Framework (SPEC 113, 114) làm Desktop, chuyển SPEC 101 sang Superseded, CRS theo lớp trên Workbench đi theo Framework SPEC 029 FR-060, và quyết giữ hay gỡ các crate không còn caller (ovg-local-storage, ovg-project-store, ovg-mobile-ffi). Ghi quyết định vào spec.md. Với (a): làm T003–T005 rồi lập task gắn host cho FR-014/SC-001 (sổ đăng ký 31/31, panel Reproject với REPROJECT_CRSS cộng 32648/32649 và tên tỉnh), FR-006/SC-005 (hiển thị lớp khác 4326), FR-010 (xuất mặc định CRS lớp), FR-011/SC-009 ý 2 (sao lưu, khôi phục, snapshot, kiểm toàn vẹn giữ CRS; từ chối chuyển sang unified store) trong spec của host đó `specs/101-desktop-reproject-layer/spec.md` `docs/adr/ADR-016-desktop-layer-crs.md` | check: quyết định của chủ dự án ghi trong spec.md

## Phase 3: Lõi thư viện (chỉ khi T002 chọn a)

- [ ] T003 FR-003 FR-004 FR-009 SC-003 SC-004 Đưa lượt Reproject thành hàm thư viện không phụ thuộc host trong ovg-local-storage, chuyển từ host.rs:341 ở f4b07bde^: đọc trang nguồn bằng page_native hoặc processing_inputs và kiểm change marker mỗi trang; dựng store đích bằng LocalStore::create(target) trong thư mục staging, chép lược đồ thuộc tính; đổi từng đỉnh bằng crs::reproject_wkb, từ chối nêu mã lỗi và feature; lô tối đa 4096 dòng và 16 MiB; trả provenance (lớp nguồn, CRS nguồn, CRS đích, route_provenance, phạm vi, số đối tượng); nhận cancel và progress; từ chối hoặc hủy thì không để lại store. Host chỉ còn đổi tên thư mục staging. Chuyển ca reproject_publishes_a_vn2000_layer_or_nothing (host.rs:1094) thành test thư viện: cùng số lượng, kiểu và thuộc tính, ghi CRS và provenance, revision nguồn không đổi, một đỉnh ngoài vùng EPSG:6960 thì không có lớp `crates/ovg-local-storage/src/reproject.rs` `crates/ovg-local-storage/src/lib.rs` `crates/ovg-local-storage/tests/reproject.rs` | check: cargo test --manifest-path crates/ovg-local-storage/Cargo.toml --test reproject trong spec073-wave1.yml
- [ ] T004 FR-009 SC-008 Chuyển spec101_reproject_benchmark (host.rs:1276) thành ca ignore trên hàm của T003: 200 000 thửa trong 60 s, thêm tối đa 512 MiB, hủy giữa chừng không để lại store; đo ô viewport của cùng lớp VN-2000 so với 4326 bằng đường đọc viewport mà ca cũ dùng (tối đa 1,5 lần). Thêm job windows-latest chạy bằng workflow_dispatch, đưa số đo vào artifact `crates/ovg-local-storage/tests/reproject.rs` `.github/workflows/spec073-wave1.yml` | check: job Windows của spec073-wave1.yml xanh, artifact có thời gian, bộ nhớ và tỉ lệ ô
- [ ] T005 [P] FR-008 SC-007 Chuyển to_crs (local_processing.rs:204 ở f4b07bde^) vào ovg_mobile_engine::processing để overlay khác CRS được đổi sang CRS của đầu vào chính trước khi chạy; thêm ca buffer (khoảng cách mét), clip và spatial join với lớp chính VN-2000 và overlay 4326, kết quả mang EPSG của lớp chính `crates/ovg-mobile-engine/src/processing.rs` `crates/ovg-mobile-engine/tests/spec101_overlay_crs.rs` | check: cargo test --manifest-path crates/ovg-mobile-engine/Cargo.toml --test spec101_overlay_crs trong spec073-wave1.yml và spec089-vector-analysis.yml

## Phụ thuộc

- T001 làm ngay, không phụ thuộc gì. Phần FR-013 của T001 (ca local_workspace_opens_wgs84_stores_only) chuyển sang T006, chờ T002.
- T002 chờ chủ dự án, cùng quyết định với SPEC 085 B§03, B§04. T003–T005 chỉ làm khi T002 chọn (a); T004 sau T003.
- Task gắn host (FR-006, FR-010 giao diện, FR-011, FR-014, SC-001, SC-005, SC-009 ý 2) chưa lập vì chưa biết host và đường dẫn; lập trong spec của host sau T002.
