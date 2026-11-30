import {describe, expect, it} from "vitest";
import type {RouteResult} from "./navigation";
import {navigationFile, placeGeoJson, routeGeoJson, routeGeometry} from "./navigation-output";

describe("navigation GeoJSON", () => {
  it("preserves point coordinates and provider provenance in RFC 7946 output", async () => {
    const data = placeGeoJson({
      label: "Biên Hòa",
      point: [106.82, 10.95],
      extent: [106.8, 11, 106.9, 10.8],
      source: "OpenStreetMap / Geoapify",
      attribution: "© OpenStreetMap contributors · Geoapify",
      osm_id: 42,
      osm_type: "node",
    });
    expect(data).not.toHaveProperty("crs");
    const file = navigationFile(data, "openvietgis-place.geojson");
    expect(file.type).toBe("application/geo+json");
    expect(JSON.parse(await file.text()).features[0]).toEqual({
      type: "Feature",
      geometry: {type: "Point", coordinates: [106.82, 10.95]},
      properties: {
        name: "Biên Hòa", source: "OpenStreetMap / Geoapify",
        attribution: "© OpenStreetMap contributors · Geoapify",
        osm_id: "42", osm_type: "node",
      },
    });
  });

  it("uses validated line coordinates, omits duplicate leg joins and retains route statistics", () => {
    const result: RouteResult = {
      attribution: "© OpenStreetMap contributors",
      route: {trip: {
        summary: {length: 2.4, time: 120},
        legs: [{shape: "??_ibE_ibE", maneuvers: []}, {shape: "_ibE_ibE_ibE_ibE", maneuvers: []}],
      }},
    };
    const points = routeGeometry(result);
    expect(points).toEqual([[0, 0], [0.1, 0.1], [0.2, 0.2]]);
    expect(routeGeoJson(result, points, "auto").features[0]).toEqual({
      type: "Feature", geometry: {type: "LineString", coordinates: points},
      properties: {source: "OpenStreetMap / Valhalla", attribution: result.attribution, profile: "auto", distance_km: 2.4, duration_s: 120},
    });
    result.route.trip.summary.time = -1;
    expect(() => routeGeometry(result)).toThrow("Thông tin tuyến đường không hợp lệ.");
  });
});
