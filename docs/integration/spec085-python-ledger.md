# SPEC 085 §02/§10 — Retained-Python ledger, round 2 (lane 08)

## Source baseline `50bd64a24c`

The repository uses the [Rust API](../../apps/api-rust), [Rust MCP](../../apps/mcp-rust) and
`ovg-migrate` with the retained [SQL migration history](../../apps/api/migrations/sql). The
legacy FastAPI application, Alembic runner, Python MCP service and round 2 ledger scanner were retired from source.

`git ls-files '*.py'` returns 23 tracked files.

| Files | Execution path |
|---|---|
| 8 QGIS connector files | The [connector](../../integrations/qgis_plugin/openvietgis_connector) runs inside PyQGIS. |
| 7 QGIS test and smoke files | The [QGIS workflow](../../.github/workflows/qgis-connector.yml) runs six test files and the QGIS native-host smoke. |
| 1 QGIS reference runner | The isolated [QGIS parity procedure](../../fixtures/qgis-parity/README.md) runs the PyQGIS oracle. |
| 4 plugin regression and numeric oracle files | [SPEC 075 verification scripts](../../tests/spec075) use QGIS and independent GDAL/rasterio/PROJ references. |
| 3 MicroStation V8i files | The [Windows COM bridge and host test](../../integrations/microstation-v8i-bridge) use Python and pywin32. |

The [Windows photogrammetry worker](../../crates/ovg-processing/src/photogrammetry/windows_worker.rs)
supplies QGIS's bundled Python and `osgeo` runtime when launching `gdal.exe` to validate COG output.
Optional Spec Kit template composition can use Python through [`common.ps1`](../../.specify/scripts/powershell/common.ps1).
The [frozen engine inventories](../../contracts/runtime/engines) retain historical handler and parity
references. External schedules, real host runtime tests and release qualification require separate evidence.

## Historical inventory at `b98c3263`

The commands, counts, manifests and scanner results below describe the round 2 candidate.

Scope: every tracked `.py` file and every site that invokes or embeds an interpreter, classified by **why it still exists**. Governing requirements: [SPEC 085](../../specs/085-native-identity-kanidm/spec.md) §02 (convert owned Python by caller, count interpreter paths, do not retire before parity), §09A and §10 (no unclassified Python runtime), and the owner addendum of 2026-12-02 (remove owned Python through reversible commits; no arbitrary "oracle" exception; do not claim zero while exceptions remain). The full pre-retirement source is pinned to commit `3d10cf34087548e6461a20d6cef02722c733d0be`. The baseline inventory used a Node emulation. The Windows Rust scanner run is recorded below.

## Tool

`tools/python-ledger` (std-only Rust, standalone) reads `tools/python-ledger/ledger.tsv` and `git ls-files`:

```sh
cargo test --locked --manifest-path tools/python-ledger/Cargo.toml
cargo run  --locked --manifest-path tools/python-ledger/Cargo.toml -- --root . --check
```

- Five tab-separated columns: **class, pattern, owner lane, role, next required implementation**. First matching rule wins (exact path, `dir/` prefix or `prefix*`).
- **Class** (why the path remains): `host-mandated`, `external-engine`, `unresolved-dependency`. There is no `oracle` class. A reference implementation is pinned to the archived ref, not kept as live source; a harness that still needs a live Python process is `unresolved-dependency` and names the Rust replacement it waits for.
- **Role** (what it does): `production-runtime`, `embedded-worker`, `migration`, `parity-harness`, `test`, `fixture`, `ci-tool`, `release-tool`, `ops-tool`, `dev-tool`, `host-adapter`, `partner-sdk`, `ci-workflow`, `packaging`. A `.py` that a Rust source embeds with `include_str!`/`include_bytes!` must have role `embedded-worker`.
- Every tracked `.py` and every non-Python interpreter site (Rust `Command` paths and `*_PYTHON` handles, Dockerfiles, compose, shell, PowerShell, Node, workflow YAML, `package.json`) must match a rule. The scanner's own directory is skipped (its tests spell interpreter names). Unused rules are listed as stale.
- `--check` exits 1 when anything is unclassified. It is not wired into CI (workflow policy is owner-controlled). A rule is a classification, never deletion authority.

## Result of this lane

Tracked `.py`: **752 at the pre-retirement ref `3d10cf34` → 657** at candidate `b98c3263` after round 2 integration and the R029 spike retirement (95 net deleted: 97 removed, 2 Alembic revisions 0070/0071 added; counts recomputed from the merged tree by emulating the ledger rules). 0 unclassified `.py`, 0 stale rules.

