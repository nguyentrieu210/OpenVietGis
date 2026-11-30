import type {FeatureCollection, LineString, Point as GeoJsonPoint} from "geojson";
import {decodeRoute, validPoint, type Place, type Point, type RouteResult} from "./navigation";

export const osmAttribution = "© OpenStreetMap contributors";
const mimeType = "application/geo+json";

export function placeGeoJson(place: Place): FeatureCollection<GeoJsonPoint> {
  if (!validPoint(place.point)) throw new Error("Tọa độ địa điểm không hợp lệ.");
  return {
    type: "FeatureCollection",
    features: [{
      type: "Feature",
      geometry: {type: "Point", coordinates: place.point},
      properties: {
        name: place.label,
        source: place.source,
        ...(place.attribution ? {attribution: place.attribution} : {}),
        ...(Number.isSafeInteger(place.osm_id) ? {osm_id: String(place.osm_id)} : {}),
        ...(typeof place.osm_type === "string" ? {osm_type: place.osm_type} : {}),
      },
    }],
  };
}

export function routeGeometry(result: RouteResult): Point[] {
  const trip = result.route.trip;
  if (![trip.summary.length, trip.summary.time].every(value => Number.isFinite(value) && value >= 0)) {
    throw new Error("Thông tin tuyến đường không hợp lệ.");
  }
  const points: Point[] = [];
  for (const leg of trip.legs) {
    for (const point of decodeRoute(leg.shape)) {
      const last = points.at(-1);
      if (!last || point[0] !== last[0] || point[1] !== last[1]) points.push(point);
    }
  }
  if (points.length < 2) throw new Error("Tuyến đường không có đủ tọa độ.");
  return points;
}

export function routeGeoJson(result: RouteResult, coordinates: Point[], profile: string): FeatureCollection<LineString> {
  return {
    type: "FeatureCollection",
    features: [{
      type: "Feature",
      geometry: {type: "LineString", coordinates},
      properties: {
        source: result.source ?? "OpenStreetMap / Valhalla",
        attribution: result.attribution || osmAttribution,
        profile,
        distance_km: result.route.trip.summary.length,
        duration_s: result.route.trip.summary.time,
      },
    }],
  };
}

export function navigationFile(data: FeatureCollection, filename: string): File {
  return new File([JSON.stringify(data)], filename, {type: mimeType});
}

export function downloadNavigationFile(file: File) {
  const url = URL.createObjectURL(file);
  const link = document.createElement("a");
  link.href = url;
  link.download = file.name;
  link.click();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}
