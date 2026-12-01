---
name: ovg-spec-convergence
description: "MANDATORY OpenVietGIS SPEC-first implementation and pre-report original-requirement reconciliation/repair loop. Use before any coding task and again before any completion claim, review handoff, or final report."
---

# OpenVietGIS — Original SPEC-first and whole-scope convergence

This is a **mandatory engineering gate**, not an optional code-review suggestion. Read `AGENTS.md` and `CLAUDE.md` first. Their architecture, security, data, authorization and release requirements override every external skill or agent. If this skill cannot be discovered automatically, follow these exact steps manually.

## Phase 1 — Before writing code (every implementation or resumed task)

1. Identify the actual requested task and **read the complete original user requirements**, including approved additions/changes and exclusions. Do not trust agent summaries, a previous report, issue title or a narrow last-message excerpt in place of the original scope.
2. Read the **full original applicable SPEC**, not just selected sections. For Web/Desktop apply `specs/084-product-architecture/spec.md`; for Rust Native, server, offline, collaboration and Kanidm apply `specs/085-native-identity-kanidm/spec.md`. For cross-host or contract changes read both. Follow directly relevant accepted ADRs, Constitution, referenced contracts and inherited archived historical obligations. Historical specs are not thereby made active again.
3. Pin repo branch, HEAD, target baseline and dirty files; inspect parallel work and original source of requirements. Identify which documents/commits were actually available; do not invent missing original text.
4. Map **each requested outcome** to a canonical code owner, actual caller/host (Web, Desktop, Flutter, Rust API/engine or connector), expected behavior, positive/negative acceptance and evidence needed. Work through the *whole assigned scope*. Keep the trace in working context; **never auto-generate plan/tasks/checklist/CI documents**.
5. Perform `ovg-architecture-gate` read-only review: inspect duplicates, contracts, feature registrations, data/CRS/ID/ACL/offline/sync and integration boundaries. Report proven material conflicts before editing affected code, continue safe independent work.
6. Only then implement. Use existing owners, follow relevant skills (Rust/React/Flutter/GIS, debugging, TDD when applicable) and preserve unrelated changes. This skill never by itself authorizes a branch merge, deploy, identity migration or destructive action.

## Phase 2 — Required before each completion/acceptance report

1. **Reopen and reread** the full original requirements and full applicable SPEC(s) with approved modifications and referenced acceptance contracts. Do not merely reuse Phase 1 notes, a work breakdown, task counters or an AI-authored summary.
2. Examine the **exact final candidate** and all changed files, real consumers/routes/adapters/hosts, data persistence and negative/edge cases. Verify correct behavior, integration, absence of duplicates/regressions, and relevant build/tests/security/host qualification. A mock, screenshot, green lint, drafted task or build alone is never proof of end-to-end behavior.
3. Compare every requirement in the **entire assigned scope** against implementation and actual verification evidence. Classify each as VERIFIED, IMPLEMENTED_NOT_VERIFIED, MISSING, INCORRECT, REGRESSED, DUPLICATE, CONFLICT, or BLOCKED, in working analysis (no persistent checklist file).
4. **Any missing/incorrect/partial/duplicate/regressed item:** repair it *immediately* when safe and within authorized implementation scope. Rerun affected focused checks and repeat the **whole-scope comparison from step 1** until the applicable requirements are evidenced or a specific, concrete blocker remains. Do **not** end after presenting a defect list.
5. For critical/high architecture, auth, tenant, CRS, destructive migration or other protected requirements requiring owner/security authorization, notify the owner with precise evidence, block **only the affected operation**, continue unrelated safe work. Never silently reduce the accepted requirement, suppress a failing test, bypass an access rule or use stale same-feature test results.
6. Deliver a factual report stating the original SPEC/baseline inspected, files/hosts changed, requirements verified, checks run with results, defects **actually repaired in this pass**, and anything partial/unverified/blocked. Never claim full completion while a requirement remains unresolved. A review-only request may report defects without code changes; an implementation request must attempt safe repairs.

## Special cases and non-negotiable restrictions

- If the request was **SPEC-only**, create or modify `spec.md` alone and compare its contents to the original user request. Do not auto-create `plan.md`, `tasks.md`, matrices, checklists, CI workflows or an unrequested implementation.
- If the original user requirement, accepted reference or actual runtime is inaccessible, state exactly what is missing, seek evidence through accessible files/refs and mark affected claims UNVERIFIED; never fabricate a pass.
- No automatic merging, deployment, forced worktree reset, live database changes or removal of protected data is granted by this skill. Follow `AGENTS.md` and explicit authorization.
- For multi-agent tasks the implementing coordinator owns repair/retesting and SPEC convergence; specialist *reviewers* remain read-only unless the owner separately authorizes edits. All agents follow the same root project rules.

## Completion condition

`FULL ORIGINAL REQUEST + FULL APPLICABLE SPEC -> IMPLEMENTATION -> ACTUAL HOST/TEST EVIDENCE -> ENTIRE-SCOPE RECONCILIATION -> IMMEDIATE SAFE REPAIR -> RETEST -> RECONCILE AGAIN -> FACTUAL REPORT`

There is **no completion claim** until requirements in the agreed scope are verified or explicitly identified as unresolved with evidence.
