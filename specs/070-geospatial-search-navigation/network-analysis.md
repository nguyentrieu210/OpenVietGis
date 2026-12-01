# Navigation network analysis

The Rust API requires a human session for these read-only operations. Points use EPSG:4326 with longitude first. Location lists separate pairs with semicolons. All three operations accept the existing routing profile values and default to `auto`. Responses identify the source and credit OpenStreetMap contributors.

| Endpoint | Query | Result |
| --- | --- | --- |
| `GET /api/v1/routing/matrix` | `sources` and `targets`, independently one to ten points | `durations_s` and `distances_km` arrays in source-row, target-column order. A null cell represents a missing route. Zero is a valid result. |
| `GET /api/v1/routing/isochrone` | `lon`, `lat` and `minutes`, one to four distinct integers from 1 to 60 separated by commas | `areas`, a GeoJSON feature collection with Polygon or MultiPolygon geometry and a `minutes` property. An interval can return multiple areas or none. |
| `GET /api/v1/routing/optimize` | `locations`, three to ten points with fixed first and last points | `visit_order`, a zero-based permutation of the input points, and the standard route preview with polyline6 legs. |

The operator's `OVG_VALHALLA_URL` selects the provider. The gateway forwards only validated locations, profiles and intervals to fixed Valhalla paths. It uses the shared connection, response size and request time limits, with at most two network analyses in flight per API process. Responses use `Cache-Control: no-store`. An absent provider or invalid provider response returns a controlled service error. [Valhalla matrix](https://valhalla.github.io/valhalla/api/matrix/) · [Valhalla isochrones](https://valhalla.github.io/valhalla/api/isochrone/) · [Valhalla optimized route](https://valhalla.github.io/valhalla/api/optimized/)

In the map's directions panel, **Phân tích mạng** uses A, the stops and B for both axes of the matrix. The isochrone uses A and the selected time intervals. Its polygons can be downloaded as GeoJSON with interval and attribution. Optimization applies the returned stop order and previews its route, keeping A and B fixed. The panel keeps the existing route when a network analysis fails. Changing the itinerary or closing the panel clears its transient results.

Qualification requires authenticated checks using the configured Valhalla image and a pinned Vietnam graph. Verify directed matrix values and unreachable pairs, the returned intervals and geometry, optimized stop order and fixed endpoints, vehicle restrictions, provider outages, and latency under the expected concurrent load.
