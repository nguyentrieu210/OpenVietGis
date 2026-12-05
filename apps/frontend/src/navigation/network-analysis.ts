import type {FeatureCollection, MultiPolygon, Polygon} from "geojson";
import {validPoint, type Point, type RouteResult} from "./navigation";

type NetworkResult = {crs: string; source: string; attribution: string};
type Metric = number | null;
export type MatrixResult = NetworkResult & {durations_s: Metric[][]; distances_km: Metric[][]};
export type IsochroneAreas = FeatureCollection<Polygon | MultiPolygon, {minutes: number}>;
export type IsochroneResult = NetworkResult & {areas: IsochroneAreas};
export type OptimizedRoute = NetworkResult & RouteResult & {visit_order: number[]; shape_format: string};

export function locationList(points: Point[]): string {
  return points.map(point => point.map(coordinate => coordinate.toFixed(8)).join(",")).join(";");
}

export function contourMinutes(value: string): number[] {
  const parts = value.split(",").map(part => part.trim());
  if (parts.length > 4 || parts.some(part => !/^\d{1,2}$/.test(part))) return [];
  const minutes = parts.map(Number);
  return new Set(minutes).size === minutes.length && minutes.every(minute => minute >= 1 && minute <= 60)
    ? minutes : [];
}

export function matrixMatches(result: MatrixResult, count: number): boolean {
  const tablesValid = [result.durations_s, result.distances_km].every(table =>
    Array.isArray(table) && table.length === count && table.every(row =>
      Array.isArray(row) && row.length === count && row.every(cell => cell === null || Number.isFinite(cell) && cell >= 0)));
  return result.crs === "EPSG:4326" && tablesValid && result.durations_s.every((row,i) =>
    row.every((duration,j) => (duration === null) === (result.distances_km[i]?.[j] === null)));
}

export function areasMatch(result: IsochroneResult, minutes: number[]): boolean {
  return result.crs === "EPSG:4326" && result.areas?.type === "FeatureCollection" &&
    Array.isArray(result.areas.features) && result.areas.features.length <= 128 &&
    result.areas.features.every(feature => {
      if (feature.type !== "Feature" || !minutes.includes(feature.properties?.minutes)) return false;
      const geometry = feature.geometry;
      const polygons = geometry?.type === "Polygon" ? [geometry.coordinates]
        : geometry?.type === "MultiPolygon" ? geometry.coordinates : [];
      return polygons.length > 0 && polygons.every(polygon => polygon.length > 0 && polygon.every(ring =>
        ring.length >= 4 && ring.every(validPoint) && ring[0]?.[0] === ring.at(-1)?.[0] && ring[0]?.[1] === ring.at(-1)?.[1]));
    });
}

export function optimizedStopOrder(result: OptimizedRoute, count: number): number[] {
  const order = result.visit_order;
  if (result.crs !== "EPSG:4326" || result.shape_format !== "polyline6" || !Array.isArray(order) ||
      order.length !== count || order[0] !== 0 || order.at(-1) !== count - 1 ||
      new Set(order).size !== count || order.some(index => !Number.isInteger(index) || index < 0 || index >= count)) {
    throw new Error("Thứ tự tuyến tối ưu không hợp lệ.");
  }
  return order.slice(1, -1).map(index => index - 1);
}
