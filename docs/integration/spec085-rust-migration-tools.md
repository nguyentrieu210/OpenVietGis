# SPEC 085 tools, release and SDK glue: Python to Rust (lane 06-tools, round 2)

The original lane 06 report recorded source ports without compiling or running them. The
current command names below follow [the Rust dispatcher](../../tools/ovg-ops/src/main.rs).
The original Python scripts and the previous toolchain are available in Git history,
including the `checkpoint/pre-legacy-removal-20261203` recovery point. See [SPEC 085](../../specs/085-native-identity-kanidm/spec.md)
for the Rauthy source decision and runtime qualification requirements.

Invocation everywhere: `cargo run --locked -q -p ovg-ops -- <command> [args]` (or the built
`ovg-ops` binary). `ovg-ops` with no arguments prints the command table.

## Native binaries (`tools/ovg-ops`, one subcommand per script)

| Subcommand | Replaces |
|---|---|
| `release-qualify`, `release-assemble`, `image-manifest`, `deploy-observation` | `infra/release/{qualification,image_manifest,deployment_receipt}.py` and the `release-images.yml` heredocs |
| `navigation-smoke` | `infra/navigation/smoke.py` |
| `check-docs`, `check-scope`, `check-architecture`, `check-release-gate`, `check-secret-surfaces`, `check-tenant-timing`, `ci-focus` | `tools/check_*.py`, `tools/ci_focus.py` |
| `check-contracts` | `tools/check_contracts.py` (hand YAML subset + OpenAPI structural validator) |
| `check-self-host-fixture` | `tools/check_self_host_fixture.py` (reqwest; trusts only `--ca-cert`) |
| `run-with-test-database`, `reset-dev`, `seed-identity-e2e`, `smoke-org-chat-sse` | `tools/{run_with_test_database,test_database,reset_dev,seed_identity_e2e,smoke_org_chat_sse}.py` (schema steps call `ovg-migrate`, env `OVG_MIGRATE_BIN`) |
| `retention-dry-run`, `generate-community-qa-fixtures` | `tools/retention_dry_run.py`, `tools/generate_community_qa_fixtures.py` |
| `backup-restore`, `recovery-authority`, `local-candidate-gate`, `release-consolidation` | `tools/{backup_restore,recovery_authority,local_candidate_gate,release_consolidation}.py` |
| `control-kit-audit`, `agent-kit`, `agent-kit-v8i`, `r015-extension-oracle`, `r015-synthetic-drill` | the same-named `tools/*.py` |
| `bench-runner`, `bench-e16-mcp`, `bench-mobile-collect-android`, `bench-mobile-screen-formats` | `tools/benchmark/{rust-platform,mobile}/*.py`. The [E13 fixture and archived reference procedure](../../tools/benchmark/rust-platform/README.md#3-other-tools-in-this-directory) are separate. |
| `spec066-postgis-viewport`, `spec066-qualification-gate`, `cad-relay-serve-test`, `cad-relay-stage-test` | `tools/benchmark/spec066/*.py`, `infra/cad-relay/*-test.py` |

`packages/plugin-sdk/webhook-rust` (crate `ovg-webhook`): `ovg-webhook-worker` and
`ovg-webhook-relay` replace `native_webhook_worker.py` and `webhook_relay.py`;
`infra/prod/openvietgis-webhook@.service.example` now runs the Rust worker.
`tools/ovg-pyjson` is the shared order-preserving JSON type that reproduces CPython
`json.dumps` so artifact bytes, hashes and signed webhook bodies match the Python output.

## Cost note: local `cargo run` versus CI

Scripts that were `python tools/x.py` are now `cargo run --locked -q -p ovg-ops -- <subcommand>`.
On a developer machine the first call compiles `ovg-ops` (and `sqlx`/`reqwest`), which is slow
and CPU-heavy; later calls reuse `target/`. Per the owner policy heavy builds and tests belong
on the VPS or GitHub Actions, not on a workstation: run `cargo test -p ovg-ops` and
`cargo test -p ovg-webhook` there, and use a prebuilt `target/debug/ovg-ops` locally when
available. Every workflow job that calls `cargo run`/`cargo test -p ovg-ops` installs the
pinned toolchain and `rust-cache`; `run-with-test-database` also needs `ovg-migrate`
(`target/debug/ovg-migrate` or `$OVG_MIGRATE_BIN`), which `ci.yml` builds once in `native-api`
and ships in the `native-api-<sha>` artifact (listed in its sha256 file).

## Destructive-database guards and executable overrides

- `dev:reset` / `ovg-ops reset-dev` (and any `downgrade`/`drop` that `ovg-ops` starts) refuse
  unless the owner URL is loopback, on the one dev compose port of its database (`openvietgis`
  and `openvietgis_dev` on 54329, `openvietgis_test` on 54330; the same table as
  `tools/native-dev-runtime.mjs`), has no query parameters at all, and
  `OVG_ALLOW_DESTRUCTIVE_RESET=<database>@<port>` equals the target exactly (for example
  `openvietgis_dev@54329`). `openvietgis` is also the production default name, so an SSH
  tunnel to localhost:5433 is refused even with a matching confirmation. After the check
  `ovg-ops` passes `--allow-destructive <database>` to `ovg-migrate`. When `CI` is `true` or `1`
  the confirmation alone is not enough: `OVG_ALLOW_DESTRUCTIVE_RESET_IN_CI=1` must also be set,
  so a confirmation inherited from a shared runner environment cannot reset a database.
- The schema runner always receives the validated owner URL in
  `OPENVIETGIS_MIGRATION_DATABASE_URL` and the validated `OPENVIETGIS_ENVIRONMENT`, never the
  inherited values, and no `PG*` variables. `PGHOST`, `PGHOSTADDR`, `PGSERVICE`,
  `PGSERVICEFILE` (and `PGPORT` when the URL has no port) make the guards refuse, in the test
  path as well as in reset.
- Local `pnpm db:migrate` (lane 02's `ovg-migrate`) needs `OPENVIETGIS_ENVIRONMENT=development`
  (or `test`); only those two values may fall back to `OPENVIETGIS_DATABASE_URL`.
- `OVG_MIGRATE_BIN`, `OPENVIETGIS_RUST_TEST_BINARY` and `OVG_PSQL_BIN` select executables that
  `ovg-ops` runs. They must be absolute paths (relative ones are refused, also by `bench-runner` and the r015 drill) and must not be
  exported in CI jobs that run untrusted pull-request code. Seed (`seed-identity-e2e`) only
  accepts the compose test cluster: port 54330, `openvietgis_test`.

### Historical Keycloak E2E guard

The former Keycloak command and compose profile are historical. Follow the [current Rauthy
Quickstart](../QUICKSTART.md) for local sign-in.

- `configure-keycloak-e2e-redirect` accepted only `http` URLs on `127.0.0.1`, `localhost` (unbracketed)
  or `[::1]` (bracketed) with a digits-only nonzero port, no userinfo and no wildcard. It also required
  `OVG_ALLOW_KEYCLOAK_REDIRECT_EDIT=<realm>@<host:port>` naming the target exactly (for the
  compose dev Keycloak: `openvietgis@127.0.0.1:18080`), so an ssh tunnel to a loopback port cannot
  silently edit a real client. The command read the admin password from
  `OPENVIETGIS_E2E_KEYCLOAK_ADMIN_PASSWORD` without printing it. The compose dev Keycloak
  (`127.0.0.1:18080` / `localhost:18080`, `infra/dev/compose.identity.yaml`) used its
  documented bootstrap password as a fallback. The Playwright launchers used lane 08's
  `tools/native-dev-runtime.mjs keycloak-redirect` with its own
  defaults and is outside this lane.

## Ignored PostGIS suites: `spec085-postgis-tests`

At `50bd64a24c`, `ovg-ops spec085-postgis-tests` is a manual entry point. It runs the
`#[ignore]`d suites on the migrated `openvietgis_test` database (the same validation, `migrate_up` and guards as
`run-with-test-database`), one `cargo test` child per suite:

```
cargo run --locked -q -p ovg-ops -- spec085-postgis-tests [--only regions,logout_all] [--scratch-url URL] [--allow-missing-fixtures] [--dry-run]
```

Each child is `cargo test --locked -p <package> --test <target> -- --ignored --test-threads=1`
(`-p ovg-storage --test spec085_regions | spec085_project_publish | spec085_features_branches |
spec085_attribute_rebase | spec085_migration_runner | spec085_identity_migration | spec085_logout_all`,
and `-p openvietgis-api-rust --test house_numbering_integration`, and `spec085_rls_inventory`). `OVG085_TEST_*` / `OVG_HN_TEST_*` variables exist only in the child environment:

- `ISOLATED=1`, `RUNTIME_URL` and (house numbering) `ADMIN_URL` are derived from the validated test
  database; values of those names in the caller's environment are dropped.
- Fixture ids (tenants, editors, sessions, cookies, source and schema revision) need seeded rows and are
  forwarded by exact name from the caller's environment. Missing ones are listed by name and fail the run
  unless `--allow-missing-fixtures` skips those suites (a run with nothing runnable still fails).
  Required names: `regions` ORG PROJECT ADMIN ADMIN_SESSION MEMBER LAYER OTHER_ORG OTHER_PROJECT OTHER_ADMIN
  OTHER_ADMIN_SESSION; `features_branches` and `attribute_rebase` ORG PROJECT SOURCE SCHEMA ACTOR_A ACTOR_B
  SESSION_A SESSION_B, with two distinct authorized editors; `attribute_rebase` also needs OUTSIDER and
  OUTSIDER_SESSION for a foreign-tenant user. Each test reads the current content revision via its
  runtime role before seeding edits and checks the pinned schema revision. `project_publish` requires
  ORG PUBLISHER PUBLISHER_SESSION OTHER OTHER_SESSION SOURCE_PROJECT;
  `house_numbering_integration` (prefix `OVG_HN_TEST_`) ORG PROJECT OWNER_COOKIE MEMBER_COOKIE OUTSIDER_COOKIE;
  `identity_migration` and `logout_all` need none.
- `migration_runner` and the round-trip half of `project_publish` downgrade an empty database, so they need
  `--scratch-url`: loopback, port 54330, no query, database `ovg085_scratch_<lowercase/digits/_>`, plus
  `OVG_ALLOW_DESTRUCTIVE_RESET=<scratch db>@54330` (and `OVG_ALLOW_DESTRUCTIVE_RESET_IN_CI=1` when `CI` is set).
  The scratch database must be fresh and empty for every invocation: `rls_inventory` leaves it migrated, so the
  command runs the empty-database suites (`migration_runner`, `project_publish`) first and `rls_inventory` last, and
  refuses to start (via `psql`, `OVG_PSQL_BIN` honoured as in `seed-identity-e2e`) when the scratch database already
  has `alembic_version`. `project_publish` also gets `OWNER_URL` = the owner connection to the migrated test database
  (the same one as `RUNTIME_URL`), not the scratch URL; only its `MIGRATION_URL` is the scratch database.
- The child never inherits `PG*`, other `OVG085_TEST_*`/`OVG_HN_TEST_*` values or the destructive confirmations.

A CI job (not wired; workflows are outside this lane) would run, on the VPS or Actions with the compose
`postgres-test` service up, the fixtures seeded and the binaries prebuilt:
`OVG085_TEST_ORG=... cargo run --locked -q -p ovg-ops -- spec085-postgis-tests --scratch-url ...` with the
confirmation variables above. Heavy build and test work belongs there, not on a workstation.

### E15 and E18 recovery evidence

The current [E18 workflow](../../.github/workflows/e18-ops-safety.yml) rehearses the staging shell
script against disposable PostGIS. The Rust `backup-restore` v4 manifest has a separate restore
path. Its database checks capture the core schema revision and selected table checks. The shell
script also captures the module revision when the module is present.

The opt-in [HN019 recovery drill](../../apps/api-rust/tests/house_numbering_recovery/main.rs) exercises
the Rust backup and restore on a dedicated synthetic Unix/Docker PostGIS fixture. Its [module
witness](../../apps/api-rust/tests/house_numbering_recovery/witness.rs) compares both schema revisions,
scoped row counts, artifact references and file digests across restore. The drill also checks
authority quarantine. Exact-candidate execution evidence for this drill remains open.

## Behaviour differences (documented, not hidden)

- Webhook TLS: bundled Mozilla roots plus any bundle in `SSL_CERT_FILE` / `SSL_CERT_DIR`
  (or `/etc/ssl/certs/ca-certificates.crt` when neither is set), mirroring Python's default
  context for private CAs. IPv6 acceptance equals CPython `is_global` including the IANA
  exceptions in 2001::/23; fec0::/10 is refused (CPython accepts it). Delivery still pins one
  public IPv4.
- `check-architecture`: no full Python grammar. Syntax errors detected: unterminated strings
  and unbalanced/mismatched brackets. It only applies to `apps/api/.../domains/*.py`.
- `check-contracts`: structural OpenAPI validation (required fields, `$ref` resolution, path
  templating, response/parameter/schema shape); not the full OpenAPI meta-schema.
- `check-secret-surfaces`: limited `html_unescape`.
- `bench-runner --spawn-isolated` starts the native API and `ovg-migrate` instead of
  uvicorn/Alembic; `bench-e16-mcp` runs lane 04's `ovg-mcp-bench` (it always measures its own build; set
  `OVG_MCP_BENCH_BASELINE_BIN` to an absolute path of a baseline-built binary, else both labels
  measure the current build and the JSON carries a `note`);
  `bench-mobile-screen-formats` drives `ogr2ogr`/`ogrinfo` (timings not comparable with pyogrio).
- `smoke-org-chat-sse` targets a running native API from env (`OVG_SMOKE_*`); there is no
  native test-world seeding command yet.
- `generate-community-qa-fixtures` regenerates GeoJSON/DXF/manifest/checksums byte-for-byte; the
  committed `.gpkg`/Shapefile ZIP stay pinned (the Python writers embedded the current time).

## Historical Python retention and test map (lane 06 scope)

The following records the original port and its dependencies before source retirement. See
the [current retained-Python inventory](spec085-python-ledger.md) for the surviving interpreter paths.

| Path | Role | Reason | Delete when |
|---|---|---|---|
| `tools/test_database.py`, `tools/reset_dev.py` (its Python test, `tools/tests/test_test_database.py`, was deleted; the Rust copy is the `testdb.rs` unit tests) | Python API test support | imported by `apps/api/tests/**` (conftest, db_admin, 12 integration tests, `unit/test_reset_safety.py`) | the Python API test tree is removed (lanes 01/08); Rust versions: `ovg-ops reset-dev`, `run-with-test-database` |
| `tools/check_contracts.py`, `tools/tests/test_contracts.py` | library for one test | `apps/api/tests/contract/test_identity_tenancy_contracts.py` calls `validate_contracts` | that test is removed; Rust: `ovg-ops check-contracts` |
| `tools/check_secret_surfaces.py`, `tools/tests/test_secret_surfaces.py` | library for one test | `apps/api/tests/integration/identity/test_p2_secret_surfaces.py` imports `scan_text` | that test is removed; Rust: `ovg-ops check-secret-surfaces` |
| `tools/backup_restore.py`, `tools/recovery_authority.py` (+ `tools/tests/test_backup_restore.py`, `test_recovery_authority.py`) | library of the HN019 recovery drill | `modules/house_numbering/tests/recovery/run_recovery.py` imports `tools.backup_restore` (and `backup_restore` imports `recovery_authority`). Only the library has a Rust twin (`ovg-ops backup-restore`, `recovery-authority`); the drill script itself, which seeds through the Python API test fixtures, has none | port the HN019 drill flow (seed through the native API, backup, isolated restore, verify) as an ovg-ops drill or Rust integration test, then delete `run_recovery.py`, both libraries and both tests in one commit; the test map below is the evidence |
| `tools/benchmark/rust-platform/benchmark_runner.py` | library oracle | imported by 30 `tests/rust-parity/*.py` (seed, Alembic, load) and parsed by `infra/rust-platform/tests/test_safety.py` | the parity tests are pinned to the archived ref or removed (lane 08) |
| `tools/smoke_qgis_native.py`, `tools/tests/test_managed_*`, `test_qgis_*` | QGIS host binding | mandatory exception: the QGIS plugin API is Python | never, unless QGIS offers a non-Python binding |
| `tools/migrate_official_modules.py` | module migration | lane 02 owns it | lane 02 |
| `tools/__init__.py` | package marker | the retained modules above import `tools.*` | the last of them is removed |

The lane 06 E18 safety job was configured to run the two staging backup command tests in
`infra/rust-platform/tests/staging_backup_restore.rs`. They check the original
five unsafe input combinations and a database-name collision with synthetic
`docker` and `df` commands. The Python URL guard test stays with the legacy
benchmark callers. The job also defined a separate PostGIS rehearsal for the
staging shell script.

### Test map for the backup/recovery pair (ready for deletion once `run_recovery.py` retires)

Python test (`tools/tests/`) -> Rust test (`tools/ovg-ops/src/`). Each Rust test mirrors the Python case and its error phrases (spot-checked for the first eight backup tests: File exists, corrupt, missing, symbolic links, Unsafe, Missing CAD document table, isolated instance, unsupported backup, Quiesce); no Python case lacks a Rust twin, so no test needed writing.

| Python (`test_backup_restore.py`, 10) | Rust (`backup_restore.rs`, 11) |
|---|---|
| `test_verified_artifact_copy_and_tamper` | `verified_artifact_copy_and_tamper` |
| `test_reject_symlink_and_traversal` | `reject_symlink_and_traversal` |
| `test_inventory_includes_immutable_cad_versions` | `inventory_includes_immutable_cad_versions` |
| `test_required_database_reference_cannot_be_missing` | `required_database_reference_cannot_be_missing` |
| `test_restore_rejects_old_manifest_and_requires_isolation` | `restore_rejects_old_manifest_and_requires_isolation` |
| `test_backup_requires_consistency_attestation` | `backup_requires_consistency_attestation` |
| `test_completion_marker_is_atomic_and_never_overwritten` | `completion_marker_is_atomic_and_never_overwritten` |
| `test_v4_restore_preflight_fails_before_creation` | `v4_restore_preflight_fails_before_creation` |
| `test_private_independent_key_required` | `private_independent_key_required` |
| `test_authenticated_manifest_roundtrip_and_exact_dump_bytes` | `authenticated_manifest_roundtrip_and_exact_dump_bytes` |
| (none) | `duplicate_members_and_hmac_vector` (added) |

| Python (`test_recovery_authority.py`, 7) | Rust (`recovery.rs`, 8) |
|---|---|
| `test_default_is_deny_all` | `default_is_deny_all` |
| `test_only_unchanged_human_authority_retained` | `only_unchanged_human_authority_retained` |
| `test_changed_or_revoked_scope_does_not_preserve_access` | `changed_or_revoked_scope_does_not_preserve_access` |
| `test_missing_or_changed_identity_denied` | `missing_or_changed_identity_denied` |
| `test_current_only_grant_or_user_not_imported` | `current_only_grant_or_user_not_imported` |
| `test_changed_or_missing_gis_policy_quarantines_all` | `changed_or_missing_gis_policy_quarantines_all` |
| `test_duplicate_invalid_ids_fail_closed` | `duplicate_invalid_ids_fail_closed` |
| (none) | `uuid_forms_normalise_like_python` (added) |

Still imported, so kept: `tools/check_contracts.py` (`apps/api/tests/contract/test_identity_tenancy_contracts.py`), `tools/check_secret_surfaces.py` (`apps/api/tests/integration/identity/test_p2_secret_surfaces.py`), `tools/test_database.py` (`apps/api/tests/conftest.py`, a fixture and 9 integration tests; also named in `e06-e08-retention.yml` path filters), `tools/reset_dev.py` (`tools/test_database.py`, `apps/api/tests/unit/test_reset_safety.py`), `tools/migrate_official_modules.py` (`package.json` `db:migrate:alembic`, hybrid compose). All of them go when the FastAPI test tree retires.

## Shared-file edits for the coordinator

- Root `Cargo.toml` members unchanged: `tools/ovg-ops`, `tools/ovg-pyjson`,
  `packages/plugin-sdk/webhook-rust`.
- `Cargo.lock`: the `ovg-ops` entry gains `base64, chrono, hmac, libc, ovg-sync, reqwest,
  serde_json, sha1, sha2, sqlx, tokio, uuid` (all already locked, one version each);
  `ovg-webhook` unchanged. Regenerate with `cargo metadata --locked` on CI and reconcile.
- Workflows edited (command substitution only, no trigger/policy change): see the lane report.
