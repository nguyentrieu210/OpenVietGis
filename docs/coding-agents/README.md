# OpenVietGIS — coding agent & skills stack

**Scope:** repo-local prompts and skills for Codex-compatible and Claude-compatible coding assistants. These are not running daemons or a deployed OpenHands server.

## Installed and loadable

- Claude reads [`.claude/skills/`](../../.claude/skills), and Codex-compatible clients read [`.agents/skills/`](../../.agents/skills). Both registries contain matching skills and supporting files. Clients load them from the repository.
- [`.claude/agents/`](../../.claude/agents) holds six optional reviewer profiles for Rust Native, React Workbench, Flutter, GIS/CAD, security and general two-axis review. Use real test execution as acceptance evidence and check reviewer availability in the target client.
- Imported Superpowers: systematic-debugging (with reference docs), test-driven-development, verification-before-completion, using-git-worktrees.
- Imported Matt Pocock: codebase-design (and reference docs).
- Imported ECC: rust-patterns, react-patterns, contract-first, security-review.
- Curated OpenVietGIS: ovg-spec-convergence (mandatory SPEC-first plus repair loop), ovg-architecture-gate, ovg-code-review, ovg-ui-ux-review, ovg-gis-contracts, ovg-flutter-mobile, ovg-code-simplicity.
- UI/UX Pro Max selected references and CSV datasets (React, Flutter, Three.js and UX guidelines) are included under ovg-ui-ux-review; its upstream CLI/plugin runtime is **not** installed.

## Routing

1. For every implementation, read [AGENTS.md](../../AGENTS.md), [CLAUDE.md](../../CLAUDE.md), the full original requirements and the applicable [active SPEC](../../specs/README.md). Run [ovg-spec-convergence](../../.agents/skills/ovg-spec-convergence/SKILL.md), [ovg-architecture-gate](../../.agents/skills/ovg-architecture-gate/SKILL.md) and [codebase-design](../../.agents/skills/codebase-design/SKILL.md). Before reporting completion, repeat the whole-scope SPEC comparison, fix safe in-scope gaps and verify again.
2. Bug: systematic-debugging; change of behavior: test-driven-development if applicable; keep the repo CI/release policy unchanged.
3. Rust Native/backend: rust-patterns, contract-first, ovg-gis-contracts and rust-native reviewer.
4. React Web/Desktop: react-patterns, ovg-ui-ux-review and React reviewer.
5. Flutter: ovg-flutter-mobile and Flutter reviewer; GIS/CAD: ovg-gis-contracts and GIS/CAD reviewer.
6. Before reporting complete or requesting merge: verification-before-completion and ovg-code-review (standards AND original SPEC). Sensitive paths: security-review and security reviewer.

## Precedence, safety and lifecycle

AGENTS.md, CLAUDE.md, the Constitution, accepted SPEC 084/085, legal/tenant/identity restrictions and server authorization override any imported skill. Do not adopt third-party auto-plan, always-run-CI, auto-merge, auto-deploy or subagent spawn rules without the owner's express scope. SPEC-only means spec.md alone.
These prompt files do not start background agents, automatically install extension dependencies, execute external code or modify runtime services. Test skill discovery in the actual target client. Use isolated branches/worktrees, and keep any active dirty DEV changes untouched.

## Provenance and licenses

- Superpowers: https://github.com/obra/superpowers @ 22f0b463e7a5e579904dd6211a520321035526f7
- Matt Pocock Skills: https://github.com/mattpocock/skills @ fe3b143d813e0d9f0b22531e4e4c5f239745d643
- ECC: https://github.com/affaan-m/ECC @ 4adeee6732a12d1540f49a4d50a38ce8c97f9a53
- UI UX Pro Max (selected data and references): https://github.com/nextlevelbuilder/ui-ux-pro-max-skill @ b9f48bb1bfda323a5fc64a9f0fdcb9870183be88
- wshobson/agents was reviewed as a reference for specialist reviewer organization: https://github.com/wshobson/agents @ c96b5f6552dba32e4492307493ee613581430715; no upstream agent runtime was imported.
- [License copies for directly imported materials](licenses).
- Legacy speckit skills and former `ovg-architecture-review` path were retired. The project architecture gate was preserved and updated as `ovg-architecture-gate`.
