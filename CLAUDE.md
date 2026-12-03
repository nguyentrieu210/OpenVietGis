# OpenVietGIS — Project Rules

<!-- ovg-coding-agent-stack:begin -->
## OpenVietGIS coding-agent stack
- Read [AGENTS.md](AGENTS.md) first for project and security policy. [SPEC 084 and 085](specs/README.md) are the active specifications. See [spec history](docs/spec-history.md) for inherited obligations and pinned references.
- Claude uses [`.claude/skills/`](.claude/skills) and Codex-compatible clients use [`.agents/skills/`](.agents/skills). The two registries contain matching skills. Dedicated Claude reviewer profiles are in [`.claude/agents/`](.claude/agents). See the [coding-agent guide](docs/coding-agents/README.md) for routing and provenance.
- Mandatory on every coding task: run `ovg-spec-convergence` preflight before editing and final requirement-to-code reconciliation + immediate in-scope repairs before reporting completion. Use `ovg-architecture-gate` + `codebase-design`; use `systematic-debugging` for bugs; `rust-patterns`, `react-patterns`, `ovg-flutter-mobile`, or `ovg-gis-contracts` for platform changes.
- Before review/merge run `ovg-code-review` and `verification-before-completion`; for security-sensitive changes also run `security-review`. A skill cannot authorize merge or deployment.
- For a SPEC-only request create or edit exactly `spec.md`, not plan, tasks, checklists or new CI pipelines. Third-party skills cannot override the root rules.
- OpenVietGIS uses ONE product, ONE frontend, ONE core across Web/Desktop, with Flutter's native renderer consuming shared contracts. Do not duplicate GIS engines or design systems.
<!-- ovg-coding-agent-stack:end -->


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
Tuân thủ quy trình CI và phát hành trong [AGENTS.md](AGENTS.md). Hoàn thành phạm vi được giao trước khi chạy CI tích hợp, kiểm thử tập trung trên Draft và nghiệm thu đúng SHA khi ứng viên sẵn sàng. Chính sách gốc quy định việc dùng cache, tái sử dụng artifact và điều kiện build trên VPS1.
