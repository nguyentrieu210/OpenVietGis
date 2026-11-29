# Wave 1 consolidated review
Parent: 93de2dc55651337df82dfbec8163dcbfcb8baf74. Candidate: commit containing this report.
Scope: PLG-001–010 and relevant Wave 0 regressions. This is a focused consolidated development run, not whole-repository CI, native qualification, authenticated installation or independent release approval.

| Plugin | Implemented / verified component evidence | Unclosed acceptance |
|---|---|---|
| 001 Spatial Analysis | Existing Processing registry, proposal/approval and output job handoff; processing lib tests | Independent plugin-originated overlay attributes/area, actual scoped publication and cancellation E2E |
| 002 Topology Inspector | Existing six checks; new exact adjacency and endpoint connectivity, selected graph components; independent PostGIS graph SQL | Integrated pinned layer RLS, overlap/gap fixture and approved repair E2E |
| 003 Geometry Repair | MakeValid SQL oracles, Web reviewed geometry-only Core changeset handoff | Authenticated persisted before/after audit and rollback; multipart and invalid-original restoration limits |
| 004 Network Analysis | Directed routing, turn restrictions, exact graph oracles, typed route import review, WGS84 export | Live project import E2E, graph scale and ground-distance/road attribute interpretation |
| 005 Spatial Statistics | Density, connected components, Moran I and seeded random-label permutation; independent NumPy/finite permutation comparison | Actual layer extraction/output lifecycle, broader statistical benchmark |
| 006 Geostatistics | IDW, exponential fit, refitted LOOCV, grid/variance, independent NumPy direct solve, TIFF export read by GDAL | Larger tiled surface, layer integration, independent model-fit/holdout benchmark |
| 007 Coordinate Transformer | Portable batch CRS kernel, metadata, PROJ controls, missing CRS guard | Regional provenance and broader control-point acceptance; native |
| 008 Georeferencer | Small affine warp, independent GDAL pixel oracle, Core TIFF workbench navigation; existing Core GDAL golden fixture | Authenticated browser workbench E2E, persisted large/multiband/tiled output acceptance |
| 009 Advanced Digitizing | Precision constraints, draft history, Core snap and typed line import, existing editing tests | Combined direct canvas constraints and persisted undo/redo E2E |
| 010 Spatial ETL | Typed roundtrip, durable scheduled snapshot import, pinned retry and recovery, staged delegation records/revocations, RLS oracle | Actual delegated service scope, unattended worker, evolving source recurrence, authenticated execution and restart/race tests |

## New code in this batch

- Plugin topology adjacency: shared boundary line without interior overlap; corner-only touch not adjacent. Connectivity: exact shared endpoints of LineString, not arbitrary interior intersections or inferred road junctions. Pinned selected population only, EPSG:4326 XY, 1–128 features, <=8192 vertices; reject invalid/missing geometry. Existing six checks and Core route unchanged.
- Seeded Moran random-label permutation: optional 19–999 permutations and explicit nonzero u32 seed, fixed xorshift32 rejection/Fisher-Yates algorithm, plus-one two-sided pseudo-p around expected I. No calibrated confidence or DBSCAN claim. NumPy observed I=1, pseudo-p=.32 versus exact finite label permutation p=1/3 for fixture.
- Trusted Web Georeferencer handoff opens existing Core UI after rechecking plugin runtime pins and host read/busy/edit state. Existing Core supports TIFF <=32MiB, <=2M pixels, <=16 bands with restrictions; no new raster engine, upload or mutation privilege. No real-browser handoff test.
- Migration 0062 stores human-prepared, append-only delegation intent and revocation scoped to org/project/job. Human manager API requires exact retry pin and explicit staged-only acknowledgment. Named service credential must have existing project read/edit authorization and valid life window. Same grant ID replays exact prior consent when the reviewed job remains queued and unchanged; revocation visible. New consent future due only; max one outstanding unrevoked intent per job under existing project lock. Audit records, API/SDK generated contract. **Execution supported=false**; service read/write denied by RLS, no worker execution route. No deployment/migration on live DB.

## Consolidated checks on Debian dev VPS

| Suite | Result |
|---|---:|
| Rust API lib (no default features, non-root) | 124/124 |
| HTTP gate tests | 6/6 |
| Storage lib | 64/64 |
| Spatial lib | 26/26 |
| Processing lib | 10/10 |
| Module SDK lib | 21/21 |
| Web targeted tests, 13 files | 44/44 |
| Client SDK targeted tests, 4 files | 19/19 |
| **Rust + TypeScript total** | **314/314** |
| QGIS stdlib regression | 4/4 |
| Web/SDK typecheck | PASS |
| Existing Python signed fixture check | PASS |
| Independent NumPy Moran + kriging, PROJ controls | PASS |
| Rust->Web TIFF, GDAL warp, prediction/variance oracle | PASS |
| Existing Core GDAL georeference golden fixture | PASS |
| Exact topology graph SQL isolated PostGIS oracle | PASS |
| Exact migration 0062 isolated minimal DB RLS oracle | PASS |

The first migration fixture launch briefly connected to the Postgres initialization server during shutdown; reran against the final server and passed. QGIS script initially lacked repository import path; reran with PYTHONPATH repository root and passed. No production data or credentials used. Node24.22.2, repository requires Node26; no Flutter/Dart/QGIS host or reference load environment qualification. Two existing Rust unused-code warnings. SQL fixture checks are minimal independent oracles, not full integrated schema/ACL E2E. All 12 Wave0 and 40 Wave1 formal tasks remain open; other Waves not in this scope. No official signing, merge main, deployment, or real credential activation. Main observed 28926a1f1bb3c861e02f606bc4cb6f8d7dc00ebb, not integrated/qualified with this branch.

## Consolidated remaining release gates

1. Complete scoped delegated TransferScope and durable attempt identity, unattended scheduler, recurring source extraction and restart/revoke/race tests; staged intents are not executable.
2. Finish listed plugin-specific persistence/scale/domain workflows. Reuse Core, do not replace engines or inflate feature claims.
3. Authenticated signed install/activation/invoke/disable/upgrade/export with independent review, complete 2 org x 2 project x 3 role isolation, browser and cancellation tests.
4. Integrate current main/native branches, qualify Web on required Node26, desktop/mobile transport and actual devices, run migrations/restore/rollback and load/security acceptance. Only then close corresponding tasks and release.