| Class | `.py` files | Meaning |
|---|---:|---|
| host-mandated | 20 | QGIS plugin (8), QGIS reference runner (1), plugin regression test (1), native-QGIS smoke and 6 plugin tests under `tools/` (7), MicroStation V8i COM host (3) |
| external-engine | 3 | `tests/spec075/verify_*` (independent GDAL/rasterio/PROJ numerics) |
| unresolved-dependency | 634 | named Rust replacement, caller rewire or owner decision still pending (by lane below) |

By area: `apps/api` **479** (FastAPI app 166, its tests 213, Alembic revisions 82), `modules/house_numbering` 75, `tests/rust-parity` 50, `tools/tests` 10, QGIS plugin 8, `tests/spec065` 7, V8i bridge 5, `fixtures/qgis-parity` 4, `tests/spec075` 4, other 15. By role: test 262, production-runtime 201 (the FastAPI app, retained as the non-default hybrid rollback profile), migration 96, parity-harness 63, host-adapter 14, embedded-worker 10 (the CAD worker bundle), other 11.

| Owner lane | Files | What it must do (`next` column in the ledger) |
|---|---:|---|
| 01 api/identity | 385 | retire the FastAPI app `apps/api/openvietgis_api` and its tests once the native ingress is accepted and the owner decides the CI jobs that run them; `infra/prod` hybrid profile is the non-default rollback reference |
| 02 migrations | 96 | `ovg-migrate --engine native` becomes the lock default; Alembic revisions stay as the compatibility bridge |
| 03 cad/raster | 12 | 10 embedded CAD workers (E10 residual deferrals) + 2 reference raster workers (golden-pin then delete) |
| 04 mcp | 0 | Python MCP fully retired in round 2 (28 files plus `e16_mcp.py`, replaced by the native `ovg-mcp-bench`); `ovg-ops bench-e16` is pointed at it by lane 06 |
| 05 modules | 65 | house-numbering Python module + tests (e15-retention CI and the 72-route contract test still run them; owner decision) |
| 06 tools | 28 | library modules still imported by the Python API tests, benchmark_runner, QGIS exception files |
| 08 retirement | 71 | `tests/rust-parity` (50), `tests/spec065` (7), `fixtures/qgis-parity` (4), V8i bridge (5), `tests/spec075` (4), `tools/reset_dev.py` |

## Deleted by this lane (5 files, commits `bf6ba582` and `40a84357`, reversible)

| File | Evidence |
|---|---|
| `tools/seed_identity_e2e.py` | Same `UPDATE platform.installation_state` and the same refusals (test environment only, loopback dedicated database, distinct runtime role) are in `tools/native-dev-runtime.mjs seed`; guard tests in `tools/native-dev-runtime.test.mjs`. No workflow, package script or doc entry point called it other than the Playwright configs, which were rewired. |
| `tools/tests/test_seed_identity_e2e.py` | Covered by the Node guard tests above. |
| `tools/configure_keycloak_e2e_redirect.py` | Same admin-cli token, client lookup, `redirectUris`/`webOrigins` merge and PUT, localhost-only, 60 retries, now `native-dev-runtime.mjs keycloak-redirect`. |
| `tools/spike_r029_postgres_cursor.py`, `tools/spike_r029_qgis_commit.py` | No caller, import or doc entry point in `.github`, `tools`, `infra`, `docs`, `package.json`, `tests`, `apps`, `packages`, `integrations` or `modules` (only the frozen `e18.json` inventory and the ledger named them). One-off R029 feasibility probes; the cursor ordering and the commit veto they probed are implemented in the 0041 SQL/Rust and the plugin. |

Not deleted although it looks dead: `tools/reset_dev.py` (imported by `tools/test_database.py` and tested by `apps/api/tests/unit/test_reset_safety.py`; `dev:reset` itself no longer calls it) which goes with its last Python consumer (`tools/run_with_test_database.py` is already replaced by `ovg-ops run-with-test-database`).

## Callers wired to native operations

- `contracts/openapi/collaboration-scope-api.yaml` — described from the Rust handlers; validated (without generated SDK types) by `ovg-ops check-contracts` and `tools/check_contracts.py`, and cross-checked against the router by `apps/api-rust/tests/spec085_collaboration_contract.rs`.
- Round 2 (lane 07): the single client is `packages/client-sdk/src/collaboration-lifecycle.ts` (branches, feature versions, regions) plus `project-lifecycle.ts` (§04A publish/clone/lineage); the duplicate `regions.ts`, `data-branches.ts` and `tests/regions-branches.test.ts` were removed and their cases merged into `tests/collaboration-lifecycle.test.ts`.

