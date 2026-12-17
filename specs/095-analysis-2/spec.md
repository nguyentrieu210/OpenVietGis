# SPEC 095 — Vector analysis toolbox, part 2 (tools SPEC 089 left out)
**Status:** Integrated on `main` (registry, PostGIS jobs, migration 0075, parity fixture). Builds on SPEC 089. PR #248 removed the Desktop host: FR-009's Desktop half is now the shared engine (`ovg_mobile_engine::processing::run`, reached through `crates/ovg-mobile-ffi`), and the toolbox, batch and modeler live in OpenViet-Framework `packages/workbench/src/gis`. Open work: [tasks.md](tasks.md).

## Goal
Register the remaining QGIS/ArcGIS analysis tools in the shared vector registry
(`crates/ovg-processing`) so each runs on Web (PostGIS job) and Desktop/mobile
(`ovg_mobile_engine::processing::run`) from one definition, and appears in the toolbox,
the processing workbench and the modeler.

## Functional requirements
- FR-001 Registry adds `voronoi`, `delaunay`, `distance_matrix`, `hotspot`, `kde_heatmap`, `idw`,
  `kriging`, `split_by_attribute` and `topology_check`, with strict `parameters_schema` validation
  (SPEC 089 FR-002). String parameters are length-bounded; `hotspot.distance` may be null only
  with k-nearest weights.
- FR-002 Voronoi cells keep the point ids and attributes and are clipped to the input envelope grown
  by `buffer_percent` of its larger side. Fewer than two distinct points give no cells.
- FR-003 Delaunay triangles carry `point_a`, `point_b`, `point_c` (vertex feature ids, byte order).
  Coincident points map to the smallest id. Cocircular input has no unique answer.
- FR-004 Distance matrix: per input point the `max_targets` nearest overlay points (ties by id), with
  `distance`. Bounded by the job row limits (n × min(k, m)).
- FR-005 Hot spot (Getis-Ord Gi*) on a numeric field with binary distance-band or k-nearest weights
  (self included), on feature centroids. Publishes `gi_z` and two-sided normal `gi_p`; features
  without a number get nulls and do not enter the statistics.
- FR-006 KDE heatmap (quartic kernel, QGIS "raw" scaling), IDW and ordinary kriging write a grid
  Polygon layer (`density`, `value`, `variance`). One grid rule for all three: input extent (plus the
  KDE radius), square cells of `cell_size`, at most 4096 cells; zero-density KDE cells are omitted.
  IDW and kriging reuse the SPEC E08 preview code (`ovg-spatial::professional_preview`), not a copy.
- FR-007 Split by attribute: a job publishes the features whose field text equals `value` (ids and
  attributes kept). One layer per value is a batch of jobs (workbench batch, up to 20).
- FR-008 Topology check publishes a Point error layer: `invalid` (envelope centre), `overlap`
  (interiors share area; centroid, `area`, `other_feature_id`), `gap` (hole of the layer union;
  centroid, `area`) and `dangle` (open line end touching no other feature). The engine is a pure
  `geo` module in `ovg-mobile-engine` so Desktop can call it directly.
- FR-009 Numeric-sample tools (hotspot, KDE, IDW, kriging) run the same Rust code on both hosts
  (`ovg_processing::sample_analysis`); Web loads the samples with PostGIS. Geometry tools run
  PostGIS SQL on Web and `geo` on Desktop/mobile.
- FR-010 Web input bounds: hot spot, KDE and IDW at most 5000 features, kriging at most 256 samples,
  pairwise geometry tools at most 5000 features, distance matrix at most 5000 × 5000 input × overlay
  pairs; refused before any work. Sample values are bounded by ±1e15 (VND prices fit).
- FR-011 Migration `0075_processing_analysis_2` (parent `0074_project_data_rules`) extends
  `ck_processing_algo` with the nine ids. 0073 and 0074 are reserved for other open branches; the
  later merge re-chains `down_revision`.

## Success criteria
- SC-001 Hand-computed unit tests for each tool; the shared parity fixture gains a case per tool and
  is checked offline by the mobile engine and against real PostGIS in CI.
- SC-002 Registry tests cover the new defaults, bounds, string lengths and the hotspot weight rule.
- SC-003 `targeted-development.yml` and the SPEC 089 parity workflow are green.

## Out of scope
- Multi-layer job output (split publishes one layer per job).
- Weighted KDE, other kernels, anisotropic or user-fitted variograms.
- Topology rules between two layers (Web `/pro/topology` keeps them).
