# Integrated development evidence — 2026-11-30

Base `5a677fc4875a9af96c8fc98509fce617fa3a05dd`. Input PR heads were #151 `ca609fd8`, #150 `7a12a52a` and #139 `572bde59`. The local validation below applies to application code at `a4d29aa8aa2324ce8fa7b378b54649f68acf2bbb`. Commit `3e81066e` changes only the generated-catalog comparison and has its own check below. The two build manifests identify development artifacts.

## Integration decisions

- SPEC 070 keeps the map panel behind existing project read access. Suggestions support keyboard selection. Changing endpoints invalidates the previous request, and panel closure removes transient overlays without changing basemap preferences.
- SPEC 074 / R006 uses the canonical snapping and layer presentation changes from #150. Studio now includes pending layer configuration in its document confirmation and restores the saved configuration on discard.
- SPEC 081 uses the current SPEC 082 Studio shell for shared commands, Dockview, window lifecycle, project scoping and GCP draft handling. The merge resolution keeps those implementations and the normalized native module paths from main. It brings the SPEC 081 requirements, roadmap entry and official package icon source into the integrated tree.

## Passed development checks

All commands in this section returned exit code 0. JavaScript checks used Node 26.13.1 and pnpm 12.21.0. Native checks used Windows x64 and Rust 1.89.0. Flutter checks used Flutter 3.50.0 / Dart 3.14.0.

| Command | Result and evidence |
| --- | --- |
| `corepack pnpm -r typecheck` | Web and all workspace TypeScript packages, including the strict house numbering consumer. |
| `corepack pnpm --filter @openvietgis/web-next exec vitest run src/navigation src/desktop src/entry-route.test.ts` | 78 tests across 14 files. Includes malformed provider coordinates, legacy layer styles, snap tolerance and self exclusion, transport, and packaged entry selection. |
| `corepack pnpm --filter @openvietgis/web-next build` | Web build `e3f0de99b84ddf73738cb7d7`. `dist/.vite/manifest.json` SHA-256 `701c124fe62b3d9c77102ea63c8576fa71b384c92228929528beddfd9c32bf1c`. |
| Same build command with `VITE_OVG_DESKTOP=1` | Desktop frontend build `c68e5816e2ecacbc4c348bf4`. Manifest SHA-256 `d719dc7715d1f91533036ba91986747349a84d7968a4841fdf3b1838b804ec21`. |
| `node spec070-navigation-smoke.mts` from `apps/web-next` | Chromium with synthetic session/provider responses. Keyboard place selection, obsolete route response cancellation, changed endpoint, route markers, and narrow-screen close. |
| `node spec074-studio-layer-smoke.mts` and `node spec074-studio-edit-smoke.mjs` from `apps/web-next` | Chromium with mock IPC. Six viewport sizes, splitter resize, two-project command scope, exact snapped edit, draft cancel, revisioned symbol save, presentation discard and typed attribute display. |
| `cargo +1.89.0 generate-lockfile --manifest-path apps/desktop/src-tauri/Cargo.toml` and `cargo +1.89.0 run --locked --manifest-path infra/desktop/tooling/Cargo.toml -- generate-icons <checkout>` | Generated the local standalone lockfile and development icons as required by the desktop workflow. |
| `cargo +1.89.0 test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --bin openvietgis-desktop` | 82 passed, 5 ignored. Includes `project_state::tests::{persists_and_rejects_stale_state,legacy_symbol_and_extended_style_roundtrip,rejects_unknown_layer_and_invalid_style}` and real local SQLite/GeoPackage backup, recovery and revision tests. No independent PostGIS fixture was supplied. |
| `flutter pub get`, `flutter analyze lib test` and `flutter test` from `packages/ui-flutter` | Analyzer clean. Four tests passed, including command registry enforcement and layout changes. |
| `node tools/generate-ui-commands.mjs --check` on `3e81066e` | Checks committed React, Flutter and Rust catalogs in the Windows checkout. |

## Open requirements and blocked qualification

