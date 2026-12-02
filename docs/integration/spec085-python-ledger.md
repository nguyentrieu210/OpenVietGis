# SPEC 085 §02/§10 — Interpreter ledger and caller coverage, candidate v1

Scope: inventory of Python that is still *executed or embedded*, by runtime role, and the SDK/contract consumers added for the §06B/§07 routes. Governing requirements: [SPEC 085](../../specs/085-native-identity-kanidm/spec.md) §02 (convert owned Python by caller, count interpreter paths, do not retire before parity), §09A and §10 (no unclassified Python runtime). Starting source: checkpoint 552cbde4 plus the parallel lane branches. **UNVERIFIED: nothing here was compiled, run or exercised; no Python was deleted, no gateway or deployment changed.**

## Tool

`tools/python-ledger` (std-only Rust, standalone like `infra/mobile/build-tools`) reads `tools/python-ledger/ledger.tsv` and `git ls-files`:

```sh
cargo test --locked --manifest-path tools/python-ledger/Cargo.toml
cargo run  --locked --manifest-path tools/python-ledger/Cargo.toml -- --root . --check
```

- Every tracked `.py` file must match a ledger rule (first match wins; exact path, `dir/` prefix or `prefix*`).
- Every non-Python file that invokes an interpreter (Rust `Command` paths and `*_PYTHON` handles, Dockerfiles, compose, shell, PowerShell, Node, workflow YAML, `package.json`) must match a rule.
- Every `.py` that a Rust source embeds with `include_str!`/`include_bytes!` must be classed `embedded-worker`.
- Unused rules are listed as stale: a hygiene signal after a lane retires a path, not an error.
- `--check` exits 1 when anything is unclassified; without it the tool only reports. It is not wired into CI (workflow policy is owner-controlled).

Each rule names the owning lane and the exit condition. A rule is a classification, never deletion authority.

## Classification at 552cbde4 (751 tracked `.py`, emulated with `git ls-files`)

| Class | Files | Meaning |
|---|---:|---|
| production-runtime | 212 | FastAPI `openvietgis_api`, Python MCP, house-numbering/land-asset modules; shipped by `infra/prod` and the hybrid gateway |
| embedded-worker | 16 | Python text compiled into `openvietgis-api-rust` and run by `cad_worker.rs` / `provider_worker.rs` |
| migration | 92 | Alembic revisions (to 0067), module migrations, `migrate_official_modules.py` |
| oracle | 57 | Raster oracle workers, QGIS parity fixtures, `tests/rust-parity` |
| test | 309 | pytest suites and scenario scripts |
| host-mandated | 11 | QGIS plugin (Python API is the host contract), MicroStation V8i bridge |
| partner-sdk | 2 | `packages/plugin-sdk` stdlib webhook relay and worker |
| ci-tool / release-tool / ops-tool / dev-tool | 34 / 6 / 3 / 9 | Lane 06 conversion targets |

Interpreter handles outside `.py` files that keep Python on a production or E2E path (candidate for retirement only after the exit condition):

- `infra/prod/Dockerfile.api` + `docker-compose.prod.yml`: uvicorn API, `alembic upgrade head`, `migrate_official_modules.py`, Python health check.
- `infra/release/docker-compose.rust.yml`: the **Rust release compose still runs the Python venv for migrations** (`alembic`, `migrate_official_modules.py`). Lane 02's Rust runner is the exit.
- `infra/rust-platform/docker-compose.hybrid.yml`: `api-python` service and migrate step.
- `infra/rust-platform/Dockerfile.api-rust`: installs `python3-gdal/numpy/pil/pyshp`, an `ezdxf` venv and sets `OPENVIETGIS_CAD_PYTHON` / `OPENVIETGIS_VECTOR_CODEC_PYTHON`; it also COPYs 17 further `.py` files (`wkt_crs`, `geojson`, `geopackage`, `shapefile_zip`, `postgis_sql`, `offline_snapshot`, `sync_diff`, `native_delta`, …) of which only the ten CAD and seven provider files are `include_str!`-ed — the remaining COPY lines look stale and need a lane 03/06 decision.
- `apps/api-rust/src/cad_worker.rs`, `provider_worker.rs`: interpreter child for variants not yet native; `crates/ovg-processing/.../windows_worker.rs`: pinned Python312/OSGeo runtime (external-engine exception candidate).
- `package.json`, `playwright.config.ts`, `playwright.house-numbering.config.ts`: dev and E2E start the Python API and seed with Python tools.
- Rust test fixtures: `apps/desktop/managed-host/src/transport.rs` (Python TLS server), `crates/ovg-raster-worker/tests/*` (oracle), `apps/api-rust/tests/spec085_cad_delta_cli.rs` (negative: interpreter must be absent).

## Candidates and blockers (nothing removed)

- `integrations/qgis_plugin`: mandatory host Python, packaged by `tools/qgis-packager-rust`; keep as the explicit exception.
- `integrations/microstation-v8i-bridge`: host COM binding; port only if a native host is qualified.
- `packages/plugin-sdk` relay/worker: partner-operated sample. A Rust replacement needs an HTTPS client and SQLite, which the std-only constraint of this pass could not add (no dependency downloads); decide whether it is platform code or an outside sample.
- `apps/desktop/managed-host` transport test: replace the Python TLS server with a Rust rustls server; blocked here on editing a lockfile without a network resolve.
- Everything else is owned by lanes 01–06 and retires only on the exit condition recorded per rule.

## Region and data-branch consumers

SPEC 085 §07 and §06B routes existed in Rust (`/access/regions…`, `/editing/branches…`) with no contract and no consumer. Added:

- `contracts/openapi/collaboration-scope-api.yaml` — described from the Rust handlers; not yet in `tools/check_contracts.py` or the SDK generator.
- Round 2 (lane 07): the single client is `packages/client-sdk/src/collaboration-lifecycle.ts` (branches, feature versions, regions) plus `project-lifecycle.ts` (§04A publish/clone/lineage); the duplicate `regions.ts`, `data-branches.ts` and `tests/regions-branches.test.ts` were removed and their cases merged into `tests/collaboration-lifecycle.test.ts`.

Assignment never grants access (`grants_access: false`); merge is the normal changeset commit and a replayed merge returns the recorded receipt. No Web/Desktop/Flutter UI or Dart SDK consumer exists yet; a UI consumer is SPEC 084 frontend scope. If the route payloads change, this contract and the two SDK files must change with them.
