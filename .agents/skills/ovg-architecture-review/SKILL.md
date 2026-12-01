---
name: ovg-architecture-review
description: Mandatory pre-implementation and pre-merge architecture review for OpenVietGIS. Use before creating, modifying, replacing or migrating any feature, UI component, Workbench panel, API, native adapter, data model or engine; identify duplicate implementations, incompatible contracts and cross-platform conflicts and alert the owner immediately.
---

# OpenVietGIS architecture conflict review

Read the root `AGENTS.md` first. Its mandatory architecture and CI/release rules govern this skill. Review is read-only; it never authorizes editing, merging or deploying independently.

## Review procedure

1. Establish the actual Git branch, HEAD, dirty files, available main reference, and relevant parallel changes. Refresh remote information when available without modifying another worktree; state when the remote or another branch could not be inspected.
2. Read the Constitution, CLAUDE.md, product/roadmap, relevant accepted ADRs and specs, and the approved product architecture. Do not assume that a newly numbered spec exists or has been approved.
3. Search before creating: use tracked-file searches (git grep, rg, or equivalent), inspect imports, route/command/panel IDs, existing tests, package ownership, API/IPC contracts, database migrations and matching Web/Desktop functionality. Identify actual paths and symbols rather than relying on naming similarity alone.
4. Map the feature to one canonical owner: shared React UI, shared contract, shared Rust Core, Web HTTP adapter, Desktop Tauri/native adapter, or Flutter-specific renderer. Prefer extending or extracting the existing implementation. Do not duplicate the workbench or reimplement existing GIS/CAD/3D algorithms.
5. Check the proposed change for:
   - Duplicate implementation, component, command, route, panel, store, cache, token or CSS rule.
   - Contract/schema/data-ID collisions, incompatible versions, unsafe migrations, circular dependencies, inconsistent ownership.
   - Cross-host capability parity, user permissions, tenant isolation, file access, offline and sync behavior, error/empty/loading states, and performance.
   - Regression or overlap with accepted specs, main, another agent's work, or the experimental branch.
6. When a conflict is found, send the owner a visible warning immediately, before editing affected files. Include severity, exact evidence, affected functionality/hosts, consequence, recommended resolution and whether work can continue. Do not wait for final reporting.
7. Select the outcome: REUSE, EXTEND, EXTRACT SHARED, NEW (with evidence no suitable owner exists), or BLOCKED. A routine reversible overlap may be repaired within scope after warning. Stop affected work for architecture-changing, destructive, security/data-integrity or breaking-contract decisions requiring owner approval. Continue unrelated safe work.
8. After implementation, repeat the overlap/contract checks on the changed files; run focused tests across affected hosts. Report unverified claims and remaining conflicts. Respect existing release gates and never call this review alone production qualification.

## Required concise pre-edit result

- Feature and intended scope:
- Existing implementation / exact paths:
- Canonical owner and reuse decision:
- Affected contracts, hosts and parallel changes:
- Conflicts: none found within inspected scope, or evidence-backed findings:
- Decision: REUSE / EXTEND / EXTRACT SHARED / NEW / BLOCKED
- Intended verification:

## Immediate conflict warning format

**CANH BAO XUNG DOT — [CRITICAL / HIGH / MEDIUM / LOW]**
- Evidence: path, symbol, contract and governing spec.
- Impact: feature, host, data, security or maintenance.
- Proposed resolution: reuse, reconcile, extract shared, or escalate.
- Work status: affected work blocked / safe work continues.

This skill supplements, not replaces, Spec Kit analyze/converge and focused regression tests. It may be invoked explicitly as `$ovg-architecture-review` in a compatible Codex session; if discovery is unavailable, follow this file directly as required by AGENTS.md.
