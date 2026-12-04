import {useCallback, useState} from "react";
import type {Map as SurfaceMap, ErrorEvent as MapErrorEvent} from "../../web-next/src/map-surface";

export type BasemapId = "google-roadmap" | "google-satellite" | "google-hybrid" | "eox-terrain" | "none";
type TileSource = {url: string; maxZoom: number; attribution: string};
type Basemap = {id: BasemapId; vi: string; en: string; source?: TileSource};

function google(mode: "m" | "s" | "y"): TileSource {
  return {
    url: "https://mt0.google.com/vt?lyrs=" + mode + "&x={x}&y={y}&z={z}&hl={lang}",
    maxZoom: 20,
    attribution: '<a href="https://maps.google.com/" target="_blank" rel="noopener">© Google Maps</a>'
  };
}

export const basemaps: readonly Basemap[] = [
  {id: "google-roadmap", vi: "Google · Đường phố", en: "Google · Streets", source: google("m")},
  {id: "google-satellite", vi: "Google · Vệ tinh", en: "Google · Satellite", source: google("s")},
  {id: "google-hybrid", vi: "Google · Vệ tinh có nhãn", en: "Google · Satellite with labels", source: google("y")},
  {id: "eox-terrain", vi: "EOX · Địa hình sáng", en: "EOX · Terrain Light", source: {
    url: "https://tiles.maps.eox.at/wmts/1.0.0/terrain-light_3857/default/g/{z}/{y}/{x}.jpg",
    maxZoom: 14,
    attribution: '© <a href="https://www.openstreetmap.org/copyright">OpenStreetMap contributors</a> &amp; others · © <a href="https://maps.eox.at/">EOX</a>'
  }},
  {id: "none", vi: "Không dùng nền", en: "No basemap"}
];
export function basemapById(id: BasemapId) {
  return basemaps.find(option => option.id === id)!;
}

type Request = {id: BasemapId};
export function useBasemapChoice(account: string, organization?: string, project?: string) {
  const key = "ovg:basemap:v1:" + JSON.stringify([account, organization, project]);
  const [request, setRequest] = useState<Request>(() => {
    let id: BasemapId = "eox-terrain";
    try { const saved = localStorage.getItem(key); id = basemaps.find(option => option.id === saved)?.id ?? id; } catch { /* Optional preference. */ }
    return {id};
  });
  const [active, setActive] = useState<BasemapId>("none");
  const [result, setResult] = useState<{request: Request; ok: boolean} | null>(null);
  const finish = useCallback((next: Request, ok: boolean) => {
    if (ok) {
      setActive(next.id);
      try { localStorage.setItem(key, next.id); } catch { /* The map still works without storage. */ }
    }
    setResult({request: next, ok});
  }, [key]);
  const pending = result?.request !== request;
  return {active, request, pending, failed: !pending && !result?.ok, choose: (id: BasemapId) => setRequest({id}), finish};
}

const rasterId = (id: BasemapId) => "basemap-" + id;

// A replacement loads underneath the current raster. Only committed rasters outlive this request.
export function switchBasemap(map: SurfaceMap, id: BasemapId, lang: "vi" | "en", done: (ok: boolean) => void) {
  const previous = basemaps.find(option => map.getLayer(rasterId(option.id)));
  const source = basemapById(id).source;
  const target = rasterId(id);
  function remove(layer: string) {
    if (!map.getStyle()) return;
    if (map.getLayer(layer)) map.removeLayer(layer);
    if (map.getSource(layer)) map.removeSource(layer);
  }
  if (!source || previous?.id === id) {
    if (!source && previous) remove(rasterId(previous.id));
    done(true);
    return;
  }
  let finished = false, receivedTile = false;
  const timer = window.setTimeout(() => complete(false), 18000);
  function unsubscribe() {
    clearTimeout(timer);
    map.off("sourcedata", loaded);
    map.off("error", failed);
    map.off("idle", check);
  }
  function complete(ok: boolean) {
    if (finished) return;
    finished = true;
    unsubscribe();
    if (!ok) remove(target);
    else if (previous) remove(rasterId(previous.id));
    done(ok);
  }
  function check() {
    if (!finished && receivedTile && map.getSource(target) && map.isSourceLoaded(target)) complete(true);
  }
  function loaded(event: {sourceId?: string; tile?: {state?: string}}) {
    if (event.sourceId !== target) return;
    if (event.tile?.state === "loaded") receivedTile = true;
    queueMicrotask(check);
  }
  function failed(event: MapErrorEvent) {
    if ("sourceId" in event && event.sourceId === target) queueMicrotask(() => complete(false));
  }
  map.on("sourcedata", loaded);
  map.on("error", failed);
  map.on("idle", check);
  try {
    const firstOverlay = map.getStyle().layers.find(layer => layer.id !== "paper");
    map.addSource(target, {type: "raster", tiles: [source.url.replace("{lang}", lang)], tileSize: 256,
      maxzoom: source.maxZoom, attribution: source.attribution});
    map.addLayer({id: target, type: "raster", source: target, paint: {"raster-fade-duration": 0}}, firstOverlay?.id);
  } catch { complete(false); }
  return () => {
    if (finished) return;
    finished = true;
    unsubscribe();
    remove(target);
  };
}
