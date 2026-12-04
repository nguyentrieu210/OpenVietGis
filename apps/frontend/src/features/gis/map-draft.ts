import type {MapLayerReference, MapStyle, MapViewpoint} from "../../../../../packages/client-sdk/src/maps";
import {readCamera} from "../../../../web-next/src/map-render-plan.ts";
import type {WorkbenchFeaturePanel} from "../../feature-panels";

export type LayerPatch = Partial<Pick<MapLayerReference, "visible" | "display" | "group" | "style">>;

export function captureViewpoint(camera:unknown):MapViewpoint | null {
  const valid=readCamera(camera);
  return valid ? {crs:4326,longitude:valid.center[0],latitude:valid.center[1],zoom:valid.zoom,
    bearing:valid.bearing,pitch:valid.pitch} : null;
}

export function mapReferences(original: readonly MapLayerReference[], topFirst: readonly string[],
  edits: ReadonlyMap<string, LayerPatch>, defaultStyle: MapStyle): MapLayerReference[] {
  const originals = new Map(original.map(ref => [ref.layer_id, ref]));
  const editable = new Set(topFirst);
  const ordered = [...topFirst].reverse().filter(id => originals.has(id) || edits.has(id)).map(id => {
    const base = originals.get(id) ?? {layer_id: id, visible: false, style: defaultStyle};
    const patch = edits.get(id);
    return patch ? {...base, ...patch, ...(patch.display && {display: {...base.display, ...patch.display}})} : base;
  });
  let index = 0;
  const result = original.map(ref => editable.has(ref.layer_id) ? ordered[index++]! : ref);
  return [...result, ...ordered.slice(index)];
}

export function panelContributions(panels: readonly WorkbenchFeaturePanel[], reserved: readonly string[], commands: readonly string[] = []) {
  const validId = (id: unknown) => typeof id==="string" && /^[a-zA-Z0-9][a-zA-Z0-9_.:-]{0,95}$/.test(id) && !(id in Object.prototype);
  const ids = new Set([...reserved,...commands]);
  const duplicates = new Set<string>();
  for (const panel of panels) {
    if(!panel || !validId(panel.id))continue;
    if (ids.has(panel.id)) duplicates.add(panel.id);
    ids.add(panel.id);
  }
  return panels.filter(p => p && validId(p.id) && !duplicates.has(p.id)
    && [p.title?.en, p.title?.vi].every(t => typeof t==="string" && t.trim() && t.length <= 160)
    && (typeof p.component==="function" || (p.component && typeof p.component==="object" && "$$typeof" in p.component))
    && (p.referencePanel===undefined || (validId(p.referencePanel) && p.referencePanel!==p.id))
    && (p.placement===undefined || ["left","right","below","above","within"].includes(p.placement))
    && [p.initialHeight,p.initialWidth].every(n=>n===undefined || (Number.isFinite(n) && n>0 && n<=100000))
  ).slice(0, 64 - reserved.length);
}
