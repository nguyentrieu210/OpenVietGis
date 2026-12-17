# Tasks: SPEC 092 — Data rules and editing power

**Input**: [spec.md](spec.md). Rechecked on 2026-12-17 against OpenVietGis `main` a1466a6b and OpenViet-Framework `main` f54fefb.
**Tests**: required by SC-001 to SC-004. After PR #248 the only GIS client is OpenViet-Framework, so every open task below is client work there.

## Checked state

Present and tested on the server:

- FR-001 to FR-007, FR-009, FR-010, FR-012 and FR-013: migration `0074_project_data_rules`, `crates/ovg-storage/src/editing/{rules.rs,field_calc.rs,topology.rs}`, and routes in `apps/api-rust/src/editing.rs` (GET/PUT `editing/data-rules`, `rule-violations`, `field-calculation`, `topology-errors`).
- SC-001, SC-003, SC-004: `crates/ovg-storage/tests/spec092_data_rules.rs` runs on PostGIS in `.github/workflows/spec092-data-rules.yml`. Last green run: 2026-12-12.
- SC-002: Rust reads `contracts/expressions/cases.json` in `crates/ovg-core/src/expr.rs`. The TypeScript side is OpenViet-Framework `e2e/parity/STYLE-05.mjs`, which reads the same file pinned at 277af6fb (unchanged on `main`). Run on 2026-12-17: 4/4 pass.
- Framework client: server field calculation (`FieldCalculator.tsx`, `api.ts` `calculate`) and the topology error list (`GeometryReview.tsx`, `api.ts` `topologyErrors`).

Missing, all in OpenViet-Framework:

- FR-012 bug: `api.ts` `calculate` sends `acknowledge_native_crs` for every layer whose stored CRS is not 4326 (line 1065). `commit_inner` (`crates/ovg-storage/src/editing/mod.rs` ~1476) answers `UNSUPPORTED_CRS` unless the stored CRS is an extended VN-2000 code. As a result, applying a calculation fails on 3857, 4756 and 5899 layers, while the preview works. `packages/workbench/tests/gis-field-calculator.test.mjs` currently asserts the wrong acknowledgement for 3857. Found by reading the code; not run against a server.
- FR-001 to FR-003, FR-006, FR-007, FR-013 (Workflows 1, 4 and 7): no client reads or saves `editing/data-rules`. Domains, subtypes, attribute rules and topology rules can only be managed through the API.
- FR-010 (Workflow 5): no client calls `sources/{id}/rule-violations`.
- FR-011 (Workflow 2): the draft form in `Panels.tsx` uses plain inputs. It has no coded-value select, no range hints and no subtype defaults.
- FR-014: no trace digitizing. `trace` in `FieldNavigator.tsx` and `projectModel.ts` is a navigation trail.
- The same-origin GIS gateway passes only listed routes. Each addition comes as a `scripts/gis-session-*.patch` against its source (153553e5). `editing/data-rules` and `rule-violations` are not yet listed.

Dropped after checking:

- "SC-002 TypeScript vectors are not an OpenVietGis unit test": SC-002 asks that the vectors pass in Rust and in TypeScript, and both pass. Where the test lives does not matter.

## Framework gate

Before starting a Framework task, add its requirement code (if the matrix lacks one) and its task line to `OpenViet-Framework:specs/029-gis-parity/spec.md` and `tasks.md`, under the anchor named in the task. SPEC 029 rule 6 and plan step 6 require this. Then follow Framework `docs/spec-gate.md` (start, stage, review ready, verify, commit).

## Phase 1: Fix the broken apply

- [x] T001 FR-012 Send `acknowledge_native_crs` only for extended VN-2000 stored CRS (3405, 3406, 5896–5898, 9205–9218), reusing the predicate already in `processing.ts`; the test expects no acknowledgement for 3857, 4756 and 5899 and 9210 for 9210 (Framework anchor 029 TABLE-06) `OpenViet-Framework:packages/workbench/src/gis/api.ts` `OpenViet-Framework:packages/workbench/src/gis/processing.ts` `OpenViet-Framework:packages/workbench/tests/gis-field-calculator.test.mjs` | check: `node --test packages/workbench/tests/gis-field-calculator.test.mjs`
  Done 2026-12-17: OpenViet-Framework ed61453 (029 T190), `gis-field-calculator.test.mjs` passes and verify-gis exit 0 on the i7.

