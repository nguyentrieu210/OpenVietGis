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
