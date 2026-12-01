# SPEC 085 R2 — Native managed sync step candidate

Baseline: c03ac88ebc404472765aa2ead0019dce173ce806. Governing SPEC 085 sections 05/05A, 06 and 09A; SPEC 073/074/083 managed-store contracts remain in force.

## Behavior and boundary

The existing SQLCipher store (`ovg-managed-mobile`) now provides a local progress snapshot and a single next-work decision for the host's bound source selection. The existing Desktop managed coordinator and framed IPC bridge expose additive commands `sync_status` and `sync_step` (with explicit boolean `allow_upload`). No second store, schema migration, transport, account system or write path is introduced.

- Local status does not contact a server or certify Online. It distinguishes queued, uncertain, conflict, receipt awaiting delta, historical pending and draft pending states.
- A step uses the existing authority preflight and bounded delta page; if more pages remain, it stops. When the page is complete, the step may recover one unknown operation by its existing receipt protocol. It never treats missing receipts as non-execution or retries a POST from unknown state.
- Only explicit upload opt-in and an authorized queued operation can select a new send. The existing send path rechecks authority, lease and source pins. Any uncertainty, conflict, unresolved historical operation or receipt ahead of the replica cursor blocks new automatic selection. Manual resolution remains available through existing guarded paths.
- Accepted receipt is not applied data: the replica cursor only advances through the existing atomic delta transaction. Old payloads, operation IDs, forms, history and recovery fences are preserved. The candidate scans at most 4096 bounded receipt records in the selected sources; a larger or malformed receipt set fails closed rather than reporting false progress.
- One call performs a bounded foreground step, not a background scheduler. No new managed/cloud capability is advertised. Existing guards, WGS84/package/delete limits, source-level revision checks and historic-session fences are unchanged. The new attribute-only Web rebase profile is not enabled for managed Native sessions.

## Identity migration coordination

The owner identified parallel branch `codex/kanidm-native-20261202` for the Keycloak-to-Kanidm transition. It was inspected read-only on VPS1 at e58dc615d81dc967cc2416e16531cc0b98fd5ddb. The new sync step uses the existing authenticated authority/session boundaries and introduces no Keycloak dependency. AGENTS.md records the required issuer/subject migration review, preservation of canonical internal identity and grants, reauthorization and fenced offline recovery. No identity-provider changes, branch merge or deployment were performed. Compatibility with the future Kanidm implementation must be qualified when its actual contracts are available.

## Targeted evidence

Windows MSVC Rust 1.89.0, locked offline managed-host workspace, actual encrypted SQLCipher store, existing test transport fixtures (not a real identity provider or remote PostGIS server):

```
cargo +1.89.0 test --locked --offline --manifest-path apps/desktop/managed-host/Cargo.toml --test ipc --test managed -- --test-threads=1
```

10 IPC + 5 managed tests passed, zero failed. Three additional tests exercise the new typed IPC commands through the existing bridge/framing contract, offline/no-consent upload denial, missing/lost receipt without replay, acknowledgement ahead of replica cursor, conflict after delta, partial-page stop and revocation. During iteration the SQLite signed-integer count conversion and test response envelope were corrected, then the focused suite was rerun. No existing regression test was removed.

Remaining: real HTTPS/PostGIS and two distinct editor integration, Kanidm OIDC and lease transition, actual WebView/Flutter consumers, automatic reconnect/backoff scheduling and cancellation, full Native rebase, region authority, project lifecycle and all inherited qualification gates. No production or full SPEC 085 completion claim.
