# Spec 064 Rust Platform Baseline & Comparative Benchmark Suite

This directory contains the reproducible synthetic GIS dataset generator and HTTP benchmark harness pinned for **Spec 064 (`T003` Baseline Benchmarks & `T020` Comparative Benchmarks)**.

The historical **Python/FastAPI reference** (`ADR-004`) is recorded in `specs/064-rust-platform/evidence/baseline-benchmark.{json,md}` at archive commit `e58dc615d81dc967cc2416e16531cc0b98fd5ddb`. The **Rust/Axum candidate** (`ADR-015`, `apps/api-rust`) uses the native runner below. Comparative acceptance requires matching host, database, fixture, and workload.

---

## Deterministic Synthetic GIS Dataset

Seeded with `--seed 20261125` and deterministic `UUIDv5` identifiers across two isolated tenant organizations (`bench-org-alpha`, `bench-org-beta`) to verify multi-tenant RLS isolation:

| Layer Key | CRS | Geometry Family | Default Tier Count | Purpose |
|---|---|---|---|---|
| `bench_4326_1k` | `EPSG:4326` (WGS 84) | `Polygon` | `1,000` | Bounded viewport bbox query, polygon serialization, GeoJSON export workflow |
| `bench_4326_10k` | `EPSG:4326` (WGS 84) | `Point` | `10,000` | Mid-scale bounded viewport bbox query (at current Python `map_viewport` ceiling) |
| `bench_4326_30k` | `EPSG:4326` (WGS 84) | `Point` | `30,000` | Large-scale spatial bbox query (`/query`), paginated features (`/features`), and viewport ceiling probe (`/viewport`) |
| `bench_vn2000_5899_1k` | `EPSG:5899` (VN-2000 / TM-3 107-45) | `Point` | `1,000` | Synthetic points used for the fail-closed regional reprojection probe |
| `bench_vn2000_3405_1k` | `EPSG:3405` (VN-2000 / UTM 48N) | `Point` | `1,000` | Synthetic EPSG:3405 PostGIS geometry storage fixture (awaiting `T010` CRS control-point activation in `spatial.valid_extent`) |
| `bench_edit_4326` | `EPSG:4326` (WGS 84) | `Point` | `50` (base) | Mutable manual layer for create/update changesets with revision precondition & `409 Conflict` testing |

Optional larger scale tiers (`100k`, `1m`) are supported via `--scale 1k,10k,30k,100k` or `--scale 1k,10k,30k,100k,1m` using PostgreSQL streaming `COPY` for fast deterministic seeding.

---

## Measured Workload Scenarios

Each scenario records an initial sample followed by warm requests at configurable concurrency levels, defaulting to **`1`, `10`, and `20`**. OS and database caches stay in place. The reports include **p50, p95, p99, min, max, mean latency (ms)**, **throughput (req/s)**, and **error rate (%)**. Server process RSS, peak RSS, and CPU time are sampled via Linux `/proc` when a server PID is known. Unavailable measurements appear as `null` in JSON and `Unavailable` in Markdown.

Concurrent requests reuse the Alpha fixture session, except the canonical HVS reprojection, which uses Beta's own session and project. The Beta session also drives the separate cross-tenant probe. This workload measures HTTP request concurrency. SPEC 085's 100- and 1,000-user collaboration profiles require independently authenticated users and a qualified deployment topology.

1. **Health & Readiness**: `GET /api/v1/health/live`, `GET /api/v1/health/ready`
2. **Auth / Bootstrap / Tenancy**: `GET /api/v1/bootstrap/status`, `GET /api/v1/me`, `GET /api/v1/me/organizations`, `GET /api/v1/organizations/{org_id}/projects`
3. **Spatial Catalog Metadata**: `GET .../layers`, `GET .../layers/{layer_id}`
4. **Bounded Viewport & Spatial Bbox Queries**:
   - `GET .../layers/{layer_1k}/viewport` (1k EPSG:4326 Polygons)
   - `GET .../layers/{layer_10k}/viewport` (10k EPSG:4326 Points)
   - `POST .../layers/{layer_30k}/query` (30k EPSG:4326 spatial `intersects` bbox query)
   - `GET .../layers/{layer_30k}/viewport` (probe documenting current Python `LIMIT 10001` ceiling behavior)
   - `GET .../layers/{layer_hvs_5899}/features?response_crs=4326&limit=100` after the authenticated catalog API materializes the four immutable `reference_points_5899` HVS controls. The preflight separately verifies the 1,000 synthetic EPSG:5899 points fail evidence verification closed with `422 TRANSFORMATION_UNAVAILABLE` (never the national route). Use the same four controls for any cross-engine timing comparison.
