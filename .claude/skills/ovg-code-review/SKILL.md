---
name: ovg-code-review
description: "Review OpenVietGIS changes against repository standards and accepted specs before PR or merge."
---

# OpenVietGIS two-axis code review

Read root AGENTS.md, CLAUDE.md and relevant active SPEC 084/085 before review. This is an analysis skill; it does not grant merge/deploy permission.

1. Pin the exact HEAD and merge-base against the intended target; inspect status and obtain the full changed-file list. Do not treat uncommitted files in another worktree as part of the PR.
2. Standards axis: inspect module ownership, lint/static analysis, style, tests, dependency direction, duplicate implementations, error handling, performance, accessibility, security, data protection and quality gates.
3. Spec axis: compare each changed behavior to the original requested requirement and accepted SPEC, including host-specific consumers, positive/negative paths and evidence. Only SPEC 084 and 085 are active; historical specs are archived.
4. For Rust paths inspect ownership, unsafe blocks, concurrency, portable core versus HTTP/IPC. For React compare Web/Desktop workbench and canonical tokens. For Flutter inspect native/offline parity. For GIS verify CRS, data identity, topology and ACL boundaries.
5. Label each finding by severity, exact path and line (or symbol), reproduction or evidence, affected hosts and smallest safe fix. Distinguish definite bug from potential risk.
6. Run focused verification commands when the environment allows it, preserve output and exit code; skipped checks do not equal passing checks. Review independent axes before aggregating.
7. In an **implementation assignment**, return each safe in-scope finding to the implementing agent/coordinator for **immediate repair**, rerun relevant checks, and repeat the **entire** SPEC-versus-code comparison until resolved or specifically blocked; never stop after listing errors and claim completion. In a **read-only review**, report findings without editing, since this skill alone grants no write authority. Report critical/high findings first, then remaining risks and unverified tests. Never approve a spec mismatch merely because a build passes.
8. Invoke `ovg-spec-convergence` for mandatory pre-implementation traceability and final convergence, even when the specialized skill cannot be discovered. Reopen the **full original user request** and all applicable original SPECs, not only the delta.

Do not create tasks.md, plan.md, checklists, workflow files or a new SPEC unless specifically requested. Never bypass branch protection, security gates or scope checks.