| Scope | Remaining evidence and work |
| --- | --- |
| SPEC 070 E01–E17 | Vietnamese real-data staging with an authenticated session, service-outage and tenant-isolation checks, provider update/rollback and P95 measurements are still open. Cesium point and extent navigation has Chromium coverage with synthetic data. Bookmarks, provider registry and authorized server-side layer search, translated alternatives, network analysis and MCP work are outstanding. See the [task list](../070-geospatial-search-navigation/tasks.md). |
| SPEC 074 A1–A8 / SPEC 082 R006 | Native installed WebView behavior and CAD/GPU, independent PostGIS and connected storage/sync, approved dependency/license qualification, installer signing/rollback, and cross-platform acceptance remain open. Backward reading by older binaries after extended symbol settings are saved requires rollback qualification. See the [desktop acceptance ledger](../074-cross-platform-native-desktop/evidence/consolidated-acceptance.md). |
| SPEC 081 | SPEC 076 still requires the complete real flight and independent accuracy, qualified CPU/GPU providers, scope-complete export/quality workflows and signed installers. See the [provider closure ledger](../076-tile-native-photogrammetry/closure-status.md). |
| Repository CI | The base [main CI run](https://github.com/nguyentrieu210/OpenVietGis/actions/runs/46365752813) failed workflow-policy and legacy backend checks. The candidate fixes the observed strict TypeScript errors and Flutter catalog import error. Full integration CI and release signoff remain open. |

The candidate remains Draft. No SPEC acceptance checkbox is changed. No migration, live staging change or release is included.

## Follow-up checks

- `cargo test --locked -p openvietgis-api-rust navigation:: --lib` on `4c2219dc`, with the workspace-pinned toolchain, exited 0. Eight navigation tests passed, including provider normalization, routing profiles, fixed attribution, budget and credential cooldown.
- Web build and `node spec070-navigation-smoke.mts` exited 0 on `413e2d21693cb12fb442d85a4d8b210eadc50461`. The narrow-screen test verifies a 40 × 40 CSS pixel close target. Build ID `c3d7094365bb946fd231aaf1`. Manifest SHA-256 `ef59175683b59849cffcb0a77b15f8518d6a80212d2c6f3353536bd4c0cb57f9`.
- `corepack pnpm validate:canonical-smoke` on `4c2219dc` exited 1 at the Copilot fixture. Its wait for the legacy `.ai-copilot-host` timed out on the default Dockview route. [GitHub hosted reproduction](https://github.com/nguyentrieu210/OpenVietGis/actions/runs/46409757707/job/141817301569).
- The GitHub development check on `4c2219dc` also failed Rust formatting in unchanged code and Python lint in the existing migration and tools. These checks remain BLOCKED. [Development checks](https://github.com/nguyentrieu210/OpenVietGis/actions/runs/46409757734).
- The Flutter job on `4c2219dc` passed on GitHub. [Flutter qualification job](https://github.com/nguyentrieu210/OpenVietGis/actions/runs/46409757751/job/141817301174).

## SPEC 070 Vietnamese search and globe camera

- `3829566324a8c2b07503891b8b57d11416653fcf`. `cargo test --locked -p openvietgis-api-rust --lib navigation::` and the same command with `--no-default-features` each exited 0 with 12 tests. Tests cover accented and unaccented city aliases, decomposed Unicode, preserving street and historical names, bounded input and URL serialization with viewport bias. `cargo tree --locked -i openvietgis-api-rust -e normal` lists the API as a leaf.
- The broader `cargo test --locked -p openvietgis-api-rust --no-default-features --lib` on Windows recorded 131 passed and two failures in `field_offline::snapshot_tests::sqlite_snapshot_requires_exact_digest` and `field_worker::tests::build_and_validate_offline_package_round_trip`. Those tests require a Linux SQLite worker.
- `97f400a62214e88b3ccaa21748c082abeb58d516`. The spatial package typecheck and 54 unit tests, 9 focused Web tests, 5 E17 contract tests and the production Web build passed. Build ID `d0dd01f82aa9540dc443f310`. Manifest SHA-256 `06acb05d05087917f4395b43b36c2aed54223835fbf6b048f72c4469248e8047`.
- `node spec070-navigation-smoke.mts` on the same Web source exited 0. Chromium flew in Cesium to a point and to a Photon-style extent, observed actual camera coordinates, and verified the search panel and Cesium scene were disposed when returning to 2D. Search and identity used synthetic responses. Live-provider staging and dataset-specific 3D Tiles verification remain open.

## SPEC 070 navigation output and layer creation

Development checks on `cd3042d68eb2729f4d1f441d9e567a8c281f98a3`:

- `corepack pnpm --filter @openvietgis/web-next exec vitest run src/navigation` passed 9 tests across 3 files. `node --test tests/e17/contract.mjs` passed 5 tests. `cargo test --locked -p openvietgis-api-rust --lib transfers::codec::` passed 8 tests, including GeoJSON parsing and inspection fingerprints.
- `corepack pnpm --filter @openvietgis/web-next build` passed. Build ID `cbdf136a750807d66f0e0e6a`. Manifest SHA-256 `b208308591247fafaaf1329c76f7a5a4d5e922fab1e9162f9de8a65f1a8a44d0`.
- `node spec070-navigation-smoke.mts` passed in Chromium with synthetic session, provider and transfer responses. It checked copied longitude/latitude and downloaded GeoJSON coordinates and provenance for places and routes. A viewer could download the data. An editor could inspect the point and line imports in the active project, dismiss the review without confirmation, and confirm with the inspection fingerprint and CSRF token. The catalog refreshed after simulated publication. The 3D globe opened the same point import review and remained active when the review was dismissed.
- Live-provider staging and real SPEC 005 import-worker publication still require verification for E13.

## SPEC 070 intermediate route stops

Development checks on `c267d6fa3bad10425a8096bb14fa2af6a2fee873`:

- `corepack pnpm --filter @openvietgis/web-next exec vitest run src/navigation` passed 9 tests. `node --test tests/e17/contract.mjs` passed 5 tests. `cargo test --locked -p openvietgis-api-rust --lib navigation::` passed 12 tests, including the Geoapify waypoint order and routing profile adapter cases.
- `corepack pnpm --filter @openvietgis/web-next build` passed. Build ID `978eed14578732cb2141f1df`. Manifest SHA-256 `003c7119eb5ce5cfdcc0d8e4e6514258cc2e14f259ac9f260fd1f894381f731f`.
- `node spec070-navigation-smoke.mts` passed in Chromium with synthetic routing and identity responses. It checked waypoint selection by keyboard, coordinate entry and paste, order in the request, numbered map markers, reversing the full itinerary, waypoint removal, context-menu selection without replacing A or B, and the eight-stop limit. It also checked the `motor_scooter` request profile and preserved the export and 3D coverage above.
- Valhalla and Geoapify itinerary results against Vietnamese staging data, including motorcycle and truck constraints, still require verification for E08.

## E17 browser fixtures on the default Dockview layout

- The Copilot browser fixture now opens the Dockview panel through its toolbar action. It still verifies missing OAuth metadata, project restrictions, command approval and denial, map interaction, and consent for agent and image submission. It passed against `/app` and `/app?dockview=0` on `ac7eb842b16967be31b674fea161c27a79a4ff63`.
- The Core fixture on `4989d1490eb995cd888231d31ff1505cbfbc3e7f` uses the Vite manifest to identify the house-numbering studio entry. It verified that Core did not load the domain entry or request domain endpoints. The standalone fixture passed.
- `corepack pnpm validate:canonical-smoke` on `4989d1490eb995cd888231d31ff1505cbfbc3e7f` passed Copilot, spatial mode and Core toolkit. It then failed in `qgis-parity-keyboard-smoke.mjs` when the sticky attribute table header intercepted the first row click after closing server query. The remaining canonical cases and the measured E17 comparison still require qualification.

## E17 compact attribute table and restored browser suite

- Application source `230441ffa850ed8cef7fc1fcaa1909cbdf2fb975`. Chromium reproduced a 28 px scrolling region with a 30 px sticky header. The column picker now closes on switching to the feature form or server query. In short scroll regions, the header scrolls with the rows. The keyboard fixture clicked a real row while the compact picker was open, then reopened the table after server query and completed a typed edit and idempotent retry. Web build `ddbd5ff6333b1ef19e62f5eb`, manifest SHA-256 `a36e98c8532bfd130d7c246376e58b100d995ffa847d95b38dba4c0694cd259e`. The 35 focused attribute tests passed.
- On `f7d347856eeca0e56956964ef2dcf90a39b9692d`, `corepack pnpm validate:canonical-smoke` passed all seven Chromium scripts. The output fixture verified PDF page boxes, PNG pixel dimensions and density, and SVG contents. Core, layout output and the SPEC 077 fixture resolve the actual house-numbering entry from the build manifest and assert the domain requests and chunk remain absent in Core.
- The local E17 JS comparison on Windows and Node 26.13.1 used the same fixture for pinned baseline `3e78ac142acfc050ec22d30da5c44ad0e6b8459a` and candidate `f7d347856eeca0e56956964ef2dcf90a39b9692d`. Both passed 5 contract cases, 30 cold runs and 100 warm samples per operation with zero errors. This comparison measures route parsing and a 35,000-feature render diff. Browser/device performance, backend timings and hosted qualification are still open.
- The SPEC 077 browser fixture on `1cfcc90330fe73be8aa3e80bc517db86500cc93e` passed on Dockview and the `dockview=0` recovery route. Dockview checks covered moving the primary and comparison panels, renderer retention during workspace duplication, layout persistence after reload, popout/rejoin, portable layout export and CAD roundtrip. Both routes passed account, CRS, table scroll and modal/CRUD checks with synthetic API responses.
- The E17 consumer unit suites on `1cfcc90330fe73be8aa3e80bc517db86500cc93e` passed 103 client SDK tests, 54 spatial workspace tests and 527 Web tests (440 Vitest and 87 Node).

## SPEC 070 alternate routes and Vietnamese maneuvers

Development checks on `f6f69d4ed7079d6f08153b4693cfed34b0f5ed9d`:

- `cargo test --locked -p openvietgis-api-rust --lib navigation::` passed 13 tests. Coverage includes forwarding Valhalla alternate trips, withholding the request capability for multi-stop routes and hosted mode, and stripping unrecognized Geoapify maneuver types. The changed Rust modules passed formatting checks. `cargo tree --locked -i openvietgis-api-rust -e normal` lists the API as a leaf.
- `corepack pnpm --filter @openvietgis/web-next exec vitest run src/navigation` passed 13 tests, including rejection of malformed or duplicate alternate geometry, exact chosen-route export and Vietnamese maneuver labels. `node --test tests/e17/contract.mjs` passed 5 tests.
- The Web build passed. Build ID `d1671edffd2b17b1318a5653`. Manifest SHA-256 `2526aca37153459f5bcc202d735db70176670af1d5af70a62271f3035b4cee6f`.
- `node spec070-navigation-smoke.mts` passed in Chromium with synthetic provider and session responses. It verified the optional request for up to two alternatives, retained the primary route on provider failure, selected an alternate by keyboard, exported its separate geometry and summary, and handled an empty alternate response. It checked Valhalla and Geoapify direction types, original instruction text and the Valhalla roundabout exit number. Waypoint, 2D/3D and layer import regression coverage also passed.
- Authenticated staging with real Vietnamese routes must verify provider coverage, alternatives, local wording and latency before E09 acceptance.

## SPEC 070 personal navigation bookmarks

Development checks on `c64fa1fd867a2928cb1388752698a3dfdca81421`:

- The saved-place list is scoped to a human account, organization and project. A full project reader can save and remove personal places. The API checks CSRF and the verified scope before comparing the list revision. Both 2D and 3D load the same list, and opening a bookmark checks fresh access before focusing the map.
- Chromium `node spec070-navigation-smoke.mts` passed with synthetic API responses. It verified a viewer saving a point, provenance retention, reuse from 2D in 3D, account and project changes, rejection of a mismatched account response, revoked-access handling, conflict refresh and deletion.
- `cargo test --locked -p openvietgis-api-rust --lib navigation::` passed 15 tests. The shared project-read guard's workbench layout regression passed. The reverse normal dependency tree for `ovg-storage` contains `openvietgis-api-rust`. Rust formatting and migration Ruff lint and format passed.
- `uv run --frozen alembic heads` resolved a single head at `0065_navigation_bookmarks`. The exact new migration SQL, the existing `gis_access.scoped` function, and the storage queries passed against disposable PostgreSQL via PGlite 0.6.1 with minimal identity and project fixtures. A non-superuser runtime role with active RLS could read and update its own list, and was denied cross-account, cross-project, cross-organization and GIS-scoped access. Stale revisions retained the stored list. Disposable upgrade and downgrade passed. Full PostGIS migration and authenticated HTTP verification remain open.
- The Web build passed. Build ID `0e261a08533b8c9801ae0eaf`. Manifest SHA-256 `874db1fbb9cea4c17163cfa23d273be2d7d107e457e29e401b6c3d83cbe32d5a`. The client SDK passed 103 tests, Web navigation passed 13 tests and the E17 contract passed 5 tests.
- The previous integrated head `d68dc8b50a72809c9c68c50b304241f4dcf0694e` passed the hosted [E17 run](https://github.com/nguyentrieu210/OpenVietGis/actions/runs/46420383516). The bookmark revision still needs its own hosted results and authenticated staging verification on migrated PostGIS for E10 acceptance.

## SPEC 070 authorized project locator

Development checks on `50a7721f8b50321c657935fed31178f180fd0d0e`, with application source `92397913f995105190fba1e10d6203bdd601b4a3`:

- `cargo test --locked -p openvietgis-api-rust --lib navigation::` passed 16 tests. The changed Rust files passed formatting. The reverse normal dependency tree for `ovg-storage` lists `openvietgis-api-rust`.
- The SQL ran under a non-owner role with active row-level security in disposable PostgreSQL via PGlite 0.6.1. Fixture checks covered account-dependent feature visibility, organization and project boundaries, Vietnamese diacritics, literal wildcard characters, current source revision, active sources, kind filters and result limits.
- The client SDK passed 103 tests, Web navigation passed 13 tests and E17 contract passed 5 tests. The production Web build passed on Node 26.13.1. Build ID `d7d7334287869dacb721c908`. Manifest SHA-256 `ab859827630d6fc31b6436c21a35f90f574f92d42d9c0c18774e5349ffb37ac9`.
- The SPEC 070 Chromium smoke used synthetic API responses. It opened an unloaded feature through a pinned read and verified its EPSG:4326 coordinates, rejected a response for the wrong account and refused a stale layer revision before feature read. Project search remained available during an address provider failure. The QGIS browser case selected the server layer and exercised the loaded-layer fallback during a locator outage.
- The earlier bookmark head `a35122f4bae4ff14993e1752ce4e1bad348eefa5` passed its own [hosted E17 run](https://github.com/nguyentrieu210/OpenVietGis/actions/runs/46422410937). The locator update extended the canonical suite with a server layer result and a service-outage fallback. All seven Chromium scripts passed locally after updating the independent shell fixture to expect the new result label.
- The Rust candidate passed `tests/rust-parity/spec070_navigation.py` with authenticated HTTP on local PostgreSQL 18.7 and PostGIS 3.7.0 migrated through `0065_navigation_bookmarks`. Locator checks included tenant boundaries, denial without a session, a viewer scoped to a single feature, rule revocation, caps and literal diacritic-insensitive matching. Bookmark checks included viewer save and deletion, required CSRF, rejected account and stale-revision writes, denial for restricted GIS readers and an empty list for a separate account and project.
- Representative-project load measurements and authenticated staging verification remain open for E12. E11 still needs broader module-provider coverage and acceptance.
