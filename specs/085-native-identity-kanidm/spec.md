# SPEC 085 — OpenVietGIS Rust-native Identity & Kanidm
**Status:** Active requirement; implementation and production cutover NOT VERIFIED.  
**Frontend companion:** SPEC 084. **Candidate PR:** #160 (Kanidm), based on main e58dc615.  
**Scope:** Replace Keycloak as the *running identity provider* only after full functional, data and security parity is verified. This specification does not assert that Keycloak has been removed.

## 1. Authoritative identity architecture
- Kanidm provides OIDC identity, login, user account/profile, credential and passkey lifecycle. Rust API/MCP enforce trusted issuer, issuer+subject mapping, audience, expiry, signature and tenant/project authorization; no frontend-only access control.
- Maintain the existing internal user ID, organization/membership, audit references, project ownership, service principals and durable data identities. Never derive authorization from an email address alone.
- Web and Desktop Studio use the same stable login/session contract and browser-safe authorization-code + PKCE, state/nonce, strict redirect/origin allowlist, session rotation, CSRF and logout; Mobile uses native OIDC handoff where supported. Never expose identity secrets in Web bundles.
- Define one canonical contract under `contracts/openapi/auth-session-api.yaml` and one provider abstraction. Rust API, MCP token verifier, Desktop IPC/browser, client SDK and Flutter SDK must consume the intended contract without duplicating authorization logic.
- Google/Microsoft login, account linking/unlinking, password/passkey recovery, profile and email changes, account suspension, multi-device logout, and administrative provisioning require explicit acceptance. Provider availability and limitations must be accurately exposed in UI.

## 2. Migration and cutover
- Inventory actual Keycloak users, issuer/subject mapping, credentials, clients, groups/roles, service accounts, callbacks and resource permissions; distinguish portable data from password/passkey credentials that cannot be transplanted.
- Perform reversible, audited ID linking/migration with collision prevention, dry-run, migration counts, explicit user reauthentication where required and no silent creation of duplicate internal users.
- Prepare Kanidm HTTPS canonical issuer, DNS, certificates, external IdP registration, secrets, health checks and recovery. Migrate Rust API/MCP/Frontend/SDK one boundary at a time using a verified candidate.
- Do not remove Keycloak binaries, configurations, volumes, secrets or production DNS until real Kanidm sign-in, logout, session refresh, account administration, Google/Microsoft SSO, token verification, permissions and cross-tenant negative tests all pass and rollback is proven.
- After successful independent end-to-end qualification and authorized cutover, remove Keycloak runtime dependencies and dead config; retain immutable evidence and backup/rollback according to the approved retention policy.

## 3. Completion and evidence
- Verify sign-in, denied login, session expiry/refresh, logout, password change, passkey, recoverability, profile, account linking, Google and Microsoft providers, admin authorization and subject continuity on real configured HTTPS host (mock-only evidence is insufficient).
- Verify Rust API/MCP, Web, packaged Desktop and supported Mobile; tenant isolation, issuer pinning, CSRF, revoked/expired tokens, redirect abuse, duplicate subject and session invalidation.
- Produce evidence for exact SHA/host, migration dry-run counts, immutable receipt, backup/restore and rollback. Distinguish source implemented, focused tests, real integrated tests and production cutover.
- Any unfinished provider integration, migration, native host or authorization test is a blocker to claiming **Keycloak fully replaced**.
- Follow Constitution and AGENTS.md. This SPEC is WHAT/WHY only; do not generate plan/tasks/checklist/CI merely from this request.
