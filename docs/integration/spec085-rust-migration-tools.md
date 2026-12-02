# SPEC 085 tools, release and SDK glue: Python to Rust (lane 06-tools)

Status: all code below is UNVERIFIED. Nothing was compiled or run (no cargo, no network,
no database, no containers). Python scripts, workflows and the systemd unit are unchanged;
the Rust binaries are added beside them as candidates. Nothing here approves a release.

## Native binaries

| Python | Rust | Crate |
|---|---|---|
| `infra/release/qualification.py` | `ovg-ops release-qualify` | `tools/ovg-ops` |
| inline heredoc in `release-images.yml` | `ovg-ops release-assemble` | `tools/ovg-ops` |
| `infra/release/image_manifest.py` | `ovg-ops image-manifest` | `tools/ovg-ops` |
| `infra/release/deployment_receipt.py` | `ovg-ops deploy-observation` | `tools/ovg-ops` |
| `tools/check_docs.py`, `check_scope.py`, `check_architecture.py` | `ovg-ops check-docs / check-scope / check-architecture` | `tools/ovg-ops` |
| `tools/check_secret_surfaces.py` | `ovg-ops check-secret-surfaces` | `tools/ovg-ops` |
| `tools/check_tenant_timing.py` | `ovg-ops check-tenant-timing` | `tools/ovg-ops` |
| `tools/check_release_gate.py` | `ovg-ops check-release-gate` | `tools/ovg-ops` |
| `tools/ci_focus.py` | `ovg-ops ci-focus` | `tools/ovg-ops` |
| `infra/navigation/smoke.py` | `ovg-ops navigation-smoke` | `tools/ovg-ops` |
| `packages/plugin-sdk/native_webhook_worker.py` | `ovg-webhook-worker` | `packages/plugin-sdk/webhook-rust` |
| `packages/plugin-sdk/webhook_relay.py` | `ovg-webhook-relay` | `packages/plugin-sdk/webhook-rust` |

`tools/ovg-pyjson` is the shared order-preserving JSON type that reproduces CPython
`json.dumps` (indent 2, `ensure_ascii`, compact sorted separators, float repr) so artifact
bytes, hashes and signed webhook bodies match the Python output.

## Parity requirements (to verify before any caller switch)

1. Run each Rust command and its Python original on the same inputs; stdout, exit code and
   every written artifact must be byte-identical (`cmp`). Usage errors exit 2.
2. Webhook: the same journal page and secret must give an identical signed body and
   `X-OVG-Signature`; the SQLite state files must be interchangeable (tables `native_state`,
   `native_queue`, `relay_state`, `relay_queue`).
3. `cargo test -p ovg-pyjson -p ovg-ops -p ovg-webhook` on Draft CI, and `cargo fmt`/`clippy`.
4. Only after 1-3: switch callers (workflow steps, `ExecStart` in
   `infra/prod/openvietgis-webhook-rust@.service.example`) in a reviewed change.

## Known behaviour differences

- Webhook TLS uses the bundled Mozilla roots (reqwest `rustls-tls`), not the OS trust store.
  A receiver behind a private CA will fail; Python accepted it if the OS trusted the CA.
- `check-architecture` uses a small import tokenizer instead of `ast`; only unterminated
  strings are detected as syntax errors (marked `shortcut:` in code).
- `check-secret-surfaces` uses a limited `html_unescape`.
- IPv6 destinations are accepted only inside `2000::/3` minus special blocks (stricter than
  CPython); delivery still pins one public IPv4.

## Callers left unchanged

`.github/workflows/*.yml` (Python steps), `infra/prod/openvietgis-webhook@.service.example`,
and every Python test under `tools/tests` and `packages/plugin-sdk`.

## Not converted, with reason

- `tools/check_contracts.py`: needs an OpenAPI validator crate that is not in the lockfile.
- `infra/.../check_self_host_fixture.py`: needs a TLS client with a custom CA.
- `run_with_test_database`, `test_database`, `reset_dev`, `seed_identity_e2e`,
  `migrate_official_modules`: Alembic/SQLAlchemy/database, owned by the backend lane.
- `smoke_qgis_native`, `spike_r029_*`: QGIS Python binding is the mandated exception.
- Not yet classified or ported: `backup_restore`, `recovery_authority`, `product_inventory`,
  `engine_inventory`, `control_kit_audit`, `local_candidate_gate`, `release_consolidation`,
  `r015_*`, `generate_community_qa_fixtures`, `configure_keycloak_e2e_redirect`,
  `agent_kit*`, `retention_dry_run`, cad-relay and benchmark scripts.

## Shared-file edits for the coordinator

- Root `Cargo.toml` members: `tools/ovg-ops`, `tools/ovg-pyjson`,
  `packages/plugin-sdk/webhook-rust`.
- `Cargo.lock`: hand-added entries for `ovg-ops`, `ovg-pyjson`, `ovg-webhook` using only
  crates already locked. Regenerate with `cargo metadata --locked` on CI and reconcile.
