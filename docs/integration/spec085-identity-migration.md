# SPEC 085 Part A — Issuer/subject migration, link-only sign-in, multi-device logout

The current Rust API sign-in provider is Rauthy. The migration and rollback tools operate on reviewed issuer and subject mappings. Production cutover follows the acceptance requirements in SPEC 085 Part A.

## Problem closed

Ordinary OIDC registration creates an internal user for an unknown issuer and subject. During a provider migration, link-only sign-in denies unmapped accounts so an issuer change cannot silently duplicate users or detach them from their memberships, grants, audit history and ownership.

## Behavior

- Set `OPENVIETGIS_OIDC_PROVIDERS.rauthy.require_existing_link` to `true` for a migration. With the gate enabled, the Rust API returns a 400 callback error for an unlinked issuer and subject before creating a user, link or session. `/auth/providers` advertises `existing_accounts_only: true`. The default `false` retains ordinary registration.
- `openvietgis-api-rust --identity-migration plan <mapping.json>`: read-only dry run. Input `{source_issuer, target_issuer, mappings:[{source_subject, target_subject}]}`, 1–10 000 entries, distinct HTTPS issuers. The operator supplies the verified source-to-Rauthy subject mapping. The tool uses issuer and subject as identity. The plan returns counts, planned links with source name and email snapshots for review, findings, unmapped accounts, and a digest bound to the decision and database state.
- Blocking findings (nothing written): duplicate source or target subject in the file, unknown source subject, target subject already linked to another internal user (would merge accounts), user already holding a target-issuer link, one user mapped to two targets, inactive user (rollback could not remove its link).
- `apply <mapping.json> <operator-user-id> <plan-digest>`: one transaction. Re-plans with source/target rows `FOR SHARE`, refuses unless ready and equal to the reviewed digest (a mismatch never prints the new digest), inserts only new `identity_links` rows for existing users, aborts on `ON CONFLICT` or if any migrated user ends up with two target-issuer links, and writes one audit event per link plus a batch event attributed to the operator, with execution context (input SHA-256, OS user, host). Prints a receipt. Re-running the same mapping is a no-op.
- `rollback <receipt.json> <operator-user-id>`: receipt issuers must be valid and distinct. Removes only links whose ID, user, target issuer and subject still match, and only while the user still holds a source-issuer link, through the existing `identity.unlink_identity` function. The FK cascade ends browser sessions issued through those links. Reports `not_found`, `source_link_missing` and `user_inactive` separately, and exits non-zero unless complete. Audited per link.
- `retire-sessions <receipt.json> <operator-user-id> [--apply]` (cutover only): without `--apply` it previews the counts (same statements, rolled back, nothing written) and may run before the cutover. `--apply` is refused unless the `OPENVIETGIS_OIDC_PROVIDERS` it runs with contains the receipt's target issuer and no longer the source; then one audited transaction revokes every browser session signed in through the receipt's source issuer, every Desktop/Mobile session minted from one and every unused native grant. Links and internal user IDs stay, so `rollback` still works; affected users sign in again through the target issuer. Revocation is not reversible.
- Uses `OPENVIETGIS_DATABASE_URL` (or `DATABASE_URL`) with the restricted runtime role. No schema change; Keycloak data and configuration are not read or modified.

Limitations:
- The operator user ID is self-declared. The audit also records OS user, host and input digest, but there is no platform-admin role check because no such role exists.
- A self-service link committed in the instant between apply's final check and commit can still give one user two target-issuer links. The existing link flow allows this today; the MCP verifier then fails closed for that user.
- Native identity tables are migration `0077_native_identity` (the reviewed candidate in its final lifecycle shape: unlink discards grants and detaches and revokes native sessions; native rows also cascade with their user). On a database where that candidate SQL was hand-applied (with or without its lifecycle upgrade) it checks the exact column shape, nullability, keys, owner (the identity owner), and the absence of rules, row security, inheritance, extra triggers and checks or foreign keys other than the candidate's; it then adopts the tables in place with their rows, normalizes the checks, relationships and trigger, and removes every privilege except the owner's and the runtime's SELECT/INSERT/UPDATE (no DELETE). Any other pre-existing shape is refused. Back up those tables first (`pg_dump -t 'identity.mobile_*'`): downgrade drops native credentials, including rows adopted from before 0077, so every Desktop/Mobile client signs in again. The [candidate SQL](../../contracts/mobile/mobile-identity-candidate-lifecycle-upgrade.sql) is kept for history.
- Browser sessions are not checked against `OPENVIETGIS_OIDC_PROVIDERS` on each request (native credentials are). Between removing the source provider and `retire-sessions --apply`, the source issuer's browser sessions keep working up to their TTL, so run step 5 immediately.
- Not yet implemented: comparing the verified email on the first sign-in through a migrated link against the source snapshot (suggested by review). Mapping correctness rests on operator review of the plan.

