# Provider configuration and rollout (operator checklist)
- Acquire Vietnam OSM PBF and record its checksum/date; build Photon index and Valhalla routing graph in isolated provider infrastructure. Optional Nominatim index is a later slice. Pin images to immutable digests, benchmark resources, and use an isolated private service network.
- Set OVG_PHOTON_URL and OVG_VALHALLA_URL to root origins reachable by the API container. Empty settings return controlled 503; internal locator remains usable. Do not use the public Nominatim or demonstration servers for autocomplete/production traffic.
- Verify Photon /api/?q=... and /reverse?lon=...&lat=... return GeoJSON, and Valhalla /route?json=... returns trip with polyline6. Check Vietnam coverage, motorcycle/truck access constraints and route steps.
- Preserve attribution, provider dataset timestamp and rollback snapshot. Restrict service ports to the gateway; keep upstream destinations operator-controlled, never user-selected.
- Do not enable on live before authenticating API calls, validating provider responses, measuring latency/capacity, and reviewing security. No provider was provisioned by the initial code slice.

## Vietnamese search terms

Suggestion and forward endpoints compose Unicode to NFC and normalize spacing before sending the term to the provider. Complete administrative components such as `TP.HCM`, `Ha Noi` and `Đà Nẵng` resolve to their Vietnamese names. A complete city designator also works after a street address without a comma. Historical place names and free-form street text go to the geocoder directly. General unaccented street matching depends on the configured provider's index. Verify coverage with both spellings before promoting a snapshot.

The normalization adds no upstream request. The Photon adapter asks for Vietnamese results and keeps the existing longitude/latitude bias. Photon can fall back to an available local name. [Photon 1.3.0 API](https://github.com/komoot/photon/blob/1.3.0/docs/api-v1.md#adjust-language)

## Route alternatives and instructions

`GET /api/v1/routing/route` returns `alternatives_supported: true` for a Valhalla itinerary with exactly two endpoints. The web client requests `alternatives=2` when the user asks for more routes. Valhalla may return fewer choices, including zero. Each choice is a separate `route.alternates[].trip`; selecting one updates the map, directions, summary and GIS output together. Geoapify and Valhalla itineraries with intermediate stops expose `alternatives_supported: false` for this action. [Valhalla API](https://valhalla.github.io/valhalla/api/route/api-reference/#directions-options)

Providers send their English instructions. The web panel shows Vietnamese cues for documented maneuver types and keeps the original provider wording with road and signage details. It uses the provider's exit number for Valhalla roundabouts when available. Verify left/right, roundabouts, destination side and vehicle access against real Vietnamese staging routes. [Valhalla maneuver reference](https://valhalla.github.io/valhalla/api/route/api-reference/#trip-legs-and-maneuvers) · [Geoapify routing documentation](https://apidocs.geoapify.com/docs/routing/)
