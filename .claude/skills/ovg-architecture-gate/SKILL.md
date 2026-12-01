---
name: ovg-architecture-gate
description: Mandatory pre-implementation and pre-merge architecture review for OpenVietGIS. Use before creating, modifying, replacing or migrating any feature, UI component, Workbench panel, API, native adapter, data model or engine; identify duplicate implementations, incompatible contracts and cross-platform conflicts and alert the owner immediately.
---

# OpenVietGIS architecture conflict review

Read the root `AGENTS.md` first. Its mandatory architecture and CI/release rules govern this skill. Review is read-only; it never authorizes editing, merging or deploying independently.

## Review procedure

1. Establish the actual Git branch, HEAD, dirty files, available main reference, and relevant parallel changes. Refresh remote information when available without modifying another worktree; state when the remote or another branch could not be inspected.
2. **Before any implementation**, reopen and read the entire original user request with approved follow-ups and the **full applicable original SPEC** plus referenced accepted contracts/inherited relevant obligations, not only a summary or latest subsection. Read the Constitution, CLAUDE.md, product/roadmap, accepted ADRs, active SPEC 084/085 as applicable, and the approved product architecture. Invoke `ovg-spec-convergence` even if skill discovery is unavailable. Do not assume that a newly numbered spec exists or has been approved.
3. Search before creating: use tracked-file searches (git grep, rg, or equivalent), inspect imports, route/command/panel IDs, existing tests, package ownership, API/IPC contracts, database migrations and matching Web/Desktop functionality. Identify actual paths and symbols rather than relying on naming similarity alone.
4. Map the feature to one canonical owner: shared React UI, shared contract, shared Rust Core, Web HTTP adapter, Desktop Tauri/native adapter, or Flutter-specific renderer. Prefer extending or extracting the existing implementation. Do not duplicate the workbench or reimplement existing GIS/CAD/3D algorithms.
5. Check the proposed change for:
   - Duplicate implementation, component, command, route, panel, store, cache, token or CSS rule.
   - Contract/schema/data-ID collisions, incompatible versions, unsafe migrations, circular dependencies, inconsistent ownership.
   - Cross-host capability parity, user permissions, tenant isolation, file access, offline and sync behavior, error/empty/loading states, and performance.
   - Regression or overlap with accepted specs, main, another agent's work, or the experimental branch.
   - For Backend/Native work, read SPEC 085 and identify the canonical Rust algorithm/worker, actual production caller, portable dependency boundary, local/remote provider and required parity evidence. Check that project storage, connectivity, execution and sync are independent; preserve identity, draft, journal, outbox, scoped authority, revisions, leases and receipt reconciliation. Do not approve silent conflict overwrites or Python retirement before caller replacement and qualification.
   - Apply SPEC 085 Revision 2: check the pinned SPEC 084 reference and real consumer contract; authoritative project/replica/branch lifecycle and stable IDs; dependency graph/ABI boundaries; host-specific offline profiles; scoped ACL on before/after and all data paths; region assignment versus authorization; atomic commit/rebase, review, tombstones, receipt/fence and recovery. Check failure modes as well as success. A preview is not authority; absence of receipt is not proof of failure; existing security limits remain until the expanded profile is qualified.
6. When a conflict is found, send the owner a visible warning immediately, before editing affected files. Include severity, exact evidence, affected functionality/hosts, consequence, recommended resolution and whether work can continue. Do not wait for final reporting.
7. Select the outcome: REUSE, EXTEND, EXTRACT SHARED, NEW (with evidence no suitable owner exists), or BLOCKED. A routine reversible overlap may be repaired within scope after warning. Stop affected work for architecture-changing, destructive, security/data-integrity or breaking-contract decisions requiring owner approval. Continue unrelated safe work.
8. After implementation, repeat the overlap/contract checks on the changed files; run focused tests across affected hosts. Report unverified claims and remaining conflicts. Respect existing release gates and never call this review alone production qualification.
9. Mandatory before every final report: reopen and read the original complete SPEC and original user requirements, including referenced requirements and approved changes. Compare the entire assigned scope with final source, affected hosts, contracts and exact-candidate evidence. The review identifies missing, partial, conflicting or unverified behavior rather than treating previous task ticks as completion.
10. Immediately report findings and, where authorized and safe, correct them, rerun relevant tests and repeat the final review. This skill itself remains read-only; authorized implementation outside the review performs the fixes. Keep blocked/out-of-scope items explicit. Never revise requirements or lower acceptance to hide a gap. State the original SPEC/baseline, verified implementation, reconciliation fixes and remaining limitations in the final report. For spec-only work, review the requested document scope without inventing implementation tasks.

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

This skill complements project-local codebase-design, systematic-debugging, contract-first and verification-before-completion skills; none supersede repository policy. It may be invoked explicitly as `$ovg-architecture-gate` in a compatible Codex session; if discovery is unavailable, follow this file directly as required by AGENTS.md.
