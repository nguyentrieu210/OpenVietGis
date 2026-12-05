import type {FeatureCollection, LineString, Point as GeoJsonPoint} from "geojson";
import {decodeRoute, validPoint, type Place, type Point, type RouteResult, type RouteTrip} from "./navigation";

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

export type RouteChoice = {trip: RouteTrip; points: Point[]};

function routeGeometry(trip: RouteTrip): Point[] {
  if (![trip.summary.length, trip.summary.time].every(value => Number.isFinite(value) && value >= 0)) {
    throw new Error("Thông tin tuyến đường không hợp lệ.");
  }
  const points: Point[] = [];
  for (const leg of trip.legs) {
    if (typeof leg.shape !== "string") throw new Error("Hình học tuyến không hợp lệ.");
    for (const point of decodeRoute(leg.shape)) {
      const last = points.at(-1);
      if (!last || point[0] !== last[0] || point[1] !== last[1]) points.push(point);
    }
  }
  if (points.length < 2) throw new Error("Tuyến đường không có đủ tọa độ.");
  return points;
}

export function routeChoices(result: RouteResult): RouteChoice[] {
  const main = result.route.trip;
  const choices = [{trip: main, points: routeGeometry(main)}];
  const alternates = result.route.alternates;
  if (!Array.isArray(alternates)) return choices;

  for (const alternate of alternates.slice(0, 2)) {
    try {
      const {trip} = alternate;
      const points = routeGeometry(trip);
      const duplicate = choices.some(choice => choice.points.length === points.length &&
        choice.points.every(([lon, lat], index) => lon === points[index]?.[0] && lat === points[index]?.[1]));
      if (!duplicate) choices.push({trip, points});
    } catch {
      // A malformed alternate cannot invalidate a usable primary route.
    }
  }
  return choices;
}

export function routeGeoJson(choice: RouteChoice, provenance: Pick<RouteResult, "source" | "attribution">, profile: string): FeatureCollection<LineString> {
  return {
    type: "FeatureCollection",
    features: [{
      type: "Feature",
      geometry: {type: "LineString", coordinates: choice.points},
      properties: {
        source: provenance.source ?? "OpenStreetMap / Valhalla",
        attribution: provenance.attribution || osmAttribution,
        profile,
        distance_km: choice.trip.summary.length,
        duration_s: choice.trip.summary.time,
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
