# SPEC 085 R2 — Independent attribute rebase, candidate v1

Scope: the Revision & Conflict group, not the full SPEC 085. Governing requirements: [SPEC 085 Revision 2](../../specs/085-native-identity-kanidm/spec.md), especially 05A, 06, 06A and 09A; inherited SPEC 064/073/074/083. Starting source: 670366d25141fe5e852a3bd7501e06e9eab053e6.

## Contract and safety boundary

- Existing POST /api/v1/organizations/{organization_id}/projects/{project_id}/sources/{source_id}/changesets remains strict by default, with its existing request/receipt/error contract.
- Development candidate only: build the Rust API with Cargo feature `spec085-rebase-candidate` and submit explicit `"rebase_policy":"independent-attributes-v1"` in the existing body. Default builds reject that field. The SDK type permits an explicit opt-in; no host capability is advertised and no production gateway is changed.
- v1 covers authenticated unrestricted human Web editors, native WGS84 sources, 1–32 attribute-only updates with complete stable field-ID maps, explicit content/schema pins and at most 32 KiB per submitted field map. No geometry edits, create/delete, scoped accounts, native-managed or service credentials, or combining this profile with prevent_overlap. Legacy operations remain unaffected.
- The original request (including the policy and original base) is bound to the persisted audit digest before any effective operation is computed. Same operation ID + same original payload replays the stored receipt; different payload/policy conflicts. Unknown operation outcomes use the existing receipt rules, not automatic replacement. Effective committed base is the locked current source revision; audit metadata retains the original submitted base and policy.
- Under the existing changeset source write lock, verify a continuous opaque revision chain (max 128 links), catalog continuity, audit-pinned schema, complete journal counts and ordinal bounds. Read only targeted feature snapshots, bounded to 256 entries and 32 KiB per historical attribute map. Target create/delete or intervening target geometry changes block. Compare continuous historical snapshots with the current row. Incomplete/unprovable history blocks.
- Canonical field-map merge in ovg-core keeps independent edits and accepts convergent same values, distinguishes explicit null from missing fields, and reports conflicting fields without partial apply. All effective edits use the existing commit transaction, typed validation, relation checks, feature leases, history, outbox and receipt; no second write path. Existing project/source locks and a fresh web session check are retained; broader concurrent revoke/expiry, ACL and native lease behavior still requires integration qualification.
- New errors: REBASE_PROFILE_FORBIDDEN (403), REBASE_PROFILE_UNSUPPORTED / REBASE_COMPLETE_SNAPSHOT_REQUIRED (422), REBASE_HISTORY_UNAVAILABLE / FEATURE_REBASE_CONFLICT (409). Existing OPERATION_ID_CONFLICT, STALE_SCHEMA_REVISION, FEATURE_LOCKED, RELATION_CONSTRAINT and NO_MATERIAL_CHANGE still apply. All-redundant merged updates retain existing NO_MATERIAL_CHANGE behavior.

## Verification

Windows Rust 1.85.1 (MSVC), locked offline workspace, candidate working tree based on 670366d2:
- `cargo test --locked --offline -p ovg-core -p ovg-storage --lib -j 2`: 10 + 68 passed, zero failed.
- `cargo test --locked --offline -p openvietgis-api-rust --lib editing::tests --features spec085-rebase-candidate -j 2`: 2 passed, zero failed (enabled profile parser and legacy authentication-order regression).
- `cargo check --locked --offline -p openvietgis-api-rust --features spec085-rebase-candidate -j 2` and default `cargo check --locked --offline -p openvietgis-api-rust -j 2`: passed; existing unused-code/import warnings remain.
- `cargo test --locked --offline -p ovg-storage --test spec085_attribute_rebase -j 2`: integration test compiled, one test ignored; no database execution. Windows has no local Docker/PostGIS fixture; VPS1 has constrained available resources and existing unrelated QA containers. No live or shared fixture was changed.
These are targeted source-level tests, not a fresh CI/integrated release result.

