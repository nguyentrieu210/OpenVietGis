# OpenVietGIS — Project Rules

<!-- claude-setup:project:begin -->
## Bộ công cụ (claude-setup)

- Ponytail mặc định `full`; dùng `/ponytail lite` khi đụng phân quyền, audit, dữ liệu cá nhân, migration CSDL, import/export hoặc dữ liệu thật.
- Context7: trước khi dùng API của thư viện/framework, tra đúng phiên bản đang khai báo trong manifest/lockfile. Với GIS ưu tiên kiểm tra tài liệu MapLibre, PostGIS, GDAL/OGR, GeoServer, FastAPI/SQLAlchemy hoặc stack thực tế được chọn.
- Modern Web Guidance: áp dụng cho frontend web/PWA; không áp máy móc cho backend, SQL hay tooling GIS.
- Graphify: đồ thị mã ở `graphify-out/` và không commit. Khi đã có mã nguồn, hỏi đồ thị trước khi lục tệp; sau thay đổi lớn chạy `graphify update .`.
- Quy trình theo yêu cầu chủ sở hữu 02/12/2026: nếu chỉ được giao viết SPEC thì tạo/sửa `spec.md` duy nhất, không sinh plan/tasks/checklist/CI. Khi được giao triển khai, vẫn phải giữ toàn bộ kiểm tra tích hợp, review và điều kiện nghiệm thu phù hợp.
- Trước khi gộp nhánh chạy `/code-review`; trước khi deploy chạy `/security-review`.
- OpenVietGIS là nền GIS dùng chung. Core không được phụ thuộc ngược vào module nghiệp vụ cụ thể như Số nhà; module được phép dùng Core.
<!-- claude-setup:project:end -->

<!-- openvietgis:roadmap:begin -->
## Product and roadmap workflow

- Before opening or planning a feature, read `docs/product.md`, `ROADMAP.md`, the Constitution,
  and the relevant Accepted ADRs. Active main-tree specs are 084 and 085; earlier specs are pinned in `archive/specs-before-084-20261202`. Choose a roadmap entry whose required contracts/prerequisites
  are ready; do not invent the next feature solely from its branch number.
- Keep roadmap IDs R001-R015 stable. Future labels 003-015 are provisional capability groups,
  not pre-created specs. Split large groups into linked child slices before implementation.
- Every new feature spec names its parent roadmap and entry ID in Input/summary; update the
  roadmap's feature link, dependencies, stage, and evidence. Historical 001/002 requirements are available only via the pinned archive, not as active main-tree planning artifacts.
- Update the roadmap first when scope/dependencies change, then reconcile affected specs/ADRs.
  Product and roadmap documents do not silently amend the Constitution or accepted feature intent.
- Mark done only with implementation, required validation, and convergence evidence. Specify/plan
  completion and task counts alone do not mean the feature or the whole product is complete.
- Start new feature branches/worktrees from the current verified `main`. Promote completed prerequisites
  to `main` after review and validation. Existing feature branches synchronize `main` at a clean
  checkpoint; never stash or overwrite another agent's active edits to force synchronization.
- After contracts are agreed, use separate branches/worktrees with isolated Spec Kit active-feature
  state for parallel implementation. Do not change another agent's active feature, dirty spec/plan,
  or shared branch state to advance an unrelated slice.
- Apply tenant isolation, explicit CRS, attributable changes, validation, recovery and performance
  requirements from the first relevant feature; do not defer their baseline to a later roadmap row.
<!-- openvietgis:roadmap:end -->

## Quy trình CI và phát hành
Tuân thủ `AGENTS.md`: code đủ phạm vi trước, kiểm thử tập trung trên Draft, nghiệm thu tích hợp đúng SHA khi sẵn sàng, dùng cache và artifact đã build, không build lại trên VPS1.
