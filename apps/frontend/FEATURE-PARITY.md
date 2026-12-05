# Frontend convergence
The retired ProjectDesk / ProjectCanvas implementation and its dedicated
test suite are preserved in Git at `b4338e9f220827cd710651582c831406a824070c`
(branch `checkpoint/pre-trial-cleanup-20261204`). The historical parity
report is available at that revision, not as active acceptance evidence.
The canonical Web/Desktop entry is `apps/frontend/src/main.tsx` and uses
the established LiveApp and native host with shared Workbench, platform
adapters and spatial-workspace contracts. Independent canonical acceptance
tests remain in apps/frontend, packages/ui-react and packages/spatial-workspace.

Canonical source package: `apps/frontend`. Web, Desktop and Docker use its build; retained compatibility feature modules live in `src/compat` and are not a separate application. Native packaged acceptance remains independent of browser build validation.
