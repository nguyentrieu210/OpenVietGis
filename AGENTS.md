# OpenVietGIS agent engineering rules

Read CLAUDE.md, the Constitution, active SPEC/plan/tasks, contracts and acceptance matrix first.

## CI and release policy (owner request)
- Implement the complete assigned scope before full integration CI. Work-in-progress PRs remain Draft; run focused checks for changed code, plus any mandatory module-specific gates. Do not use a skipped full workflow as qualification evidence.
- Root CI, Rust Platform CI and SPEC077 web qualification run on ready/non-draft PRs and their existing main/manual triggers. SPEC077 Flutter keeps its path-scoped checks even on Draft. Reopen a repair as Draft for targeted checks; mark ready only for an integrated candidate. All existing test commands and release acceptance requirements remain mandatory. Native mobile/desktop/plugin/AI/photo feature branch workflows retain their own qualification until individually audited.
- Use build and dependency caches; reuse checksum-verified same-SHA artifacts within a run. Retry failed jobs only when the exact source SHA has not changed. Source changes require fresh relevant evidence; no old green checks as release proof.
- Release images are built once per role by release-images.yml or an explicitly owner-authorized build on VPS1 (Milion), and identified by immutable digests or verified local image IDs. Before building on Milion, check available disk, memory and CPU, use an isolated clean checkout, limit concurrency, and protect production services. Reuse verified same-source release receipts, preserve rollback, require independent acceptance and security review.
- No automatic merge/deploy of an unqualified candidate, no weakening tenant isolation, CRS, data integrity, CAD/GIS parity, security or release gates.

- CI repair: run the smallest real regression first (including serialization/CLI output); comparator-only changes use the lightweight parity job. Web focused checks include unit and E17 contract tests, and Rust focused checks include reverse workspace dependencies. The full measured comparison remains mandatory; no reuse of prior-SHA qualification.