## Multi-device logout (Part A §1)

`POST /auth/logout-all` (contract and SDK `logoutAllSessions`) uses the same CSRF check and cookie clearing as `/auth/logout`. The Rust API revokes every browser session of the caller and writes an `identity.sessions_revoked` audit event. Desktop and Mobile require an active parent Web session, so their derived credentials also lose access. Rauthy SSO, connector pairings, service principals and protected local stores have separate lifecycles.

## Rauthy cutover order

1. Retain the source identity configuration and the previous application artifact for rollback. Provision the Rauthy accounts and export the verified source and target subjects.
2. Set `require_existing_link: true` on the Rauthy provider.
3. Run `plan`, review counts, findings and snapshots, then `apply` with the reviewed digest. Keep the receipt.
4. Users reauthenticate through Rauthy and resolve to their existing internal user. Verify project access and the denial of an unmapped account.
5. Run `retire-sessions` with the receipt to preview the counts (allowed before the cutover), remove the source provider from `OPENVIETGIS_OIDC_PROVIDERS`, then immediately rerun it with `--apply`; keep both JSON reports. Run this before any rollback to an application build older than the native issuer check, which would otherwise accept the old issuer's native sessions again.
6. If rollback is required, use the reviewed receipt to revoke access derived from the target links. Restore the previously qualified application artifact and source provider configuration to resume source sign-in.

Native credentials are trusted only while their parent browser session came through an issuer in `OPENVIETGIS_OIDC_PROVIDERS`: grant, exchange, refresh, authentication and lease signing all check it, so removing the source issuer from the configuration ends its Desktop/Mobile access at once (fail closed), and step 5 makes that durable. Native offline leases are bound to the OpenVietGIS server origin and the canonical internal user ID; a lease already issued stays valid offline only until its bounded expiry and must revalidate through the fenced recovery, which refuses a retired-issuer session.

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

## Qualification on disposable infrastructure — 2026-12-06

GitHub Actions only; real Rauthy and a disposable PostGIS, no shared or live data, no flags enabled by default.

| Run | SHA | Result |
|---|---|---|
| 47667607857 `rauthy-migration-trial.yml` | `bfbf1a9a` | Rauthy rehearsal passed; native Desktop/Mobile trial 71 checks against the real API binary; `spec085_identity_migration` 5 and `spec085_logout_all` 1 passed (serial); `spec085_native_identity_schema`, migration runner and RLS inventory passed |
| 47667611000 `spec073-wave4-identity.yml` | `bfbf1a9a` | mobile identity unit, contract baseline, HTTP and PostgreSQL tests with 0077 applied passed |
| 47667622833 `spec074-wave4-managed.yml` | `bfbf1a9a` | managed host on Windows, Ubuntu, macOS, including the refresh-token revoke tests |
| 47667619223 `spec073-wave4-sdk.yml` | `bfbf1a9a` | Dart SDK, including revoke by refresh token |
| 47667615167 `spec073-wave1-flutter.yml` | `bfbf1a9a` | 46 Flutter tests, including one in-place refresh for concurrent reads and a refused refresh ending and revoking the session |
| 47667627140 `rust-platform.yml` | `bfbf1a9a` | format, clippy `-D warnings`, tests, architecture isolation and cargo audit |

The native trial covers PKCE (a wrong verifier burns the code), browser-origin and audience refusal, grant replay, issuer/audience binding, refresh rotation and reuse detection, access and idle expiry, revoke by access token and by refresh token, cross-tenant 404s, a retired issuer failing closed for every native operation, and logout everywhere. The schema test covers refusal of unknown shapes, rules, extra triggers, row security, relaxed NOT NULL, an extra check and an extra foreign key, adoption of both candidate shapes with grant normalization, the fresh shape, parent lifecycle, downgrade and re-upgrade.

Not verified: an HTTPS host or gateway; packaged Desktop or Mobile on a device (OS keystore, verified App Links/AASA); Google/Microsoft, passkey or MFA through Rauthy; live account migration or cutover; production counts. Browser sessions are still not pinned to configured issuers (see the limitation above).
