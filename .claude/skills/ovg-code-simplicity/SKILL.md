---
name: ovg-code-simplicity
description: "Keep OpenVietGIS changes minimal, inspect existing owners, avoid unnecessary abstractions and verify actual behavior."
---

# Code simplicity and change discipline

Before editing, read the relevant module and its callers. Search for existing behavior. Name the smallest change that satisfies the requirement and preserve unrelated behavior.
Prefer a clear, testable interface with explicit invariants. Avoid speculative frameworks, placeholder abstractions, duplicate adapters and stale compatibility wrappers without real callers.
Keep diffs tightly scoped. Do not rename/move modules only for aesthetics. Avoid changing stable IDs, schemas, CRS, authorization semantics or public contracts accidentally.
Remove dead code only after caller search and parity evidence; protect unknown data and in-progress changes. Use useful tests and static checks before claims.

Never generate plans/tasks/checklists or force CI for a SPEC-only request. Follow AGENTS.md for integration evidence and release gates.
