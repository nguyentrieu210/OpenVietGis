# SPEC 094 — Point-cloud analytics and 3D analysis tools
**Status:** Active requirement. On `main` (`a1466a6b`) only the Rust core is left: remote COPC class and return decode (`crates/ovg-native-providers`, outside the root workspace), PMF ground classification and the DTM GeoTIFF and LAS 1.2 writers (`crates/ovg-processing`). PR #248 removed the Web and Desktop hosts below with all their point-cloud UI; the UI moves to OpenViet-Framework SPEC 032. Remaining work: [tasks.md](tasks.md). Release evidence NOT VERIFIED.
**Hosts:** Web (browser 3D scene, CesiumJS) and Desktop (Tauri unified workbench, same CesiumJS engine).

## Goal
Close the main gaps against QGIS point-cloud tools and ArcGIS 3D Analyst for survey users: read and use
ASPRS classification, filter, measure in 3D, cut profiles, derive ground and a DTM, export LAS, and run
line-of-sight and sun/shadow studies, without unbounded memory on large clouds.

## Workflows
1. Open a LAS/LAZ/COPC/EPT cloud, colour it by ASPRS class, read the legend, hide classes.
2. Filter displayed points by class, elevation range and intensity range; the filter survives LOD refreshes.
3. Pick points on the cloud or any 3D surface; read slope distance, horizontal distance, height difference,
   polyline length and polygon area.
4. Draw a section line with a corridor width; view the profile chart; export it as CSV.
5. Desktop: classify ground with a progressive morphological filter, write a DTM GeoTIFF and/or a classified,
   filtered LAS file.
6. Check line of sight between two picked points over terrain, models or 3D Tiles; preview sun shadows at a
   chosen date and time.
7. Import a Wavefront OBJ mesh, convert it to a bounded GLB, and place it in the 3D scene.

## Functional requirements
- **FR-001** Decoders keep the LAS classification and return number for point formats 0–3 and 6–8 (local LAS/LAZ,
  remote COPC, EPT `Classification`/`ReturnNumber` dimensions, Desktop native COPC view frames).
- **FR-002** Colour mode "ASPRS class" uses the standard ASPRS 0–18 table; a legend lists the classes present
  with counts; each class can be hidden and shown.
- **FR-003** Display filters: hidden classes, inclusive elevation range, inclusive intensity range. Filters run on
  every new frame (local, remote LOD, Desktop COPC camera view) without re-reading the source.
- **FR-004** 3D measurement picks the real point position of a point primitive, otherwise the depth-buffer position,
  otherwise the ellipsoid. Results: slope distance, horizontal distance (√(SD²−ΔH²)), ΔH, polyline length (3D and
  horizontal) and horizontal polygon area in a local tangent plane. Self-intersecting polygons are refused.
- **FR-005** Profile: two picked points and a corridor width (0.1–1000 m) select visible points whose
  horizontal offset is within half the width; rows are sorted by station; chart and CSV
  (`station_m,offset_m,height_m,classification,longitude,latitude`).
- **FR-006** Desktop ground filter streams the source twice. Pass 1 builds a lower-envelope grid with
  `surface::rasterize` from non-noise points (ASPRS 7/18 excluded); `pmf::filter` accepts ground cells; pass 2
  sets class 2 for points within a height tolerance of an accepted cell, class 1 for other points of class 0–2,
  and keeps noise and every other class. Memory is bounded by the grid (≤4 M cells), not by point count.
- **FR-007** DTM GeoTIFF: the accepted lower envelope (the minimum ground height per cell) is written with
  `geotiff::elevation`; NaN marks rejected or empty cells; no interpolation. Metre CRS only: WGS84 UTM or a
  native VN-2000 zone.
- **FR-008** LAS export reuses `las_export` (LAS 1.2, format 2) with the source's per-axis scale and offset and
  keeps XYZ, intensity, returns, class, synthetic/key-point/withheld flags (overlap as class 12) and RGB of the
  classified points; point, per-return counts and bounds are back-patched after streaming. Sources with returns
  above 7 or classes above 31 are refused (`LAS12_ATTRIBUTE_RANGE`) before any output is written. Outputs are
  staged next to the destination and atomically renamed onto the path confirmed in the save dialog (replacing
  it only after that confirmation); if a later rename fails, outputs already placed by the run are removed.
- **FR-009** Line of sight samples the straight 3D segment against scene geometry heights and reports
  visible / first obstruction, or undetermined when samples have no height and nothing blocks the line; the
  segment is drawn green up to the obstruction and red after it (grey when undetermined).
- **FR-010** Sun/shadow sets the scene clock to a user date-time, enables globe lighting and the shadow map;
  meshes and 3D Tiles cast shadows. Turning it off restores the previous state.
- **FR-011** OBJ import supports `v` and polygonal `f` records (fan triangulation, negative indices), at most
  100 000 triangles and 10 MiB, and produces a GLB accepted by `parseStaticModel`.
- **FR-012** All new inputs are validated at the boundary; errors are explicit codes or Vietnamese messages.

## Success criteria
- **SC-001** Unit tests cover class decoding (LAS 1.2 and 1.4), filters, legend counts, measurement maths,
  profile selection and CSV, line-of-sight, OBJ→GLB round trip, OVGC v2 frames.
- **SC-002** Rust tests cover PMF-on-points (roof rejected, flat ground kept), DTM grid, classified LAS round trip
  via the `las` crate, and the extended COPC point decode.
- **SC-003** Focused CI (`targeted-development.yml`) and the SPEC 074 Wave 1 desktop workflow are green.

## Out of scope
- Web DTM upload to the raster store (Desktop only in this spec).
- Classification for Desktop LAS/LAZ chunk windows (XYZ-only stream); Desktop COPC camera view carries classes.
- Orthophoto colourisation, viewsheds, volumetric analysis, OBJ materials/textures, editing classes per point.
- Datum or vertical-reference conversion; heights stay as declared by the operator.
