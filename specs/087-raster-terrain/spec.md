# SPEC 087 — Production raster and terrain analysis on the Web
**Status:** Active. API and worker integrated on `main` (Rust Platform CI "Native raster worker" green at `42d8cb20`). The Web UI is now OpenViet-Framework (PR #248) and lacks interpolate, rasterize and the profile, streams and polygonize reports ([tasks.md](tasks.md)).
**Goal:** close the main raster/terrain gaps versus QGIS and ArcGIS Spatial Analyst for Web projects, at the
source resolution, through the existing pipeline: Web UI → `apps/api-rust` raster routes → `ovg-raster-worker`
(GDAL/PROJ subprocess, bounded memory/CPU) → project raster layers (COG + XYZ tiles) or GeoJSON reports.

## Workflows
1. A surveyor imports a VN-2000 DEM (for example EPSG:9210, VN-2000 / TM-3 105-45) and analyses it without
   reprojecting outside the product. Map tiles are still rendered in Web Mercator.
2. A user reprojects a raster to a chosen EPSG code with a chosen resampling method and saves it as a layer.
3. A user derives slope, aspect, hillshade (own sun azimuth/altitude), curvature, viewshed, flow direction,
   flow accumulation, watersheds, stream lines, cut/fill volumes, an elevation profile and a DEM from points,
   all at the real DEM resolution.
4. A user converts rasters and vectors: polygonize a classified raster into a project layer, rasterize a
   vector layer, and reclassify values with a table.
5. A user georeferences a scanned map with affine, polynomial (order 2, 3) or thin plate spline transforms
   and reviews per-point residuals before saving.
6. A large raster keeps full detail when zoomed in.

## Functional requirements
- **FR-001** The worker accepts any raster whose CRS resolves to an EPSG projected or geographic CRS, including
  VN-2000 (4756, 3405, 3406, 5896–5899, 9205–9218). A CRS whose definition differs from its EPSG code, or
  that has no EPSG code, is refused. Geographic CRSs are refused for metric terrain tools; tools that report
  slopes, lengths, areas or volumes also refuse a CRS whose scale error at the DEM exceeds 0.5% (Web Mercator).
- **FR-002** `reproject` warps a raster to a user EPSG code with `near`, `bilinear`, `cubic`, `cubicspline`,
  `lanczos`, `average` or `mode` resampling, keeping every band with its type and NoData.
- **FR-003** Slope, aspect and hillshade use Horn's 3×3 method at full resolution; hillshade takes sun azimuth
  [0, 360) and altitude [0, 90]. Raster edges and incomplete neighbourhoods are NoData.
- **FR-004** `curvature` returns the standard (ArcGIS) total curvature, in 1/100 z-units.
- **FR-005** `viewshed` uses GDAL viewshed from an observer (WGS84 point, observer/target heights, optional
  maximum distance). Output 1 = visible, 0 = not visible.
- **FR-006** `flow_direction` (D8, ArcGIS codes 1–128, 0 = outlet), `flow_accumulation` (contributing cells,
  including the cell) and `watershed` (all basins, or the area draining to a pour point) reuse the shared
  priority-flood router. Report `streams` returns D8 reaches above an area threshold as WGS84 GeoJSON.
- **FR-007** `cut_fill` computes after − before against a second DEM on the same grid or a constant level,
  returning the change raster plus cut, fill and net volumes (m³) from the shared volume accumulator.
- **FR-008** Report `profile` samples a project DEM along a WGS84 line at a chosen step (bilinear).
- **FR-009** `interpolate` builds a DEM from WGS84 points with IDW (nearest-neighbour search) or a TIN
  (Delaunay, linear) at a user pixel size in a user projected CRS.
- **FR-010** Report `polygonize` turns a raster band into WGS84 polygons with a `value` attribute that the UI can
  import as a project layer. `rasterize` burns a WGS84 vector layer (constant or numeric attribute) into a
  raster. `reclassify` maps value ranges `[min, max)` to new values; unmatched cells become NoData.
- **FR-011** Georeferencing supports affine, polynomial order 2 (≥ 6 points), order 3 (≥ 10 points) and thin
  plate spline, in EPSG:4326, EPSG:3857 or any projected EPSG CRS, and returns residuals in map units and pixels.
- **FR-012** Stored layers keep a tile pyramid up to the native zoom for rasters within the 20 million pixel
  limit (tile cap raised from 192 to 1024). Tiles past 192 are made only while the job is under 50 s, so a
  slow job keeps a lower maxzoom instead of exceeding the CPU limit.
- **FR-013** All existing bounds remain: file sizes, pixel counts, CPU/memory limits, CSRF, project roles, quota.

## Success criteria
- **SC-001** Worker tests prove a VN-2000 DEM is accepted for store, terrain preview and reports; a CRS without
  EPSG code is refused.
- **SC-002** Every new method has worker or library unit tests on small synthetic rasters with known values.
- **SC-003** Shared terrain algorithms live once in `crates/ovg-terrain`, used by photogrammetry and the worker;
  their previous tests still pass.
- **SC-004** Focused CI (`targeted-development.yml`), including the native raster worker tests, is green.

## Out of scope
Hydraulic or rainfall models, D-infinity routing, sink depth reports, kriging and splines, profile/plan
curvature, cumulative or multi-observer viewsheds, on-demand tiles from COG, desktop-only tools.
