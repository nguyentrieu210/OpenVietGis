# Tasks: SPEC 085 — phần còn thiếu sau rà soát 2026-12-17

**Input**: `specs/085-native-identity-kanidm/spec.md` tại main a1466a6b. Lập theo yêu cầu trực tiếp của chủ dự án ngày 2026-12-17 (lập tasks.md cho phần thiếu rồi giao agent làm). Tài liệu này không thay spec và không phải bằng chứng nghiệm thu.

**Mã yêu cầu**: SPEC 085 không đánh số FR/SC. Mỗi task trỏ tới mục của spec: A§1 là Part A mục 1, B§06B là Part B mục 06B, C4 là Part C mục C4.

**Định dạng**: `- [ ] Txxx [P?] <mục spec> <mô tả> <đường dẫn chính xác> | check: <phép kiểm>`. [P] chạy song song được. Tệp thuộc Framework ghi `OpenViet-Framework:<đường dẫn>`.

**Nơi chạy**: build và test trên i7 (`nice -n 10`, kiểm `uptime` và `df -h /` trước, không build workspace khi còn dưới 6G) hoặc GitHub Actions. Bộ PostGIS chỉ chạy trên cơ sở dữ liệu dùng một lần.

## Kết quả rà lại so với main a1466a6b

Giữ (có thật):
- A§1: `identity::authenticate_session` chỉ kiểm thu hồi, hết hạn và trạng thái người dùng, không kiểm issuer của phiên trình duyệt có còn trong `OPENVIETGIS_OIDC_PROVIDERS` (phiên native thì có, qua `mobile_identity` `trusting`). → T003.
- A§2, A§3: chưa có máy HTTPS thật, Google/Microsoft, passkey, MFA, đổi mật khẩu, số đếm dry-run thật hay diễn tập rollback trên máy thật (tài liệu identity-migration ghi "Not verified"). Phần làm được trên Rauthy thật dùng một lần → T004; phần cần chủ dự án → T009.
- B§03, B§04, B§05A: host Desktop/Mobile native đã gỡ ở PR #248; Framework `apps/desktop/src-tauri` chỉ có lệnh `ovf_desktop_info`, còn hướng cục bộ của Framework là WASM/OPFS (Framework SPEC 090–114). Đây là xung đột kiến trúc cần chủ dự án quyết. → T010.
- B§06, B§06A: hồ sơ rebase chỉ có khi build với `spec085-rebase-candidate`; spec yêu cầu thương lượng và nghiệm thu trước khi bật. → T005, T007 và Framework 031 T001.
- B§06B, B§07, B§06 (khóa, hiện diện), A§1 (đăng xuất mọi thiết bị, giới hạn nhà cung cấp): API có, Framework chưa có consumer nào (không gọi `editing/branches`, `access/regions`, `edit-locks`, `collaboration/presence`, `auth/logout-all`, `auth/providers`). Theo B§09A, luồng chỉ hoàn tất khi consumer thật đạt. → `OpenViet-Framework:specs/031-gis-collaboration/tasks.md` T001–T005.
- B§10: chưa có ca thu hồi quyền giữa lúc duyệt và lúc gộp nhánh, chưa có ca hai người cùng tạo một mã đối tượng; bộ 20 client `spec064_collaboration` có nhưng không workflow nào chạy; chưa có hồ sơ 100 và 1.000. → T005, T006, T011.
- Bộ PostGIS `spec085_regions`, `spec085_edit_acl_leases`, `spec085_project_publish` đã viết nhưng chưa từng chạy (project_publish tự ghi "UNVERIFIED: written, never run"). → T001, T002.

