# Tasks: SPEC 090 — OGC data publishing

**Input**: [spec.md](spec.md). Gaps re-checked on 2026-12-17 against OpenVietGis `main` at `a1466a6b`
and OpenViet-Framework `main` at `f54fefb`.

**Where the code lives**: the services are in this repository. PR #248 removed `apps/frontend`, so the
management UI is now OpenViet-Framework. Its paths are written `OpenViet-Framework:<path>`, and their
checks run from the Framework checkout root.

**Format**: one line per task: the T id, optional `[P]` (no shared files, can run in parallel) and `[W#]`
(the spec workflow), the FR/SC ids, a description, the exact paths in backticks, then `| check:`.

## Already met (no task)

- FR-001 to FR-007, SEC-001 to SEC-006 and SC-002 are covered. The code is `apps/api-rust/src/ogc/` and
  `crates/ovg-storage/src/ogc.rs`, with migration 0076. The contract tests are in
  `apps/api-rust/src/ogc/tests.rs` and `tools/ovg-ops/tests/spec090_access_log.rs`.
  Rust Platform CI (workspace tests) was green on `main` at `42d8cb20`, and no backend code has changed since.
- The Framework already has the per-layer publish switch (`ProjectServices.tsx`, `publications()` and
  `publish()` in `api.ts`).

## Phase 1: real PostGIS evidence (P1)

- [x] T001 SC-003 Make `spec090_ogc_publications` seed its own data, like `spec092_data_rules.rs`. Each test creates two tenants with a manager, a ready layer, an OGC-only service principal (empty ceiling, project `viewer` grant) with an active credential, and a revoked credential. It then needs only `OVG085_TEST_ISOLATED=1` and `OVG085_TEST_RUNTIME_URL`. Remove the fixture variable list from the `spec090_ogc_publications` entry of the ovg-ops runner `crates/ovg-storage/tests/spec090_ogc_publications.rs` `tools/ovg-ops/src/postgis_tests.rs` | check: OVG085_TEST_ISOLATED=1 OVG085_TEST_RUNTIME_URL=<disposable migrated test DB> cargo test -p ovg-storage --test spec090_ogc_publications -- --ignored (3 tests pass)
- [x] T002 SC-002 SC-003 Add a SPEC 090 workflow modelled on `spec092-data-rules.yml`. It runs the OGC contract tests, migrates a job-local PostGIS through `run-with-test-database` and runs the T001 suite. Path-filter it on `apps/api-rust/src/ogc/**`, `crates/ovg-storage/src/ogc.rs`, `crates/ovg-storage/tests/spec090_*.rs`, `apps/api/migrations/sql/**` and the workflow file `.github/workflows/spec090-ogc-services.yml` | check: gh pr checks shows "SPEC 090 OGC services" green on the PR

## Phase 2: QGIS end to end (P2)

- [ ] T003 [W3] SC-001 Add a QGIS end-to-end test. An `#[ignore]` HTTP test seeds one published and one unpublished layer and an OGC-only token, as in T001. It serves `build_router` on `127.0.0.1:0`, like `spec102_cad_reference_http.rs`, and when `OVG_QGIS_PYTHON` is set it runs a PyQGIS script. The script adds WMS, WFS and OGC API Features layers with `http-header:Authorization=Bearer <token>`, renders the published layer to a non-empty image, and confirms that the unpublished layer is absent from all three capability lists and that a URL `access_token` is refused. Add a job for it to the T002 workflow (`python3-qgis` and xvfb, as in `qgis-connector.yml`) `apps/api-rust/tests/spec090_ogc_http.rs` `tools/smoke_ogc_qgis.py` `.github/workflows/spec090-ogc-services.yml` | check: OVG_QGIS_PYTHON=/usr/bin/python3 cargo test -p openvietgis-api-rust --test spec090_ogc_http -- --ignored (or on the i7 with $GISBIN/qgis_process's Python)

## Phase 3: management UI (P1, workflows 1 and 2)

- [x] T004 [W1] FR-008 In the publish view of ProjectServices, show the three service URLs: `<origin>/api/v1/organizations/{org}/projects/{project}/ogc/features`, `.../ogc/wfs` and `.../ogc/wms`, each with a copy button. Explain that the token goes in the `Authorization: Bearer` header and never in the URL. Build the URLs with one helper in `api.ts` `OpenViet-Framework:packages/workbench/src/gis/ProjectServices.tsx` `OpenViet-Framework:packages/workbench/src/gis/api.ts` `OpenViet-Framework:packages/workbench/tests/gis-ogc.test.mjs` | check: node --test packages/workbench/tests/gis-ogc.test.mjs (URLs match the API routes and carry no credential)
- [x] T005 [W2] FR-008 Add OGC-only tokens to ProjectServices: list, create and revoke, through the existing org APIs `service-principals`, `grants` and `service-principals/{id}/credentials`. Create means a principal with an empty `permission_ceiling`, a project `viewer` grant and one credential. Show the secret once: drop it from state when the dialog closes, and never log or persist it. Revoke a credential with confirmation. Hide the section when the server answers 403 (org admins only). Runs after T004 (same files) `OpenViet-Framework:packages/workbench/src/gis/ProjectServices.tsx` `OpenViet-Framework:packages/workbench/src/gis/api.ts` `OpenViet-Framework:packages/workbench/tests/gis-ogc.test.mjs` `OpenViet-Framework:e2e/parity/EXT-04.mjs` | check: node --test packages/workbench/tests/gis-ogc.test.mjs (create sends an empty ceiling and a viewer grant on this project only; a foreign org or project in a reply is refused); node scripts/verify-gis.mjs (EXT-04: after Đóng the secret is gone from the page, browser storage and React props and state); corepack pnpm --filter @openviet-framework/workbench typecheck

## Dependencies

T001 comes before T002, and T003 extends both. T004 comes before T005 because they share files.
Phase 3 does not depend on Phases 1 and 2.

## Progress

2026-12-17: T001 and T002 are in OpenVietGis PR #252: the "SPEC 090 OGC services" workflow migrated a job-local PostGIS and ran the three `spec090_ogc_publications` tests green. T004 is in OpenViet-Framework PR #70 (its SPEC 035 T003). T005 is in that PR (SPEC 035 T004): `gis-ogc.test.mjs` covers the empty ceiling, the viewer grant on this project and foreign replies, and the EXT-04 browser test shows that after Đóng the secret is gone from the page, browser storage and React props and state; a build that only hides the dialog and keeps the secret in state fails it. T003 is still open.
