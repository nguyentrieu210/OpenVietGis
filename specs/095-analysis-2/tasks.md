# Tasks: SPEC 095 — Vector analysis toolbox, part 2

**Input**: [spec.md](spec.md). Rechecked on 2026-12-17 against OpenVietGis `main` a1466a6b and OpenViet-Framework `main` f54fefb.
**Tests**: required by SC-001 to SC-003.

## Checked state

Present and tested:

- FR-001, SC-002: the nine ids, their defaults and the hotspot weight rule (`crates/ovg-processing/src/registry.rs`, tests `spec095_families_and_output_families`, `spec095_schema_strings_nullables_and_hotspot_weights`).
- FR-002 to FR-008: `geo` engines in `crates/ovg-mobile-engine/src/analysis.rs` and `src/topology.rs`, `tests/spec095_analysis.rs`.
- FR-006, FR-009: one sample implementation in `crates/ovg-processing/src/sample_analysis.rs`, reusing `ovg_spatial::professional_preview::{idw_values, kriging_values}`.
- FR-010: limit SQL in `crates/ovg-storage/src/processing_jobs.rs` (`analysis_limit_sql`: 5000 features, 25 000 000 pairs).
- FR-011: `apps/api/migrations/sql/0075_processing_analysis_2.{up,down}.sql`.
- SC-001: a case per tool in `crates/ovg-processing/tests/fixtures/vector_analysis_parity.json`, read by `crates/ovg-mobile-engine/tests/spec089_analysis.rs` and `crates/ovg-storage/tests/spec089_vector_analysis_parity.rs`.
- The toolbox, batch (up to 20) and modeler are in OpenViet-Framework `packages/workbench/src/gis/processing.ts` and `ProjectProcessing.tsx`. They read the catalogue from `/processing/algorithms`.

Missing:

- SC-003: `.github/workflows/spec089-vector-analysis.yml` runs only on pull requests and manual dispatch. It last ran green on 2026-12-08 on PR #235 and has never run on `main`. The code it covers is unchanged since then; only `Cargo.lock` differs. `ovg-mobile-engine` is its own workspace, so no workflow on `main` runs its tests.
- FR-010: no test covers the 256-sample kriging cap (`MAX_KRIGING_SAMPLES`). Only the lower bound (fewer than 6 samples) is tested.

Dropped after checking:

- "The kriging cap is checked after loading the samples": the job reads at most 5001 rows of x, y and value, then `check_samples` refuses before any kriging work or output. A pre-count would need the numeric-field filter and gains nothing. T002 tests the cap.
- FR-009 Desktop caller: the Desktop host was removed in PR #248. The engine is still reachable through `crates/ovg-mobile-ffi`, and the Framework desktop is a shell around the web bundle. The status line now says so. No task.
- Per-tool UI tests in the Framework: no FR or SC requires them.

## Phase 1: Evidence

- [x] T001 SC-003 SC-001 Run the SPEC 089 parity workflow on `main`: add a `push` trigger for `main` with the same path filter, plus the workflow file itself, then dispatch it once on `main` `.github/workflows/spec089-vector-analysis.yml` | check: `gh run list -R nguyentrieu210/OpenVietGis --workflow spec089-vector-analysis.yml --branch main` shows `desktop-mobile` and `web-postgis` green
  Done 2026-12-17: push trigger added; dispatched run 50007666487 on main a1466a6b: desktop-mobile and web-postgis green.

## Phase 2: Bounds

- [x] T002 [P] FR-010 SC-001 Test that kriging accepts 256 numeric samples at distinct positions and refuses 257 with the message naming 6 to 256 samples, through `sample_analysis::run` `crates/ovg-processing/src/sample_analysis.rs` | check: `cargo test -p ovg-processing kriging`
  Done 2026-12-17: `kriging_takes_256_samples_and_refuses_257` passed in CI (SPEC 089 web-postgis, run 50007842011). Not run on the i7: no Rust build under the disk limit.

## Dependencies

T001 and T002 are independent. T001 needs no Rust build on the i7: it runs on GitHub Actions.
