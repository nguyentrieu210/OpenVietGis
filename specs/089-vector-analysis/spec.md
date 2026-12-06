# SPEC 089 — Vector analysis toolbox (QGIS Processing / ArcGIS geoprocessing parity)
**Status:** Active requirement. Implementation evidence lives in the PR, not here.

## Goal
Widen the shared vector processing registry so common QGIS/ArcGIS analysis tools run from one
definition on both hosts: Web (PostGIS SQL in `ovg-storage::processing_jobs`) and Desktop/mobile
(`geo` crate in `ovg_mobile_engine::processing::run`). New tools appear automatically in the
processing toolbox, the processing workbench and the modeler.

## Workflows
1. A GIS user opens the toolbox, picks a tool (for example Centroids), chooses input (and overlay)
   layers and parameters from a form that follows the registry `parameters_schema`, and runs it.
   The result is a new layer with explicit CRS and lineage to its source features.
2. A modeler user chains new tools with existing ones (e.g. Simplify → Buffer → Count points).
3. A Desktop/mobile user runs the same algorithm id offline with the same parameters and gets an
   equivalent result.

## Functional requirements
- FR-001 Registry adds: `symmetric_difference`, `merge_layers`, `centroids`, `convex_hull`,
  `simplify`, `smooth`, `densify`, `line_intersections`, `count_points_in_polygon`,
  `nearest_neighbour`, `points_along_lines`, `locate_points_on_lines`, `dbscan`, `kmeans`.
- FR-002 Each new id has a descriptor, a `parameters_schema`, and strict server-side validation:
  unknown keys, wrong JSON types and out-of-range values are rejected without coercion.
- FR-003 Geometry families are checked at the boundary (submit and execution on Web, `run` on
  mobile): e.g. count points needs Polygon input + Point overlay; clustering needs Point input.
- FR-004 Outputs keep the input CRS (overlay layers are reprojected only through approved
  pipelines) and are single-family, single-part, valid, with at most 4096 vertices per feature.
- FR-005 Unary shape tools (centroids, convex hull, simplify, smooth, densify) keep source feature
  ids and attributes. Other tools publish `source_feature_id`, optional `overlay_feature_id`,
  tool fields (`point_count`, `distance`, `measure`, `cluster_id`, …) and prefixed source fields.
- FR-006 Distances, tolerances and lengths are in layer CRS units (as QGIS does); the UI says so.
- FR-007 Simplify and smooth never publish an invalid geometry: if the result is invalid, changes
  type or loses a ring, the original geometry is kept. Densify and points-along-lines refuse work that would exceed
  4096 vertices/points per feature before computing it.
- FR-008 Cluster ids are deterministic on both hosts: clusters are numbered 1..k by their smallest
  source feature id (byte order); DBSCAN noise has a null cluster id. K-means runs the same
  algorithm on both hosts: PostGIS `ST_ClusterKMeans` (farthest-point start, then Lloyd
  iterations; k above the point count is lowered to it), with points fed in feature-id order;
  the mobile executor ports it step for step, so partitions match.
- FR-009 The toolbox, processing workbench and modeler list every registry tool the server
  advertises; parameter fields, bounds and defaults for new tools follow `parameters_schema`
  (one client table mirrors it for labels and offline checks; the server re-validates).
- FR-010 The public signature of `ovg_mobile_engine::processing::run` is unchanged.

## Success criteria
- SC-001 Unit tests with small fixtures and hand-computed answers for every new algorithm, on
  both executors.
- SC-002 One shared parity fixture (`crates/ovg-processing/tests/fixtures/vector_analysis_parity.json`)
  is checked by the mobile engine offline and by the Web SQL against real PostGIS in CI; both must
  match the expected geometry within the stated tolerance (Hausdorff distance) and attributes.
- SC-003 Registry validation tests cover defaults, bounds and rejection of coercible strings.
- SC-004 Focused CI (`targeted-development.yml`) and the PostGIS parity workflow are green.

## Out of scope (this iteration)
- `split_by_attribute` (needs multi-layer job output), `voronoi`/`delaunay` (mobile `geo` build has
  no `spade`; GEOS envelope clipping parity), Getis-Ord Gi*, KDE heatmap, IDW/kriging promotion,
  distance matrix. They stay unregistered rather than half-implemented.
- Geodesic (ellipsoidal) measures; reproject to a metric CRS first.
- Migrating the separate Desktop `w3_geometry` registry (owned by the Desktop migration).
