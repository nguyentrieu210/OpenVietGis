# Tasks: SPEC 093 — Professional & cadastral cartography

**Input**: [spec.md](spec.md). Rechecked on 2026-12-17 against OpenVietGis `main` a1466a6b and OpenViet-Framework `main` f54fefb.
**Tests**: required by SC-001 to SC-004. After PR #248 the client is OpenViet-Framework, so every open task below is client work there.

## Checked state

Present and tested on the server:

- FR-001 (server half): 16 markers in `apps/api-rust/src/cartography/symbol-catalogue.json`.
- FR-002, FR-003, FR-004, FR-008 (server half), FR-009 to FR-012.
- Tests in `apps/api-rust/src/cartography/{symbols.rs,renderer.rs,mod.rs}`, covering SC-002 and SC-003: vector PDF with embedded font and `/BM`, an exact 1:1000 frame, an atlas of 500 pages with 501 refused, the work budget, and raster fallback for dense pages.

Present in the Framework client:

- Fill patterns and the six dashes (names match the server catalogue).
- 12 markers in `symbolGeometry.ts`, each added to MapLibre when a layer first uses it (`symbolSprite.ts`).
- FR-005 heatmap and FR-006 clusters (`density.ts`, `MapLibreSurface.ts`).
- The browser atlas of up to 50 pages (`printPlan.ts`).
- FR-013: QML and SLD export and re-import of every basic marker, dash and fill, covered by `e2e/parity/STYLE-06.mjs`.

Missing, all in OpenViet-Framework:

- FR-001: four cadastral markers are absent from the client (`survey-control`, `boundary-mark`, `parcel-corner`, `power-pole`). The client draws its own copies of the others, so the library is defined twice, with different shapes.
- FR-008, FR-011 (reach): the client never writes a server layer style. There is no call to PUT `cartography/layers/{id}/style`, so the server PDF never receives the client's marker, pattern, dash or blend mode. No blend control exists, and nothing tells the user that the live map draws normal blending.
- FR-010, FR-012 (reach): `api.ts` `standardPrint` creates layouts with `crs_code: 3857`, no `extent` and no `scale_denominator`, and never sends `atlas`. Workflows 3 and 4 cannot be done from the UI.
- FR-007: `classification.ts` supports only category, equal interval and quantile.
- FR-014: there is no `.lyrx` import; `styleExchange.ts` reads only QML and SLD.

Dropped after checking:

- "No QML/SLD symbol tests": `e2e/parity/STYLE-06.mjs` exports QML and SLD for each basic marker, dash and fill and imports them back. The server has no QML/SLD code. Framework SPEC 029 STYLE-06.a deliberately keeps cadastral markers in the OpenViệt template, not in QML/SLD.
- "No MapLibre missing-image resolver": `registerSymbol` adds a marker image the first time a layer uses it, which already meets "generated on demand".
- FR-015: superseded. The Desktop host was removed in PR #248, and the Framework desktop is a shell around the same web print designer. The status line now says so.

## Framework gate

Before starting a Framework task, add its requirement code (if the matrix lacks one) and its task line to `OpenViet-Framework:specs/029-gis-parity/spec.md` and `tasks.md`, under the anchor named in the task. SPEC 029 rule 6 and plan step 6 require this. Then follow Framework `docs/spec-gate.md`.

## Phase 1: One marker library (Workflow 1)

- [ ] T001 FR-001 SC-001 Use the server catalogue as the only marker source: vendor `symbol-catalogue.json`, build `symbolGeometry.ts` markers from it (24-unit box; fill, stroke and hole parts), draw stroke and hole parts in the sprite, and name the four new markers in Vietnamese ('Điểm khống chế', 'Mốc ranh giới', 'Điểm góc thửa', 'Cột điện'). A parity case compares the vendored file byte for byte with OpenVietGis `apps/api-rust/src/cartography/symbol-catalogue.json` at a pinned commit through `OVF_LEGACY_GIS`, as STYLE-05 does (Framework anchor 029 STYLE-03) `OpenViet-Framework:packages/workbench/src/gis/symbol-catalogue.json` `OpenViet-Framework:packages/workbench/src/gis/symbolGeometry.ts` `OpenViet-Framework:packages/workbench/src/gis/symbolSprite.ts` `OpenViet-Framework:packages/workbench/src/gis/mapLabels.ts` `OpenViet-Framework:e2e/parity/STYLE-03.mjs` | check: `node --test e2e/parity/STYLE-03.mjs`

## Phase 2: Symbols and blending reach the server print

