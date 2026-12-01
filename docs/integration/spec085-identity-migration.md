# SPEC 085 Part A — Issuer/subject migration and link-only sign-in

Baseline: main 9303412e (PR #165). Governing: SPEC 085 Part A §1–3, AGENTS.md identity migration rules. This is source and tooling for a reviewed migration, not evidence that any user was migrated, that Kanidm replaced Keycloak, or that cutover is qualified.

## Problem closed

`complete_oidc_login` (the only path that creates `identity.users`, shared by Web, Desktop and Mobile sign-in, including Kanidm `finalize`) created a new internal user for any unknown issuer/subject. Switching the sign-in issuer would therefore silently duplicate every existing account and orphan its memberships, grants, audit and ownership.

## Behavior

- `OPENVIETGIS_OIDC_PROVIDERS.<key>.require_existing_link` (default `false`, existing behavior unchanged). When `true`, the Rust login refuses an unlinked issuer/subject with the existing 400 callback error (`external identity is not linked to an existing account`) instead of creating a user. The retained Python API ignores this field (Pydantic `extra=ignore`); it is enforced only on the Rust login path.
- `openvietgis-api-rust --identity-migration plan <mapping.json>`: read-only dry run. Input `{source_issuer, target_issuer, mappings:[{source_subject, target_subject}]}`, 1–10 000 entries, HTTPS issuers that differ. The mapping is supplied by the operator (e.g. Keycloak user ID → Kanidm account UUID); the tool never matches by email. Output: counts (source links, mappings, to link, already linked, inactive users, unmapped source links, blocking findings), the planned links, findings and unmapped accounts, and a `plan_digest` over the decision and the database state it was made on.
- Blocking findings (no writes): duplicate source/target subject in the file, unknown source subject, target subject already linked to a different internal user (would merge accounts), user already holding another target-issuer link, one user mapped to two targets. Inactive users are linked but reported; login keeps rejecting them.
- `apply <mapping.json> <operator-user-id> <plan-digest>`: one transaction. Re-plans with source/target rows locked `FOR SHARE`, refuses unless ready and the digest equals the reviewed one, inserts only new `identity_links` rows pointing at the existing user (no user rows, no change to source-issuer links, `ON CONFLICT` → abort if a concurrent sign-in took a subject), and writes one audit event per link plus a batch event attributed to the operator (an existing active user). Prints a receipt with link IDs. Re-running the same mapping is a no-op (`already_linked`).
- `rollback <receipt.json> <operator-user-id>`: removes only links whose ID, user, target issuer and subject still match the receipt, through the existing `identity.unlink_identity` function (keeps its last-identity guard); the existing FK cascade ends sessions issued through those links. Audited per link; repeat is a no-op.
- Uses `DATABASE_URL` with the restricted runtime role. No schema migration, no new table, no Keycloak data, configuration or session is read or modified.

Limitation: where the reviewed native identity candidate schema (`contracts/mobile/mobile-identity-candidate.sql`) is installed, `mobile_sessions.web_session_id` has no `ON DELETE` action. Rolling back a link whose browser session already issued a Desktop/Mobile session therefore aborts the whole rollback transaction (nothing partial). The existing self-service unlink has the same limitation.

## Multi-device logout (Part A §1)

`POST /auth/logout-all` (contract `logoutAllSessions` in `contracts/openapi/auth-session-api.yaml`, SDK `logoutAllSessions`, generated types regenerated with openapi-typescript 7.13.0, additive diff only). Same CSRF check and cookie clearing as `/auth/logout`. Revokes every unrevoked `identity.web_sessions` row of the caller and, only when the native candidate table exists, every `identity.mobile_sessions` row; native sessions are in any case valid only while their parent browser session is unrevoked. One platform-level audit event `identity.sessions_revoked` with the counts. Does not end the identity-provider session and does not delete Standalone data or encrypted Managed stores. Real-database test: `crates/ovg-storage/tests/spec085_logout_all.rs` (ignored by default; compiled, not yet executed).

## Intended cutover order (owner-controlled; not performed)

1. Provision Kanidm accounts; export the operator mapping. 2. Configure the Kanidm provider with `require_existing_link: true`. 3. `plan`, review counts/findings, `apply` with the reviewed digest, keep the receipt. 4. Users reauthenticate through Kanidm and resolve to their existing internal user. 5. Unmapped accounts stay on Keycloak or are linked through the existing self-service link flow. Offline leases/replicas issued under the old issuer are not reused (AGENTS.md); they revalidate through the existing fenced recovery.

## Evidence

Windows, Rust 1.85.1 MSVC, locked offline:
- `cargo test --locked --offline -p ovg-storage --lib identity_migration`: 4 passed (planning, idempotency/digest, all blocking classes without partial plan, input validation).
- `cargo check --locked --offline -p openvietgis-api-rust`: passed; only pre-existing warnings.
- `crates/ovg-storage/tests/spec085_identity_migration.rs` (ignored by default): real-database scenario through the actual login path — blocked collision, digest mismatch, apply without new users, same internal user via the new issuer, old issuer still working, unknown subject refused, idempotent re-plan, rollback ending the new session, repeat rollback. Compiled; **not yet executed** (see below).

Not verified: execution of the integration test on a migrated PostgreSQL, real Kanidm/Keycloak exports, any HTTPS host, Desktop/Mobile clients, offline lease transition, Google/Microsoft providers, production counts. Run the integration test only on a disposable migrated database: `OVG085_TEST_ISOLATED=1 OVG085_TEST_RUNTIME_URL=postgres://openvietgis_runtime:...@host/db cargo test --locked -p ovg-storage --test spec085_identity_migration -- --ignored`.
