# Consolidated SPEC 074 acceptance ledger

Scope: all mandatory W0–W5 and revision 2/3 task groups; W6 optional. Candidate engineering evidence only; no mandatory parent marked complete based on a unit test. Previous desktop b2d37ef5: Ubuntu and Windows build/test jobs passed (run 46233368182), macOS cancelled; general CI, E17 Web parity, SPEC077 UI passed. Native CAD package job still unqualified. SPEC073 Android build run 46228979285 passed; iOS cancelled; root CI fails Rust formatting, E07 parity, Python validation and strict UI typechecking. Do not call those failures Desktop schema regressions without evidence.

## Consolidated batch
- Shared Store schema v11 adds semantic tiles3d asset profile (same physical tables, NULL EPSG, <=128 MiB), v2–v10 migration, refuses incompatible older versions. Desktop validates private archive before attaching; materializes via hash-checked shared asset store and revalidates on reopen. Mobile must pin exactly the new Desktop commit before qualification; Mobile need not render tiles3d to preserve opaque assets.
- ZIP preflight bounds central directory entry count and size before parsing, rejects ZIP64/split/comment profile, checks CRC/read bounds, limits paths and tree; actual two-node archive restored through SQLite backup. Scope remains explicit 3D Tiles 1.1 static GLB, REPLACE/region/ENU translations; no texture, implicit hierarchy, arbitrary transform or full SSE qualification.
- Built-in read-only workspace inspection extension uses existing manifest vocabulary and revision-bound catalog, explicit UI consent and narrow fixed dispatcher. No arbitrary code, permission elevation, marketplace trust or managed access. Harden packaged origin check, report connected capabilities false; no fallback into local store. This is a built-in sample, not the signed marketplace runtime.
- Mixed XY reproducible workload with content digest, p50/p95/p99, reopen, input count, payload bytes and Linux peak RSS; release CI runs 100k; optional 1m partitioned workload uses per-layer indexed queries. Exact local debug 10k Linux x86_64 Intel Xeon 8171M, shared 6 vCPU/~12GB RAM: 2007.449 ms ingestion; 46.600 ms reopen; 7.346 ms first query after reopen; 6.833/7.495/9.498 ms p50/p95/p99 (60 samples); 6,942,720 SQLite bytes; 284,688 canonical payload bytes; VmHWM 8568 kB. Fixture SHA256 6da15d12c54c134160a9ec8421b946c4454b33c18dbfaa46b25fffc67c1ce92f. 100k debug execution hit 17-second timeout, not accepted. No reference hardware, cold OS cache, UI FPS, IPC, browser parity or GPU measurement.
- Exact-source isolated Rust tests: 9/9 asset/migration tests; 10/10 tiles, built-in plugin, origin and protocol tests; targeted integrated TS PASS. No full build of this new commit yet.

## Remaining gate map
| Tasks | Candidate scope | Blocking acceptance |
|---|---|---|
| T001–004,T033–034 | inventory, contracts, pins, candidate toolchain, threat model | main convergence, independent license/dependency review, OS WebView smoke |
| T005–008,T035 | Tauri shell, typed IPC, lifecycle, menu, standalone | actual installed OS UX, cross-window hostile inputs and Web regression at final SHA |
| T009–013,T036–038,T044–051 | shared ACID store, migration/backup, provider/query/resource bounds, CAD/GIS history, v11 archive | Android v11 compatibility, end-to-end CAD and format verification, disk-full/crash and scale, authoritative schema convergence |
| T014–018,T039–040 | local geometry, PostGIS goldens, same-datum VN2000, render and print/monitor candidate, COPC and tiles LOD | control point provenance for cross-datum VN2000, real OS WebView/CAD/GPU, print/accessibility, F1–F6 reference hardware, external format fixtures |
| T019–023 | SPEC073 managed candidate and existing identity/sync inventory | reviewed mounted auth/PKCE and OS keystore, SQLCipher native linkage isolation, actual signed leases, two clients on isolated PostGIS, no standalone fallback |
| T024–030,T041–042 | built-in extension sample, fail-closed access, unsigned package candidate and negative tests | trusted signed catalog/activation and plugin reuse, fuzz/egress review, clean install/signing/notarization, upgrade/rollback, SBOM and OS accessibility |
| T031–032,T043 | optional native analytics and warm native viewport candidate | benchmark, dependency/license review and measured adoption decision; continuous custom GPU not mandatory for SPEC074 first release |

A1–A8 remain open until exact integrated SHA, independent evidence and real-platform requirements are met. No production release, no signed release, no automatic feature/acceptance waivers.
