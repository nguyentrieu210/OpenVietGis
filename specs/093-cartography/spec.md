# SPEC 093 — Professional & cadastral cartography (Web + Desktop)

**Status:** Server side integrated on `main`. Since PR #248 the client is OpenViet-Framework `packages/workbench/src/gis`. FR-015 is superseded: the Desktop host was removed and the Framework desktop shell reuses the web print designer. Open work: [tasks.md](tasks.md). Code is the source of truth; older cartography specs (056, E06) are superseded where they conflict.

## Goal
Bring OpenVietGIS map styling and print output closer to QGIS/ArcGIS for professional and cadastral (địa chính) map production: cadastral symbols, hatching, dashed lines, thematic renderers, vector print output at a true scale, map series, style interchange, and a Desktop layout designer that reuses the Web one.

## Workflows
1. A surveyor styles a point layer with a built-in survey/boundary marker (mốc ranh giới, điểm khống chế, mốc độ cao …), a parcel layer with a hatch fill, and a boundary layer with a dash pattern; the live map, the layout legend and exported QML/SLD keep these symbols.
2. An analyst shows a dense point layer as a heatmap or as configurable clusters, and classifies a numeric field by natural breaks (Jenks), standard deviation or pretty breaks.
3. A cartographer exports a server PDF whose lines, fills and text stay vector, at an exact scale such as 1:500, 1:1000 or 1:2000.
4. A land office prints an atlas (one page per parcel/sheet) of up to 500 pages from the server.
5. A user imports a QGIS QML, OGC SLD or ArcGIS Pro `.lyrx` style onto a layer.
6. A Desktop user designs a layout offline, saves it in the project and exports PDF/PNG to a chosen file.

## Functional requirements
- **FR-001** Built-in marker library defined once as SVG path data (24-unit box): generic shapes plus survey/cadastral marks (điểm khống chế, mốc độ cao, mốc ranh giới, điểm góc thửa, điểm GPS, điểm đường chuyền, cột điện, giếng, cây). Markers are generated on demand for MapLibre (`setMissingStyleImageResolver`) and drawn as vector paths on the server.
- **FR-002** Fill patterns: solid, hollow, horizontal, vertical, forward/backward diagonal, cross, diagonal cross, dots. Pattern pixels are generated deterministically, without assets.
- **FR-003** Line dash patterns: solid, dash, dot, dash-dot, dash-dot-dot, long dash.
- **FR-004** Symbol choices are optional `LayerView` fields; unknown values fail closed to the existing defaults, so saved workspaces and Desktop style documents stay compatible.
- **FR-005** Heatmap renderer for point layers (radius, intensity, optional numeric weight field).
- **FR-006** Configurable point clustering on the normal (non-tile) map: radius, max zoom, minimum points; cluster counts render without glyph servers.
- **FR-007** Graduated classification adds natural breaks (Jenks, bounded sample), standard deviation and pretty breaks to equal interval and quantile.
- **FR-008** Layer blend modes (normal, multiply, screen, overlay, darken, lighten) on the server renderer: PDF `/BM` graphics state and per-pixel PNG blending. MapLibre has no per-layer blending, so the live map shows normal blending and says so.
- **FR-009** Server PDF output is vector: page frame, features, hatching, markers, dashes, labels, legend, north arrow and scale bar are PDF paths and embedded-font text (Noto Sans, Vietnamese). No full-page raster image, except a page whose vector content would pass its share of the output limit: that page is drawn raster, as before SPEC 093, so dense exports keep working. Labels and other text always use normal blending.
- **FR-010** Server export accepts an optional `scale_denominator` (100–10 000 000). The map frame is centred on the requested extent and drawn at exactly that scale (projected CRS) or at the extent-centre ground scale (geographic CRS). The value is part of the revision fingerprint.
- **FR-011** Server styles accept optional `marker`, `fill_pattern`, `line_dash` and `blend_mode` from fixed allow-lists.
- **FR-012** Server atlas: up to 500 pages, vector PDF, pages written one at a time, bounded by a total output size limit and a work budget of pages × (features + vertices) ≤ 500 × 100 000, checked at preview. Browser atlas raised from 8 to 50 pages within its existing byte bound and a pixel budget of 50 A4 pages at 150 DPI (larger paper gets fewer pages).
- **FR-013** QML/SLD export and import carry marker shape, fill pattern and dash pattern; both directions are covered by tests.
- **FR-014** ArcGIS Pro `.lyrx` import of simple, unique-values and class-breaks renderers (colour, width, size, marker shape, dash) with size and nesting limits; unsupported content fails with a clear message.
- **FR-015** Desktop reuses `LayoutDesigner` through a storage adapter: saved layouts live in the project, Desktop permission is owner, export writes PDF/PNG to a user-chosen file. No copy of the designer.

## Success criteria
- **SC-001** Unit tests cover marker catalogue, pattern pixels, dash arrays, image-id parsing, Jenks/stddev/pretty breaks, cluster/heatmap option cleaning, QML/SLD round trip of symbols and `.lyrx` import.
- **SC-002** Rust tests prove the server PDF contains vector path and text operators, an embedded font, no page-sized image, `/BM` for blended layers, and that a 1:1000 export of a projected extent yields a 1:1000 frame.
- **SC-003** Rust tests prove the atlas accepts 500 pages and rejects 501, stays within the output limit, and rejects layouts over the work budget; a page over its size share falls back to raster.
- **SC-004** `targeted-development.yml` is green on the PR.

## Out of scope
- Per-layer blending on the live MapLibre map (engine limitation), user-uploaded SVG markers, marker rotation by field.
- Vector map frames in the browser layout PDF (the browser frame stays a raster capture).
- ArcGIS CIM effects, representation rules, label classes, CIMPictureMarker, `.lyr` (binary ArcMap) files.
- Server-side clustering outside tile mode; atlas beyond 500 pages.
