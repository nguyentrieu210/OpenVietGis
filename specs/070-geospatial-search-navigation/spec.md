# SPEC 070 — Unified Geospatial Search, Places & Navigation
Parent roadmap: R004 workspace, R007 query, R010 external sources; R005/R008 for export/network analysis.
Status: implementation candidate, not accepted.
## User stories
- Find OSM addresses, places and POIs in Vietnamese, with or without diacritics; suggest while typing, bias to current viewport, identify source/accuracy, fly to point or extent in 2D/3D.
- Search coordinates with explicit CRS, project features and authorized module providers without leaking tenant data. Core must not depend on house numbering.
- Reverse geocode clicked coordinates; copy/save places; route from/to chosen locations with waypoints, vehicle profiles, alternatives, steps, distance/duration and route preview.
- Export route and places to GIS; offer matrix, isochrone and route optimization and MCP tools.
## Contracts
Authenticated API at /api/v1; fixed operator-configured Photon/Nominatim/Valhalla endpoints, no user-controlled upstream URL; bounded inputs, responses, timeouts and concurrency; fail closed if absent. EPSG:4326 longitude/latitude for geographic requests. No public OSM autocomplete service. Attribute © OpenStreetMap contributors; preserve provenance; no guaranteed street-number coverage or live traffic.

Personal place bookmarks use the [account and project snapshot contract](bookmarks.md).

Layer and feature lookup uses the [authorized project locator contract](project-locator.md).

The navigation panel and API use the [network analysis contract](network-analysis.md) for time and distance matrices, areas reachable from the origin, and fixed-endpoint route optimization.
## Acceptance
Provider mock and real Vietnam data tests; no cross-tenant access; malformed inputs rejected; provider outages preserve internal locator; camera and route overlay tests; accessibility and keyboard tests; P95 suggest 300ms, geocode/reverse 500ms, route 2s under documented workload. Test import/update/rollback and attribution before live rollout.

## Map-first navigation experience
The GIS toolbar toggles an in-map, non-modal search and directions panel. The map remains interactive, and selecting a place immediately focuses it and displays a marker without closing the panel. Route results display an A/B endpoint pair and line with a summary and instructions retained alongside the map. The user can select A/B through the map context menu without losing the other endpoint, reverse them, or explicitly grant browser geolocation permission for the origin. Closing the panel or leaving authorized GIS mode clears transient route and place overlays. The layout must remain usable in narrow map viewports and must not imply live traffic or provider coverage beyond available data.