## Phase 2: Client access to the rules

- [ ] T002 FR-003 FR-010 Add scope- and revision-checked client calls `dataRules` (GET), `saveDataRules` (PUT with CSRF and revision pin; keeps the 422 violation list and the 409 stale or `DATA_RULES_STALE` answer) and `ruleViolations` (at most 50 000 scanned, 500 listed, `truncated` respected). Add a gateway patch that passes exactly GET/PUT `editing/data-rules` and GET `sources/{id}/rule-violations` for the same project (Framework anchor 029 STYLE-07) `OpenViet-Framework:packages/workbench/src/gis/api.ts` `OpenViet-Framework:packages/workbench/tests/gis-data-rules.test.mjs` `OpenViet-Framework:scripts/gis-session-data-rules.patch` | check: `node --test packages/workbench/tests/gis-data-rules.test.mjs`; the patch's `cargo test` on gateway source 153553e5 (record blocked if that source is not available)
  Partly done 2026-12-17: client calls in OpenViet-Framework ed61453 (029 T191), `gis-data-rules.test.mjs` 3/3. Gateway patch blocked: the session7 source 153553e5 is not on the i7.

## Phase 3: Manager rules editor (Workflows 1, 4, 5, 7)

- [ ] T003 FR-001 FR-002 FR-006 FR-007 FR-010 FR-013 SC-003 Add a "Quy tắc dữ liệu" section to layer properties: coded and range domains, type-matched field assignment, subtype values with defaults and domain overrides, constraint and calculation rules through `ExpressionInput`, topology rules (four kinds, reference layer, at commit), and "Liệt kê vi phạm" before saving. Only `project.manage` saves; others see it read-only. A server refusal keeps the draft and points at the field (Framework anchor 029 STYLE-07, EDIT-05) `OpenViet-Framework:packages/workbench/src/gis/DataRules.tsx` `OpenViet-Framework:packages/workbench/src/gis/LayerProperties.tsx` `OpenViet-Framework:e2e/parity/STYLE-07.mjs` | check: `node --test e2e/parity/STYLE-07.mjs` (manager saves domain, subtype and rule; reader sees read-only; invalid document shows the 422 fields and keeps the draft; violations listed)

## Phase 4: Rules in the attribute form (Workflow 2)

- [ ] T004 FR-011 FR-006 In the draft form: coded domains as a select (an out-of-domain current value stays visible and flagged), range domains with min/max hints and a client error, and a subtype change applies its defaults and domain overrides. A server `DATA_RULE_VIOLATION` still shows per field and keeps the draft. The pure lookup (effective domain per field and subtype, defaults, client check) lives in one module (Framework anchor 029 TABLE-04, STYLE-07) `OpenViet-Framework:packages/workbench/src/gis/dataRules.ts` `OpenViet-Framework:packages/workbench/src/gis/Panels.tsx` `OpenViet-Framework:packages/workbench/tests/gis-data-rules.test.mjs` `OpenViet-Framework:e2e/parity/EDIT-03.mjs` | check: `node --test packages/workbench/tests/gis-data-rules.test.mjs e2e/parity/EDIT-03.mjs`

## Phase 5: Trace digitizing

- [ ] T005 FR-014 While drawing with snapping on, picking two vertices on one line or ring of an existing feature inserts the vertices along that edge: the shorter way by default, the other way on request, with a capped vertex count, one undo step, and an on/off toggle (QGIS uses T) (Framework anchor 029 EDIT-04) `OpenViet-Framework:packages/workbench/src/gis/trace.ts` `OpenViet-Framework:packages/workbench/src/gis/GisMap.tsx` `OpenViet-Framework:packages/workbench/src/gis/SnapPanel.tsx` `OpenViet-Framework:packages/workbench/src/gis/shortcuts.ts` `OpenViet-Framework:packages/workbench/tests/gis-trace.test.mjs` `OpenViet-Framework:e2e/parity/EDIT-04.mjs` | check: `node --test packages/workbench/tests/gis-trace.test.mjs e2e/parity/EDIT-04.mjs`

## Dependencies

T001 stands alone and comes first, because it fixes a failure users hit today. T002 blocks T003 and T004. T005 is independent. Production use of T002–T004 needs the gateway patch deployed. That is a separate, owner-approved step outside these tasks.