Assignment never grants access (`grants_access: false`); merge is the normal changeset commit and a replayed merge returns the recorded receipt. No Web/Desktop/Flutter UI or Dart SDK consumer exists yet; a UI consumer is SPEC 084 frontend scope. If the route payloads change, this contract and the two SDK files must change with them.

| Caller | Before | Now |
|---|---|---|
| `package.json` `dev:api` | uvicorn FastAPI | `tools/native-dev-runtime.mjs api` (Rust `openvietgis-api-rust`) |
| `package.json` `db:migrate`, `dev:reset` | Alembic + `migrate_official_modules.py`, `reset_dev.py` | `native-dev-runtime.mjs migrate` / `reset` → `ovg-migrate --engine native` for core then each module with SQL revisions (`alembic_version_<module>`); reset downgrades modules before core |
| `package.json` `validate:e2e`, `validate:e2e:bootstrap` | `run_with_test_database` wrapper | Playwright directly; the launcher migrates and seeds |
| `package.json` `validate:arch/docs/scope` | Python tools | `cargo run -p ovg-ops -- check-architecture/check-docs/check-scope` (UNVERIFIED equivalence, see `spec085-rust-migration-tools.md`) |
| `package.json` `bootstrap` | `uv sync` | no Python; `bootstrap:python-reference` keeps `uv sync` for the Python that remains |
| `playwright.config.ts`, `playwright.house-numbering.config.ts` | seed + migrate + uvicorn, Keycloak redirect script | `native-dev-runtime.mjs api --environment test … --migrate --seed-e2e` (+ `keycloak-redirect`); startup timeout raised to 900 s for a cold `cargo run` |
| `infra/rust-platform/Dockerfile.api-rust` | 27 Python COPY lines + `OPENVIETGIS_VECTOR_CODEC_PYTHON` | 16 COPY lines, exactly the `include_str!` files; dead ENV removed. Round 2 (lane 03): provider worker became native-only, leaving the 10 CAD `include_str!` COPY lines and dropping python3-gdal/pil/pyshp |

Web, Desktop, Mobile and `client-sdk` sources contain no Python invocation (searched `apps/web-next`, `apps/desktop`, `apps/mobile-flutter`, `packages/client-sdk`; the only hit is a test title). They reach native operations through the Rust API contracts.

## Retained Python and interpreter sites

**host-mandated (20 files).** `integrations/qgis_plugin/` (8): the QGIS plugin API is PyQGIS; logic stays in native services, packaged by `tools/qgis-packager-rust`. `fixtures/qgis-parity/qgis_oracle.py`: runs inside QGIS 3.44's system Python on the real host to capture reference measurements; goldens from it are the pinned evidence. `tests/spec075/test_qgis_regression.py`, `tools/smoke_qgis_native.py`, `tools/tests/test_managed_*` and `test_qgis_*`: drive or test the plugin modules. `integrations/microstation-v8i-bridge/{bridge.py,windows_com.py,…}` (3): pywin32 COM against a licensed running V8i; port only if a native COM host is qualified. **Exception stated precisely:** these are the only Python paths that must exist even after the native conversion is complete.

**external-engine (3 files, 7 sites).** `tests/spec075/verify_{kriging,warp}_tiff.py`, `verify_wave1_numerics.py` use GDAL/rasterio/PROJ bindings to check Rust outputs independently; the Rust lock has no GDAL/PROJ binding. `crates/ovg-processing/.../windows_worker.rs` and `crates/ovg-raster-worker/tests/*` (the ignored reference tests) reach a pinned OSGeo4W/Debian GDAL-NumPy interpreter; `.specify/scripts/powershell/common.ps1` is Spec Kit's third-party helper, outside the product runtime. Next: pin goldens captured once from the archived ref, or add a qualified GDAL-backed Rust check.

**Unresolved dependencies**

- The retained FastAPI raster router still stages and invokes `raster_worker.py` for analysis and `persistent_raster_worker.py` for layer storage and loading. Both are classified as production runtime code for that adapter. Reconcile the Rust HTTP and persistent storage behavior and verify rollback before retiring the FastAPI caller. The pinned E09 GDAL differential remains independent.

