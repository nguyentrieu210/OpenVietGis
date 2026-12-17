# Tasks: SPEC 103 — Cloud Storage and Publication (candidate)

**Input**: [spec.md](spec.md). Rechecked on 2026-12-17 against OpenVietGis `main` a1466a6b and OpenViet-Framework `main` f54fefb.
**Tests**: required by FR-007 and SC-001 to SC-003. This SPEC adds no scope (feature freeze), so the tasks below only restore or add evidence.

## Checked state

PR #235 merged on 2026-12-08 (27093efd). The old status line said "not integrated on main"; it is now corrected.

Present and tested on `main`:

- FR-001: migrations 0078 and 0079, the ledger and quota (`crates/ovg-storage/tests/cloud_upload_ledger_postgres.rs`), and the S3 adapter (`apps/api-rust/src/transfers/object_s3.rs` tests and `s3_qa` on a job-local SeaweedFS in `.github/workflows/rauthy-migration-trial.yml`).
- FR-002 to FR-005: `apps/api-rust/src/raster_compute.rs` and `raster_policy.rs` (`RASTER_SOURCE_RANGE_ONLY`, tested at :762).
- FR-006: `crates/ovg-pmtiles`, `crates/ovg-raster-worker/tests/pmtiles.rs`, `tests/pmtiles_reference.py`.
- SC-001 and SC-003: `crates/ovg-raster-worker/tests/brokered.rs` (multi-GB sparse BigTIFF, no-overview refusal).
- SC-002 (partly): the gate functions are unit-tested (`cloud_candidate_routes_are_off_by_default`, `write_routes_are_off_unless_explicitly_enabled_for_qa`), and the machine-actor refusals are pinned by a source-order test (`apps/api-rust/tests/spec085_machine_actor_inventory.rs`).

Missing:

- SC-002: no HTTP test sends requests to the routes with Cloud off. The flag is checked inside each handler (`transfers/mod.rs`, `transfers/cloud.rs`, `raster_policy.rs`), so nothing proves that every route is hidden, or that it is hidden before authentication answers.
- FR-007 (browser): the "upload and publish in a real browser" smoke (`tests/cloud/cloud-drive-smoke.mjs`) and its CI step were removed with the UIs in PR #248 (f4b07bde). No browser test remains.

Not tasked, with reasons:

- Framework Cloud Drive UI: OpenViet-Framework SPEC 029 US9 uses the Framework Drive and keeps the QA Cloud API off. A client for these candidate routes would contradict it. This needs an owner decision.
- Owner requirement 8, the Desktop hand-off: the Desktop host was removed in PR #248, and the spec already lists direct Desktop publish as a gap.
- The spec's acceptance gaps all need an owner decision, credentials or provider operations, not code inside this SPEC's scope:
  - durable publication jobs (the 120 s HTTP guard against the 240 s budget);
  - orphan and unpinned-archive recovery;
  - real VNData or Milion SeaweedFS evidence (no credentials for agents);
  - WebP for layers published before 0081;
  - archive bytes counted in the project quota;
  - the bucket rule that aborts incomplete multipart uploads.

## Phase 1: Prove the default-off boundary

- [x] T001 SC-002 Add an HTTP test on the router with the default config (Cloud off, no database, as in `spec075_runtime_gate.rs`). For every Cloud route it asserts 404 with an empty or generic body: `cloud-storage/quota`, `cloud-uploads` (list, start, get, resume, part presign, complete, abort), `raster/layers/from-cloud-upload`, `.webp` tiles and `tilejson`. If a route answers before the flag check (for example 401 or 403), move the flag check in front of authentication for that route only, in `apps/api-rust/src/transfers/mod.rs` or `apps/api-rust/src/raster_policy.rs`. `apps/api-rust/tests/spec103_cloud_off_http.rs` | check: `cargo test -p openvietgis-api-rust --test spec103_cloud_off_http` (on CI if the i7 has less than 6G free; Rust Platform CI runs it through `cargo test --workspace`)
  Done 2026-12-17: by extractor order, anonymous calls reached authentication (401) before the flag check (read from the code, not run). A `CloudFlags` extractor before `ReadActor` (and deferred auth on the shared PNG/WebP tile route) now answers 404 first. `spec103_cloud_off_http` passed in Rust Platform CI run 50007842125 (workspace tests and the core-only build).

## Phase 2: Restore the browser evidence

- [ ] T002 FR-007 SC-001 SC-003 Bring back the real-browser upload and publication smoke without the retired UI. A Chromium page on the loopback origin uses `packages/client-sdk/src/cloud-upload.ts` to upload the small staged and the large brokered fixtures to the job-local SeaweedFS, publish both, read one WebP tile, and check one typed refusal. Restore the GDAL fixture step, the smoke step and the `tests/cloud/**` path filter from f4b07bde^. Evidence keeps statuses, sizes and timings only. `tests/cloud/cloud-drive-smoke.mjs` `.github/workflows/rauthy-migration-trial.yml` | check: `rauthy-migration-trial.yml` green on the PR, with `dist/cloud-smoke` evidence `ok: true`

## Dependencies

T001 and T002 are independent. Both build the API: use GitHub Actions when the i7 has less than 6G free.