Real PostGIS test: `cargo test --locked -p ovg-storage --test spec085_attribute_rebase -- --ignored`. Run only with explicitly isolated disposable migrated database, an editable WGS84 source with E03 schema (code, ward, metric_val, active), no extra relation constraints and two distinct current human editors. Set OVG085_TEST_ISOLATED=1 and OVG085_TEST_RUNTIME_URL, ORG, PROJECT, SOURCE, ACTOR_A, SESSION_A, ACTOR_B, SESSION_B, BASE, SCHEMA (all with the OVG085_TEST_ prefix). Supply current source content and schema pins. The test mutates the fixture; never run on live or shared operational data.

The distinct-editor test checks stale legacy rejection, independent same-feature field merge, distinct-feature rebase, persisted same-ID receipt, changed-payload conflict, failed mixed batch atomicity and unprovable history. Both test entry points now also exercise concurrent transactions at the same revision and intervening geometry/deletion conflicts.

## Isolated PostgreSQL/PostGIS execution — 2026-12-01

Backend source commit 40ab724b44ab14502709d05c6a82090d92d6f111, unchanged production code; expanded test file Git blob 766a9efe7885a86a80dd94c87570e99900334ba2. VPS1 isolated Docker network namespace (no published ports), fresh disposable database, PostGIS 3.7, migrated from empty to Alembic 0065_navigation_bookmarks. Rust 1.85.1 Linux, locked/offline dependencies and bounded one-job compilation. Canonical benchmark fixture, restricted openvietgis_runtime role (neither superuser nor BYPASSRLS); unscoped layer count zero.

Executed:

`cargo test --locked --offline -j 1 -p ovg-storage --test spec085_attribute_rebase atomic_attribute_rebase_two_drafts_and_tenant_denial -- --ignored --nocapture`

Final formatted test: 1 passed / 0 failed; distinct-editor entry point filtered out. 1.08 seconds test execution, excluding compilation and database setup (not a production benchmark).

Observed PASS:
- Foreign-tenant account denied before edit scope.
- Legacy stale revision rejected; independent field and feature edits merged through real changeset transaction.
- Same original operation ID/payload replayed exact receipt; changed payload rejected; unverifiable history and conflicting batch rejected without partial write.
- Two concurrent transactions from the same revision preserved both independent field changes.
- Intervening geometry mutation/deletion rejected the stale attribute rebase, committed fields preserved.

After three successful runs on this disposable fixture: 25 persisted changesets, zero journal operation-count mismatches, zero duplicate scoped operation IDs. The test database and its dedicated build containers were stopped/removed; unrelated services and production data were untouched.

Important limitation: the fixture has two identities in separate tenants, but only one is authorized for the source under test. The tool blocked the attempt to create an additional authorized editor; no permission changes were made or bypassed. The positive concurrent test uses two drafts of one authorized editor, not two distinct authorized editors. The existing distinct-editor test retains its identity inequality assertion and remains unexecuted. HTTP transport integration, concurrent revocation, scoped/native offline authorization, topology-changing rebase, device sync, project lifecycle, regions, branching, performance, reverse-host and full integration/CI gates remain open. Keep the candidate feature disabled by default; do not advertise production readiness.

## Candidate extensions after 552cbde4 — UNVERIFIED source (2026-12-02, lane 07)

Nothing below has been compiled, unit-tested or executed against PostgreSQL/PostGIS. Same candidate gate: Cargo feature `spec085-rebase-candidate`, explicit opt-in, no advertised capability, no gateway change.