- `tests/rust-parity/` and `tests/spec065/` drive the Rust binary on a database migrated by Alembic and, for parity, a live FastAPI reference. They are called by `rust-platform.yml`, `e11-outbox.yml`, `rust-e04/e05-benchmark.yml`, `hybrid-staging-gateway.yml` and `e17-web-parity.yml`, whose policy is owner-controlled, and `tests/fixtures/legacy-qgis/evidence/manifest.json` pins `tests/spec065` paths. For the 3D Tiles catalog and manifest read path, run `cargo test --locked -p ovg-ops bench_runner::tilesets_http -- --ignored --test-threads=1` with the dedicated loopback PostGIS fixture and built Rust API and migrations. It checks the pinned JSON, headers, ordering and foreign-tenant denial from the archived `e10_tilesets.py` at `3d10cf34087548e6461a20d6cef02722c733d0be`.
- SPEC 070 navigation moved to the `bench_runner::spec070_navigation` Rust acceptance test after both drivers passed on the same Rust API build. The Rust test uses the benchmark's isolated PostGIS fixture and `ovg-migrate`. Run it with `cargo test --locked -p ovg-ops bench_runner::spec070_navigation -- --ignored --test-threads=1` and the isolated database and binary settings documented in the test. The predecessor `tests/rust-parity/spec070_navigation.py` remains available at `f5a46ddf`.
- `fixtures/qgis-parity/{generate,compare_processing,test_compare_processing}.py` (3): port into `tools/qgis-parity`, then switch `rust-platform.yml`, `spec073-wave7-qgis.yml`, `targeted-development.yml`; `tests/spec065` imports `generate.py` byte-for-byte for its checksums.
- `integrations/microstation-v8i-bridge/bridge_contract.py` + test: the portable snapshot validate/diff/digest contract. A Rust port must reproduce Python's `json.dumps(sort_keys)` float text for the digest; not attempted without a way to run both.
- The 11 architecture tests run in the Rust `architecture_port` suite. The `tests/architecture/fixtures` directory holds source inputs for the checker. The local candidate gate runs the Rust suite and the repository scan under the architecture check.
- `package.json`: `validate:py`, `validate:integration`, `validate:contracts` and `bootstrap:python-reference` still call `uv` for the Python that remains.
- Python dependency manifests are all still consumed: `apps/api/pyproject.toml` + `uv.lock`, `apps/mcp/pyproject.toml` + `uv.lock`, root `pytest.ini`, `apps/api/alembic.ini`. No dependency was pruned because no consumer was removed.
- The production, immutable release and native staging candidate profiles invoke `ovg-migrate` for Core and official modules. The explicit non-default hybrid profile and `pnpm db:migrate:alembic` still invoke Alembic and `migrate_official_modules.py`. Keep those reference and rollback paths until the native migration is qualified on existing data and the application rollback is rehearsed with the exact release images. The Python runtime needed by embedded CAD workers is tracked separately.

## Contract hygiene

`contracts/runtime/engines/e01..e18.json` are the frozen pre-migration inventories; their `.py` paths name the source as pinned at the archived ref and are data, not executable Python. `apps/api-rust/tests/spec066_route_inventory.rs` reads only method/path pairs from them, so they must not be rewritten when Python files are deleted. `contracts/openapi/*.yaml` and the generated client SDK reference HTTP operations, not Python modules; `tools/check_contracts.py` (lane 06) is the only Python on the contract path. Region/data-branch contract and SDK consumers from round 1 (`collaboration-scope-api.yaml`, `regions.ts`, `data-branches.ts`) are unchanged.

## Original acceptance commands

```sh
node --test tools/native-dev-runtime.test.mjs
cargo test --locked --manifest-path tools/python-ledger/Cargo.toml
cargo run  --locked --manifest-path tools/python-ledger/Cargo.toml -- --root . --check
pnpm validate:arch && pnpm validate:docs && pnpm validate:scope
pnpm validate:e2e && pnpm validate:e2e:bootstrap   # needs docker compose postgres-test + keycloak, and the Rust binaries
```

## Windows scanner verification on 2026-12-02

At `ceec9fca56f004225caf5b2d3c03d98e668e1382`, Rust 1.89.0 passed all eight
scanner tests and the repository scan exited zero with `--check`. The scan
classified 659 tracked Python files and 31 files containing interpreter
invocations or embedded source. Of these, 636 Python files and 24 interpreter
sites retain the `unresolved-dependency` classification. Python retirement
remains in progress.
