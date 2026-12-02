# SPEC 085 Part A — Issuer/subject migration, link-only sign-in, multi-device logout

Baseline: main 9303412e (PR #165). Governing: SPEC 085 Part A §1–3, AGENTS.md identity migration rules. Source and tooling for a reviewed migration. This is not evidence that any user was migrated, that Kanidm replaced Keycloak, or that cutover is qualified.

## Problem closed

Both login implementations (Rust `complete_oidc_login`, shared by Web, Desktop, Mobile and the Kanidm headless `finalize`; retained Python `IdentityService.login`, which the in-repo production and hybrid gateways route `/auth/*` to) created a new internal user for any unknown issuer/subject. Switching the sign-in issuer would silently duplicate every account and orphan its memberships, grants, audit and ownership.

## Behavior

- `OPENVIETGIS_OIDC_PROVIDERS.<key>.require_existing_link` (default `false`: existing behavior unchanged). Enforced identically by the Rust API and the retained Python API. When set on any provider whose issuer equals the verified token issuer, an unlinked issuer/subject gets the existing 400 callback error `external identity is not linked to an existing account`; no user, link or session is created. `/auth/providers` adds `existing_accounts_only: true` for such providers (both implementations; additive contract field). Rolling back to a binary older than this change silently disables the gate.
- `openvietgis-api-rust --identity-migration plan <mapping.json>`: read-only dry run. Input `{source_issuer, target_issuer, mappings:[{source_subject, target_subject}]}`, 1–10 000 entries, distinct HTTPS issuers. The operator supplies the mapping (for example Keycloak user ID → Kanidm account UUID); the tool never matches by email. Output: counts, planned links (with the source link's display-name/email snapshots as review evidence only), findings, unmapped accounts, and a `plan_digest` bound to the decision and the database state it was computed on.
- Blocking findings (nothing written): duplicate source or target subject in the file, unknown source subject, target subject already linked to another internal user (would merge accounts), user already holding a target-issuer link, one user mapped to two targets, inactive user (rollback could not remove its link).
- `apply <mapping.json> <operator-user-id> <plan-digest>`: one transaction. Re-plans with source/target rows `FOR SHARE`, refuses unless ready and equal to the reviewed digest (a mismatch never prints the new digest), inserts only new `identity_links` rows for existing users, aborts on `ON CONFLICT` or if any migrated user ends up with two target-issuer links, and writes one audit event per link plus a batch event attributed to the operator, with execution context (input SHA-256, OS user, host). Prints a receipt. Re-running the same mapping is a no-op.
- `rollback <receipt.json> <operator-user-id>`: receipt issuers must be valid and distinct. Removes only links whose ID, user, target issuer and subject still match, and only while the user still holds a source-issuer link, through the existing `identity.unlink_identity` function. The FK cascade ends browser sessions issued through those links and invalidates grants and native credentials derived from those sessions when the native identity candidate schema is installed. Reports `not_found`, `source_link_missing` and `user_inactive` separately, and exits non-zero unless complete. Audited per link.
- Uses `OPENVIETGIS_DATABASE_URL` (or `DATABASE_URL`) with the restricted runtime role. No schema migration, no new table; Keycloak data, configuration and sessions are not read or modified.

Limitations:
- The operator user ID is self-declared. The audit also records OS user, host and input digest, but there is no platform-admin role check because no such role exists.
- A self-service link committed in the instant between apply's final check and commit can still give one user two target-issuer links. The existing link flow allows this today; the MCP verifier then fails closed for that user.
- Existing native identity candidate databases must apply [the candidate schema upgrade](../../contracts/mobile/mobile-identity-candidate-upgrade.sql) as the database owner before migration or self-service unlink. The previous foreign keys block removal when a browser session has pending grants or native sessions. Fresh candidate databases get the cascade from [the candidate schema](../../contracts/mobile/mobile-identity-candidate.sql). Both paths use the existing restricted unlink function.
- Not yet implemented: comparing the verified email on the first sign-in through a migrated link against the source snapshot (suggested by review). Mapping correctness rests on operator review of the plan.

## Multi-device logout (Part A §1)

`POST /auth/logout-all` (contract `logoutAllSessions`, SDK `logoutAllSessions`, generated types from openapi-typescript 7.13.0, additive). Same CSRF check and cookie clearing as `/auth/logout`. Revokes every unrevoked browser session of the caller. Desktop/Mobile native sessions are only accepted through an unrevoked parent browser session, so they stop working too. Writes one platform audit event `identity.sessions_revoked`. It does not end the identity-provider SSO session, does not revoke QGIS/connector pairing credentials or service principals, and does not delete Standalone data or encrypted Managed stores. Served by the Rust API only. It is reachable in the Rust release topology (`infra/release/docker-compose.rust.yml`, where the Rust binary is the sole `api` service). The hybrid staging gateway (`infra/rust-platform/hybrid-gateway.conf`) and the legacy `infra/prod/nginx.conf` route `/auth/*` to FastAPI, which has no such route; there it returns 404. Gateway routing is a deployment decision and was not changed.

## Intended cutover order (owner-controlled; not performed)

1. Provision Kanidm accounts and export the operator mapping.
2. Set `require_existing_link: true` on the Kanidm provider.
3. Run `plan`, review counts, findings and snapshots, then `apply` with the reviewed digest. Keep the receipt.
4. Users reauthenticate through Kanidm and resolve to their existing internal user.
5. Unmapped accounts stay on Keycloak or use the existing self-service link flow.

Native offline leases are bound to the OpenVietGIS server origin and the canonical internal user ID, not the upstream issuer, so they keep that identity and revalidate through the existing fenced recovery.

## Evidence

Windows, Rust 1.85.1 MSVC, locked offline; Python 3.13 via uv.

| Check | Result |
|---|---|
| `cargo test -p ovg-storage --lib` | 73 passed (5 identity_migration) |
| `cargo test -p openvietgis-api-rust --lib` | 192 passed (includes provider-listing test) |
| `pytest tests/unit/identity` | 35 passed |
| ruff check/format, mypy on changed Python | clean |

The ignored real-database tests ran against a disposable local PostgreSQL 16.2, migrated with the repository's Alembic revisions 0001→0003a (identity, tenant RLS, runtime role, unlink function; owner-approved, scratch data directory, loopback only), and executed as `openvietgis_runtime` (neither superuser nor BYPASSRLS):
- `cargo test -p ovg-storage --test spec085_identity_migration --test spec085_logout_all -- --ignored`: 3 passed, 0 failed.
- Scenarios covered:
  - blocked collision with an auto-provisioned duplicate
  - inactive user blocked
  - digest mismatch
  - apply creates no users
  - same internal user via the new issuer, while the old issuer keeps working
  - unknown subject refused
  - idempotent re-plan
  - rollback ending the migrated session
  - rollback refusing when the source link is gone
  - forged receipt rejected
  - repeat rollback
  - logout-all revoking both sessions of the caller and none of another user's
- Owner-role check of `audit.audit_events` after the run: one `identity.migration_batch`, two `identity.migration_link`, two `identity.migration_unlink` and one `identity.sessions_revoked`, all platform-level and attributed to the human actor.

Not verified:
- Later migrations (0004+) on that database; the tests exercise only the identity, audit and unlink objects, which later revisions do not alter.
- Real Kanidm or Keycloak exports, and any HTTPS host or gateway.
- Desktop/Mobile clients, offline lease transition, Google/Microsoft providers, production counts.
- Python login through the HTTP callback; only the service is unit-tested.