- [ ] T002 FR-008 FR-011 FR-004 Add a blend mode choice (normal, multiply, screen, overlay, darken, lighten) to the layer symbol section, with the note that the live map draws normal blending. Before a server print, a user allowed to edit the project confirms that the printed layers' server styles change. Then GET each style, update only `marker`, `fill_pattern`, `line_dash` and `blend_mode` (keeping the server mode and colours), and PUT it back. Unknown values are not sent. Add a gateway patch only if PUT `cartography/layers/{id}/style` is not yet passed (Framework anchor 029 STYLE-01, OUTPUT-05) `OpenViet-Framework:packages/workbench/src/gis/api.ts` `OpenViet-Framework:packages/workbench/src/gis/LayerProperties.tsx` `OpenViet-Framework:packages/workbench/src/gis/PrintStudio.tsx` `OpenViet-Framework:packages/workbench/tests/gis-print.test.mjs` `OpenViet-Framework:scripts/gis-session-print.patch` | check: `node --test packages/workbench/tests/gis-print.test.mjs` (merged style body, no write without edit permission or confirmation, unknown keys dropped)

## Phase 3: Exact scale and server atlas (Workflows 3 and 4)

- [ ] T003 FR-010 FR-012 SC-002 SC-003 Server print from PrintStudio: layout `crs_code` from the server's set (4326, 3857, 4756, 5899, defaulting to the project CRS when it is in the set), `extent` from the frame, an optional locked scale sent as `scale_denominator` (100 to 10 000 000) with the returned scale and accuracy note shown and checked, and a server atlas option (coverage layer, optionally the selected ids, at most 500 pages, previewed first, page-limit and work-budget refusals shown) (Framework anchor 029 OUTPUT-01, OUTPUT-04, OUTPUT-05) `OpenViet-Framework:packages/workbench/src/gis/api.ts` `OpenViet-Framework:packages/workbench/src/gis/PrintStudio.tsx` `OpenViet-Framework:packages/workbench/src/gis/printPlan.ts` `OpenViet-Framework:packages/workbench/tests/gis-print.test.mjs` `OpenViet-Framework:e2e/parity/OUTPUT-04.mjs` | check: `node --test packages/workbench/tests/gis-print.test.mjs e2e/parity/OUTPUT-04.mjs`

## Phase 4: Classification

- [x] T004 [P] FR-007 SC-001 Add natural breaks (Jenks on a bounded, deterministic sample), standard deviation and pretty breaks to graduated classification. Edges are stable for equal values and nulls. The unit tests use hand-computed breaks and may compare with QGIS 3.44 on the i7 (`$GISBIN/qgis_process`) (Framework anchor 029 STYLE-02) `OpenViet-Framework:packages/workbench/src/gis/classification.ts` `OpenViet-Framework:packages/workbench/src/gis/ClassificationEditor.tsx` `OpenViet-Framework:packages/workbench/tests/gis-classification.test.mjs` | check: `node --test packages/workbench/tests/gis-classification.test.mjs`
  Done before this task list was used: OpenViet-Framework 0e4cadc (029 T111) on main. `gis-classification.test.mjs` 4/4 on b4d4e88 on the i7, with Jenks pinned to QgsClassificationJenks 3.44.3.

## Phase 5: ArcGIS Pro style import (Workflow 5)

- [x] T005 FR-014 SC-001 Import `.lyrx` simple, unique-values and class-breaks renderers: colour, width, size, marker shape mapped to the T001 catalogue, and dash. A byte limit and a nesting limit apply. Anything else is refused with a clear Vietnamese message before applying, and the file never loads external URLs (Framework anchor 029 STYLE-06) `OpenViet-Framework:packages/workbench/src/gis/styleExchange.ts` `OpenViet-Framework:packages/workbench/src/gis/StyleExchange.tsx` `OpenViet-Framework:packages/workbench/tests/gis-style-exchange.test.mjs` `OpenViet-Framework:packages/workbench/tests/fixtures/lyrx/` | check: `node --test packages/workbench/tests/gis-style-exchange.test.mjs`
  Done 2026-12-17: OpenViet-Framework ef77e7e (029 T192), `gis-style-exchange.test.mjs` 4/4 with fixtures in `tests/fixtures/lyrx/`, verify-gis exit 0 on the i7. Marker shapes map to the current Framework markers (circle, square, diamond, triangle, star, cross, x) because T001 is not done.

## Dependencies

- T001 comes before T002 (marker names sent to the server) and T005 (marker mapping).
- T002 and T003 both touch `api.ts`, `PrintStudio.tsx` and `gis-print.test.mjs`: do them in one branch, T002 first.
- T004 is independent.
- Production use of a new gateway route needs a separate, owner-approved deployment.