Bỏ hoặc sửa lại:
- "Hầu hết bộ PostGIS chỉ chạy qua `ovg-ops spec085-postgis-tests`, chưa biên dịch": sai một phần. `ovg-ops` được biên dịch trong CI (rauthy-migration-trial.yml gọi `cargo run -p ovg-ops`). identity_migration, logout_all, attribute_rebase, features_branches, rebase_http, migration_runner, rls_inventory, native_identity_schema chạy trong rauthy-migration-trial.yml; house_numbering_integration chạy trong targeted-development.yml. Chỉ còn ba bộ ở trên.
- "C2/C3/C5 không có số đo": sai một phần. native-performance.yml đo bộ mã hóa viewport JSON và Arrow, chạy test MLT. Trạng thái opt-in là đúng yêu cầu C4 cho tới khi nghiệm thu, tự nó không phải lỗ hổng. Còn thiếu: so MLT với MVT (C2) → T008; DataFusion, wgpu/Vello, Wasmtime, CubeCL mất caller duy nhất (Desktop OVG, gỡ ở #248) → T010.
- "Chưa so email ở lần đăng nhập đầu qua liên kết đã di trú": bỏ. SPEC 085 không yêu cầu; A§2 đòi chống trùng, dry-run, số đếm và đăng nhập lại, đã có qua plan, digest và apply. Đây chỉ là gợi ý review.
- Dòng trạng thái của spec ("implementation and production cutover NOT VERIFIED") vẫn đúng, không sửa.

## Phase 1: Chạy các bộ PostGIS đã viết

- [x] T001 B§06 B§07 B§07A B§10 Cho spec085_regions và spec085_edit_acl_leases tự tạo dữ liệu bằng tests/common (thêm tenant thứ hai có quản trị, thành viên thường có quyền biên tập dự án, nguồn Polygon EPSG:4326 chỉ có trường nm và lớp của nó), bỏ biến fixture thủ công, chạy hai bộ trong rauthy-migration-trial.yml (edit_acl_leases với --test-threads=1) và thêm đường dẫn vào bộ lọc paths; sửa mã nguồn nếu ca nào đỏ `crates/ovg-storage/tests/common/mod.rs` `crates/ovg-storage/tests/spec085_regions.rs` `crates/ovg-storage/tests/spec085_edit_acl_leases.rs` `.github/workflows/rauthy-migration-trial.yml` | check: rauthy-migration-trial.yml xanh, log có 8 ca regions và 10 ca edit_acl_leases passed
- [x] T002 B§04A B§10 Cho spec085_project_publish tự tạo hai chủ tổ chức khác nhau bằng tests/common, chạy nửa round-trip trên cơ sở scratch rỗng (vòng createdb sẵn có trong workflow) và nửa hiển thị trên cơ sở đã migrate; bỏ dòng "UNVERIFIED". Khi T001 và T002 xanh, xóa runner chưa từng chạy spec085-postgis-tests và mục tài liệu của nó để chỉ còn một đường chạy `crates/ovg-storage/tests/common/mod.rs` `crates/ovg-storage/tests/spec085_project_publish.rs` `.github/workflows/rauthy-migration-trial.yml` `tools/ovg-ops/src/postgis_tests.rs` `tools/ovg-ops/src/main.rs` `docs/integration/spec085-rust-migration-tools.md` | check: rauthy-migration-trial.yml xanh với 12 ca project_publish passed; cargo build -p ovg-ops

## Phase 2: Danh tính (Part A)

- [ ] T003 [P] A§1 A§3 Ghim phiên trình duyệt vào issuer đang cấu hình: authenticate_session nhận danh sách issuer của OPENVIETGIS_OIDC_PROVIDERS (cùng cách mobile_identity trusting) và trả 401 cho phiên có identity_links.issuer ngoài danh sách, đóng kín khi không xác định được. Cập nhật mọi nơi gọi và mọi fixture tự tạo phiên rồi gọi API (bench, HTTP test, fixture Framework) để cấu hình issuer của chúng. Thêm ca: bỏ issuer nguồn khỏi cấu hình thì phiên cũ nhận 401 ngay, phiên issuer đích vẫn chạy. Sửa mục Limitations và bước 5 trong tài liệu `crates/ovg-storage/src/identity.rs` `apps/api-rust/src/identity.rs` `crates/ovg-storage/tests/spec085_identity_migration.rs` `crates/ovg-storage/tests/spec085_logout_all.rs` `crates/ovg-storage/tests/mobile_identity_postgres.rs` `apps/api-rust/tests/spec085_rebase_http.rs` `apps/api-rust/tests/spec102_cad_reference_http.rs` `tools/ovg-ops/src/bench_runner.rs` `tools/ovg-ops/src/bench_runner/spec064_collaboration.rs` `docs/integration/spec085-identity-migration.md` `OpenViet-Framework:scripts/fixture-local-first-114-postgis.mjs` | check: cargo test -p ovg-storage --test spec085_identity_migration --test spec085_logout_all -- --ignored --test-threads=1 trong rauthy-migration-trial.yml; cargo test -p openvietgis-api-rust --lib
- [ ] T004 [P] A§3 Mở rộng buổi diễn tập trên Rauthy thật (HTTPS localhost, CA riêng) bằng trang của chính Rauthy: sai mật khẩu bị từ chối; đăng ký passkey và đăng nhập có MFA bằng virtual authenticator của Chromium (CDP); đổi mật khẩu rồi đăng nhập lại; phiên hết hạn phải đăng nhập lại; logout-all kết thúc cả hai phiên trình duyệt của cùng người. Ghi từng ca vào artifact và bảng bằng chứng `tests/identity/rauthy-trial.mjs` `infra/dev/rauthy/config.toml` `docs/integration/spec085-identity-migration.md` | check: rauthy-migration-trial.yml bước "Migrate legacy accounts to a real Rauthy" xanh, artifact liệt kê đủ năm ca

## Phase 3: Cộng tác (Part B)

- [x] T005 B§06A B§06B B§10 Thêm hai ca còn thiếu và sửa mã nếu đỏ: (a) nhánh đã được duyệt, sau đó thu hồi quyền của người gộp hoặc người duyệt, gộp phải bị từ chối và đích không đổi; (b) hai biên tập viên cùng tạo một mã đối tượng từ cùng base, ở chế độ strict và hồ sơ features: đúng một commit, bên kia nhận mã xung đột rõ, không có bản trùng `crates/ovg-storage/tests/spec085_features_branches.rs` `apps/api-rust/tests/spec085_rebase_http.rs` `crates/ovg-storage/src/editing/branches.rs` `crates/ovg-storage/src/editing/rebase.rs` `crates/ovg-storage/src/editing/mod.rs` | check: spec085_features_branches và spec085_rebase_http trong rauthy-migration-trial.yml xanh
- [ ] T006 [P] B§10 Cho spec064_collaboration nhận số client 20 hoặc 100 qua biến môi trường (mặc định 20 theo SPEC 064) và chạy hồ sơ 100 bằng workflow_dispatch của native-performance.yml trên PostGIS dùng một lần; công bố p50/p95/p99, tỉ lệ lỗi, CPU/RSS và khẳng định không mất, không nhân đôi sửa đã acknowledged `tools/ovg-ops/src/bench_runner/spec064_collaboration.rs` `.github/workflows/native-performance.yml` | check: cargo test -p ovg-ops spec064_collaboration_loopback -- --ignored (20 client); artifact native-performance.yml với 100 client
- [ ] T007 B§06 B§06A C4 Sau khi T005 và OpenViet-Framework 031 T001 đạt: bỏ cổng spec085-rebase-candidate để bản mặc định công bố hồ sơ rebase; client không thương lượng vẫn nhận 409 như cũ (đã có ca). Chạy spec085_rebase_http và editing::tests không cần --features; cập nhật dòng 085 trong chỉ mục spec. Quay lại bằng revert commit `apps/api-rust/Cargo.toml` `apps/api-rust/src/editing.rs` `.github/workflows/rauthy-migration-trial.yml` `specs/README.md` | check: cargo test -p openvietgis-api-rust --lib editing::tests; spec085_rebase_http -- --ignored không cờ feature trong rauthy-migration-trial.yml

## Phase 4: Nền tảng hiệu năng (Part C)

- [ ] T008 [P] C2 C4 Đo MLT so với MVT trên cùng ô của fixture native-performance: số byte, thời gian mã hóa p50/p95 và đúng nội dung (giải mã MLT ra cùng đối tượng, thuộc tính như MVT); ghi cùng artifact với số đo JSON/Arrow sẵn có. Giữ opt-in; chỉ đề xuất bật khi có consumer thật và lợi ích đo được `apps/api-rust/src/map_render.rs` `crates/ovg-native-providers/advanced/src/mlt.rs` `.github/workflows/native-performance.yml` | check: job MLT (Rust 1.100.1) của native-performance.yml xanh, artifact có bảng MLT/MVT

## Phase 5: Chờ chủ dự án

- [ ] T009 A§2 A§3 [CHẶN: cần chủ dự án] Máy thử HTTPS tách biệt với issuer Rauthy chuẩn, DNS, chứng chỉ, đăng ký Google và Microsoft (bí mật trong kho của chủ dự án), sao lưu dữ liệu và khóa Rauthy; chạy plan chỉ đọc trên bản khôi phục để có số đếm thật; diễn tập apply, retire-sessions và rollback trên máy thử; ghi SHA, máy, số đếm, biên nhận `docs/integration/spec085-identity-migration.md` | check: bảng bằng chứng có SHA, host, số đếm dry-run, biên nhận apply và rollback
- [ ] T010 B§01 B§03 B§04 B§05A C1 C3 C5 [CHẶN: quyết định kiến trúc] Chọn host Standalone/Native sau PR #248: (a) Framework Tauri liên kết crate OVG (ovg-project-store, ovg-local-storage, ovg-native-providers) qua IPC, hoặc (b) chấp nhận WASM/OPFS của Framework làm runtime Standalone cho Web/Desktop và sửa B§03/§04; chỉ định host Flutter Mobile; quyết số phận các ứng viên mất caller (DataFusion columnar, wgpu/Vello, Wasmtime, CubeCL, mobile-auth-candidate, desktop-auth-candidate): giao host hoặc gỡ theo C1/C5. Lập task cài đặt sau quyết định `specs/085-native-identity-kanidm/spec.md` | check: quyết định của chủ dự án ghi trong spec.md
- [ ] T011 B§10 [CHẶN: cần hạ tầng] Chủ dự án định nghĩa hạ tầng và điều kiện tải cho hồ sơ 1.000 người dùng đồng thời (B§10 yêu cầu định nghĩa trước khi công bố), rồi chạy với tham số của T006 `tools/ovg-ops/src/bench_runner/spec064_collaboration.rs` | check: số đo 1.000 client trên hạ tầng đã định nghĩa

## Phụ thuộc

- T001 trước T002 (T002 xóa runner khi cả ba bộ đã chạy trong CI) và trước T005.
- T007 cần T005 và `OpenViet-Framework:specs/031-gis-collaboration/tasks.md` T001.
- T003, T004, T006, T008 độc lập. T009, T010, T011 chờ chủ dự án.
- Consumer giao diện (B§09A): `OpenViet-Framework:specs/031-gis-collaboration/tasks.md` T001–T005. Framework 031 T005 dùng `auth/logout-all` và `auth/providers` đã có, không chờ T003.
