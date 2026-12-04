import type {Map as MapSurface} from "../../../../web-next/src/map-surface";
import type {StudioRow} from "../../../../web-next/src/studio-contract";
import {validXY,type XY} from "../../../../web-next/src/editing/digitizing";
import {indexedSnapCandidates} from "../../../../web-next/src/snap-spatial-index";
import {findScreenSnap,type Segment} from "../../../../web-next/src/SnapMath";
import type {GisWorkspace} from "./context";
import {currentHit} from "./map-interaction";

/** Rendered tiles identify candidates only. Snap against the pinned feature geometry. */
export function snapVertex(map:MapSurface, raw:XY, state:GisWorkspace, rows:ReadonlyMap<string,StudioRow>) {
  const draft=state.editDraft;
  if(!draft || !validXY(raw))return null;
  const entry=state.entries.get(draft.layer);
  if(!entry || draft.source!==entry.layer.source_id || draft.content!==entry.layer.source.content_revision ||
     draft.schema!==entry.layer.source.schema_revision)return null;
  return snapLayerPoint(map,raw,state,rows,draft.layer,draft.fid);
}

/** Shared same-layer snap for both digitizing and vertex drag. Only pinned complete geometries qualify. */
export function snapLayerPoint(map:MapSurface,raw:XY,state:GisWorkspace,rows:ReadonlyMap<string,StudioRow>,layerId:string,excludeFid?:string) {
  const entry=state.entries.get(layerId);
  if(!entry||!validXY(raw)||!state.access.full||!entry.layer.capabilities.some(c=>c.name==="feature_read"&&c.available&&c.actor_authorized))return null;
  const layer=entry.layer;
  const id="layer-"+layerId;
  if(!map.getLayer(id) || !state.mapDraft.references.some(r=>r.layer_id===layerId && r.visible))return null;
  const target=map.project(raw), radius=10;
  const hits=map.queryRenderedFeatures([[target.x-radius,target.y-radius],[target.x+radius,target.y+radius]],{layers:[id]});
  const visible=new Set([layerId]);
  const vertices:XY[]=[], segments:Segment[]=[], seen=new Set<string>();
  const center=map.getCenter(), canvas=map.getCanvas();
  const signature=[center.lng,center.lat,map.getZoom(),map.getBearing(),map.getPitch(),canvas.width,canvas.height].join(":");
  for(const hit of hits) {
    const identity=currentHit(hit,state.entries,visible);
    if(!identity || identity.fid===excludeFid || seen.has(identity.fid))continue;
    seen.add(identity.fid);
    const row=rows.get(JSON.stringify([layerId,identity.fid]));
    if(!row?.geometry || row.layer.source_id!==layer.source_id || row.layer.source.content_revision!==layer.source.content_revision ||
       row.layer.source.schema_revision!==layer.source.schema_revision)continue;
    const candidates=indexedSnapCandidates(map,signature,row.geometry,p=>{
      if(!validXY(p))return null;
      const q=map.project([p[0]!,p[1]!]);return [q.x,q.y];
    },false,[target.x,target.y],radius);
    for(const v of candidates.vertices)vertices.push(v);
    for(const s of candidates.segments)segments.push(s);
  }
  const best=findScreenSnap([target.x,target.y],radius,"both",vertices,segments);
  if(!best)return null;
  const p=map.unproject(best.point).wrap(), point:XY=[p.lng,p.lat];
  return validXY(point) ? {point,kind:best.kind} : null;
}