5. **Feature Editing + Revision Conflict**:
   - `POST .../sources/{source_id}/changesets` (`create` + `update` with `base_content_revision` precondition)
   - Explicit stale-revision probe verifying `409 Conflict` (`STALE_CONTENT_REVISION`)
6. **GeoJSON Export Workflow**:
   - `POST .../exports/preview` -> `POST .../exports/confirm` (`output_format="geojson"`, `output_crs=4326`) -> `GET .../artifacts/{artifact_id}/download` on `bench_4326_1k`
7. **Multi-Tenant Negative Check (Pre-flight)**:
   - Verifies `bench-org-beta` session cannot read `bench-org-alpha` layers (`403`/`404` fail-closed).

---

## Usage

### 1. Isolated Capture (Spawns Temp DB + Isolated Native API, Cleans Up Automatically)

The runner is the `bench-runner` subcommand of `ovg-ops` (`cargo build -p ovg-ops`, binary `target/<profile>/ovg-ops`). `--spawn-isolated` (also available as `--spawn-python-isolated`) creates a temporary database, migrates it with the native runner (`OVG_MIGRATE_BIN`, default `target/debug/ovg-migrate`) and starts the native API (`OVG_API_BIN`, default `target/debug/openvietgis-api-rust`). The archived Python/FastAPI baseline records source commit `731d3441ec72f3e1c66513fefe0b54d616f9872b`.

```bash
target/debug/ovg-ops bench-runner \
  --spawn-python-isolated \
  --scale 1k,10k,30k \
  --concurrencies 1,10,20 \
  --requests-per-level 60 \
  --output-json specs/064-rust-platform/evidence/native-isolated-benchmark.json \
  --output-md specs/064-rust-platform/evidence/native-isolated-benchmark.md
```

### 2. Comparative Run Against an External Candidate Server (Rust `apps/api-rust` or any server speaking the same API)

```bash
# Seed once and keep DB (or reuse an existing seeded test DB + manifest):
target/debug/ovg-ops bench-runner \
  --target-url http://127.0.0.1:18900 \
  --target-label rust-candidate \
  --server-pid <CANDIDATE_PID> \
  --db-url postgresql://openvietgis:openvietgis@127.0.0.1:54330/openvietgis_bench_064 \
  --scale 1k,10k,30k \
  --concurrencies 1,10,20 \
  --requests-per-level 60 \
  --output-json specs/064-rust-platform/evidence/rust-candidate-benchmark.json \
  --output-md specs/064-rust-platform/evidence/rust-candidate-benchmark.md
```

The report records the benchmark checkout SHA. Record the externally started server's artifact SHA and toolchain with the comparative evidence.

### 3. Other tools in this directory

| Subcommand | Replaces | Purpose |
|---|---|---|
| `ovg-ops bench-e16-mcp --baseline SRC --candidate SRC [--count N]` | the former Python MCP bridge benchmark | Runs the native `apps/mcp-rust` `ovg-mcp-bench` worker 3 times per label (`signed_token`, `request_json`, `relay_lifecycle` at concurrency 1 and 4). SRC is ignored by the binary. For a real comparison set `OVG_MCP_BENCH_BASELINE_BIN` to an absolute path of a baseline-built binary; otherwise both labels measure the current build and the output has a `note`. Release build: run on the VPS or Actions. |

Run `cargo test --locked -p ovg-sync --lib field::tests::fixture_parity -- --exact` to compare the native E13 validator with the frozen fixture verdicts. The paired benchmark and independent verdict generator are archived as `e13_bench.py` and `e13_parity.py` in this directory at `e58dc615d81dc967cc2416e16531cc0b98fd5ddb`. A live comparison requires running the archived reference separately from the native `ovg-sync` `e13_validate` example.

### Safety Guarantees

- **NEVER** targets `openvietgis_live` or any production database (requires a dedicated loopback PostGIS port 54330 and database names matching `openvietgis_bench_*`).
- In `--spawn-python-isolated` mode, creates an isolated uniquely named temporary database (`openvietgis_bench_064_<random>`) on `dev-postgres-test-1` (`127.0.0.1:54330`), runs the native API under `openvietgis_runtime` (`NOBYPASSRLS`), and **always** stops the temporary server, removes temporary artifacts, and drops the temporary database in `finally`.
External HTTP targets must use a dedicated loopback port 18890–18999 and an explicit isolated database URL, even when reusing a manifest. Never point the runner at live services. A collision is an error, not authorization to overwrite a database.
