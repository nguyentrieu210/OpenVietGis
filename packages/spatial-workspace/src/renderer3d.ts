/**
 * 3D spatial workspace renderer adapter.
 * Owns direct renderer runtime imports, CSS and Mercator projection hooks
 * so tiles3d and mesh-layer stay renderer-agnostic.
 */
import { Marker, MercatorCoordinate } from "maplibre-gl";
import type { CustomLayerInterface, Map as Renderer3dMap } from "maplibre-gl";
import "maplibre-gl/dist/maplibre-gl.css";
import type { PreparedEngine } from "./coordinator";
import type { Scene3dAnalysis } from "./point-analysis";

export { MercatorCoordinate };
export type { CustomLayerInterface, Renderer3dMap };

export type GeographicCamera = Readonly<{
  longitude: number;
  latitude: number;
  zoom: number;
  bearing: number;
  pitch?: number;
}>;
export type GeographicTarget = Readonly<{
  point: [longitude: number, latitude: number];
  extent?: readonly [west: number, south: number, east: number, north: number];
}>;

export type SelectableFootprintEngine = PreparedEngine & {
  select(featureId: string): void;
  selectModel(id: string): void;
  setLayerVisible(id: string, visible: boolean): void;
  getCamera(): GeographicCamera;
  focusLocation(target: GeographicTarget | null): void;
  analysis?: Scene3dAnalysis;
};

export function createMapLocationFocus(map: Renderer3dMap) {
  let marker: Marker | undefined;
  return (target: GeographicTarget | null) => {
    marker?.remove();
    marker = undefined;
    if (!target) return;
    marker = new Marker({ color: "#b91c1c" }).setLngLat(target.point).addTo(map);
    if (target.extent) {
      const [west, south, east, north] = target.extent;
      map.fitBounds([[west, south], [east < west ? east + 360 : east, north]], {
        padding: 48, maxZoom: 18, duration: 500,
      });
    } else {
      map.flyTo({ center: target.point, zoom: Math.max(15, map.getZoom()), duration: 500 });
    }
  };
}

export async function load3dMapRuntime() {
  const { Map, NavigationControl } = await import("maplibre-gl");
  return { Map, NavigationControl };
}