- `independent-features-v1` (changeset commit and branch merge): whole create/update/delete operations on features no intervening changeset touched are applied as submitted by the normal commit; a touched feature must be an attribute-only update with a complete snapshot (per-field merge) or it conflicts. A geometry edit or delete is refused (`REBASE_TOPOLOGY_UNPROVEN`) when any intervening geometry change intersects the proposed or current geometry. WGS84 only; unrestricted human Web editors only; the policy is bound into the receipt digest.
- Branch lifecycle (`/editing/branches`, migration 0068): review requested from an independent current unrestricted editor, decided by that reviewer only, bound to the draft revision and to the target content revision the reviewer saw; any draft change clears it; a reviewed branch merges only with a current approval, by owner/reviewer/project manager, and only rebases while the target is still the approved revision. Re-pin (`/rebase`) requires no intervening touch of draft features, an unchanged schema and the features-profile proof. Reject, close, reopen, archive (non-destructive) and manager-only owner transfer are audited. Merge never grants write authority: it repeats the changeset commit checks and replays the same receipt on retry.
- `POST .../sources/{source}/feature-versions`: read-only Feature revision token (last changeset ID), tombstone and create-generation derived from the changeset journal; scoped accounts are denied.
- Regions: validity-window update and restore of an archived region; assignment window. Assignment still never grants access.
- Integration test (ignored, disposable fixture with two editors): `crates/ovg-storage/tests/spec085_features_branches.rs`.

## Open decision: rebase profiles for native hosts (Desktop, Mobile) — owner decision needed (lane 07, 2026-12-02)

Status: BLOCKED by design, nothing relaxed. Native hosts never send or negotiate `rebase_policy`; the server refuses it for them. This section states exactly what must be decided and built before that changes. No code in this repository assumes the answer.

1. Server qualification guard (decision: keep or replace). `EditScope::commit_inner` in `crates/ovg-storage/src/editing/mod.rs` returns `REBASE_PROFILE_FORBIDDEN` when any of `scoped`, `credential_id`, `desktop_session`, a missing `web_human_session`, a guard other than `Guard::ScopedAllowed`, `prevent_overlap` or a revert is present, and rechecks the web session after the canonical write guards. Enabling a native profile means choosing an equivalent for a Desktop/Mobile lease: which identity is re-verified under the write guard (lease and session, credential, parent human session expiry, permission epoch), and whether a native editor must additionally be enrolled (`OVG_DESKTOP_ONLINE_EDIT_ENABLED` plus the edit allowlist). It must also say whether scoped/GIS-restricted members stay excluded (the Desktop `Guard::ScopedDenied` route and the 5,000-feature bootstrap, 16-operation commit, WGS84-only and no-delete limits all stay as they are unless this decision explicitly changes them; `independent-features-v1` allows deletes, which Desktop forbids, so the native profile would be attribute-only or must justify delete).
2. Receipt-digest design (decision: what binds a native retry). Today the policy name is bound into the web receipt digest in `editing/rebase.rs`, and a native retry is matched by operation ID and the client's `request_sha256` (`ovg-managed-mobile` `sync::Receipt`). Decide: the policy name and the base revisions are inside the client digest and the stored server receipt; a replay with a different policy is a conflict, never a silent re-evaluation; a receipt records the effective (rebased) result revision so an offline client can reconcile its replica from the delta feed. Without this a lost acknowledgement could re-run a rebase against a newer base.
3. Wire and type change (once 1 and 2 are accepted). Add an optional `rebase_policy` (`independent-attributes-v1` or `independent-features-v1`) to `ovg_managed_mobile::sync::Commit` (serde default, omitted when absent; about 17 struct literals in tests and hosts need `rebase_policy: None`), to the Desktop `Intent`/IPC command, to `apps/api-rust/src/identity/desktop.rs` `CommitBody` and `managed_sync.rs` `CommitBody` (both `deny_unknown_fields`), and a `managed_commit` variant that passes the policy to `commit_inner`. Hosts must read a capability from the managed session (for example `capabilities.rebase_profiles`, empty by default) and only send a profile the server advertises; the server keeps the Cargo gate `spec085-rebase-candidate`.
4. Acceptance before enabling: the written PostgreSQL tests of `spec085_attribute_rebase.rs`/`spec085_features_branches.rs` executed on a disposable fixture with two distinct authorized editors, plus a native replay test (lost acknowledgement, changed base, revoked lease) for each host.

### Open decision: native consumers of the 04A / 06 / 07 routes (lane 07, 2026-12-02)

Blocked with evidence; no allow-list or guard was relaxed.
- Server: the publish/clone/lineage handlers (`apps/api-rust/src/tenancy/lifecycle.rs`) take `HumanSession` (web cookie) plus the CSRF header. The branch, feature-version and region handlers use `authenticate_actor` (`apps/api-rust/src/editing.rs`), which accepts only a web session or a service key. Neither accepts a mobile (`ovg_ma_`) or Desktop native credential.
- Mobile (Flutter): `ScopedMobileTransport` (`packages/dart-sdk/lib/src/mobile_transport.dart`) refuses every header except `accept` and `content-type`, so it cannot carry the CSRF header, and its path allow-list for these routes presumes the cookie-free native profile. The typed online-only client `CollaborationLifecycleClient` exists and is unit tested over an injected `HumanTransport`, but no production Flutter transport can send it.
- Desktop: `apps/desktop/managed-host` talks to the server only through the fixed `Route` enum (`Session`, `Delta`, `Receipt`, `HistoricalReceipt`, `HistoricalPrepare`, `Commit`) under `/desktop/organizations/{org}/projects/{project}/managed`, with no cookies and no arbitrary headers (`transport.rs`); the IPC `Command` set is a closed set over the local encrypted replica. There is no route to extend without new server surface.
- Decision needed: either (a) add native-credential routes under the Desktop/mobile profiles for publish, clone, lineage, branch review and region reads, authenticated like `desktop.rs`/`managed_sync.rs` (scoped-denied, enrolled, WGS84, bounded), with their own CSRF-free replay rules and a `Route`/allow-list extension reviewed as a security change; or (b) keep these operations web-only and say so in the product docs. Until then the native hosts stay without these commands.

## Distinct-editor execution (2026-12-06, branch feat/backend-qualification-20261206)

The self-seeding entry point `atomic_attribute_rebase_seeded_two_editors_and_tenant_denial` removes the fixture-id requirement. On a disposable migrated PostGIS it logs in owner A, creates the tenant, project and an E03-shaped Point layer, admits a distinct human B as project editor through the real invitation path, asserts a non-member gets 404 on edit scope, then runs the shared rebase cases. `rauthy-migration-trial.yml` runs it with the `spec085-rebase-candidate` API editing tests.

Evidence: run 47658930331 at `0f00be33`: 1 passed, plus three PASS lines (stale rejection, field/feature merge, receipt replay, changed payload, history gap, atomic failed batch; concurrent same-revision commits; intervening geometry/delete conflicts), and 3 api-rust editing tests passed. This closes the "distinct-editor test remains unexecuted" limitation above for the Web storage path only. `spec085_features_branches.rs`, HTTP transport, native replay per host and the native-profile decisions in the blocked section remain open; the candidate stays disabled by default.

## Feature-branch and HTTP execution (2026-12-06)

`spec085_features_branches.rs` and `apps/api-rust/tests/spec085_rebase_http.rs` now seed their own fixture through `crates/ovg-storage/tests/common/mod.rs`, the same path as the seeded rebase test above. `rauthy-migration-trial.yml` runs both on its disposable PostGIS.

Evidence: run 47666226053 at `29f5666e` passed `independent_features_profile_rebases_only_provably_independent_edits`, `branch_review_merge_and_authority_rules` and `http_rebase_profiles_two_editors_csrf_and_tenant_scope`, together with the seeded attribute rebase test (three PASS lines) and 3 api-rust editing tests. The HTTP test drives the real router with session cookies and CSRF:
- strict commit on a stale base: 409 `STALE_CONTENT_REVISION`;
- `rebase_policy: "independent-features-v1"` by the second editor: 201 on the first editor's revision, and a replay returns the original receipt;
- an edit touching the moved geometry: 409 `FEATURE_REBASE_CONFLICT`;
- an unknown or boolean policy, or a policy with `prevent_overlap`: 422; a missing CSRF token: 403;
- another organization: 404; the head is unchanged after every refusal.

This closes the Web storage and HTTP items. Still open: native replay per host (Desktop/Mobile commit bodies use `deny_unknown_fields` and carry no `rebase_policy`) and the owner decisions in the blocked section. The candidate stays disabled by default.
