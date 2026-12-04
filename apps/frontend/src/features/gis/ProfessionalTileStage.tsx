import {useEffect,useMemo} from "react";
import {tileEligible,useProfessionalTiles} from "../../../../web-next/src/ProfessionalTiles";
import type {WorkbenchLayer} from "../../WorkbenchLayerTree";
import {useGis} from "./context";
import {featureKey} from "../../../../web-next/src/studio-contract";

/** A mixed renderer would reorder overlapping layers. Only switch if it represents the full visible stack. */
export function tileStackEligible(entries:ReadonlyMap<string,WorkbenchLayer>,visible:ReadonlySet<string>){
  return visible.size>0 && [...visible].every(id=>{
    const entry=entries.get(id);
    return entry?.canDisplay && !entry.attributeDrawing && tileEligible(entry.layer);
  });
}
export function ProfessionalTileStage({report}:{report:(message:string)=>void}){
  const g=useGis(),map=g.surface.current;
  const layers=useMemo(()=>g.mapDraft.order.filter(id=>g.mapDraft.references.some(ref=>ref.layer_id===id && ref.visible))
    .flatMap(id=>{const entry=g.entries.get(id);return entry ? [entry.layer] : [];}),[g.entries,g.mapDraft.order,g.mapDraft.references]);
  const views=useMemo(()=>Object.fromEntries(layers.map(l=>[l.id,g.entries.get(l.id)!.view])),[layers,g.entries]);
  useProfessionalTiles({map:g.surface,client:g.client,org:g.project.organization_id,pid:g.project.id,ready:!!map,enabled:true,
    layers,views,hidden:new Set(),renderOrder:g.mapDraft.order,selection:g.selection,
    selected:featureKey(g.entries.get(g.activeLayerId??"")?.layer.source_id,g.selectedFeatureId),
    styleFor:l=>g.entries.get(l.id)!.style,blocked:()=>!!g.editDraft || g.editBusy || !g.access.full || !!document.body.dataset.ovgSpacePan,
    onRow:row=>g.selectFeatures(row.layer.id,[row.feature.feature_id],"replace"),notify:report,fail:e=>report(e instanceof Error?e.message:String(e))});
  useEffect(()=>{
    if(!map)return;
    const listener=(e:object)=>{if("sourceId" in e && typeof e.sourceId==="string" && e.sourceId.startsWith("professional-tile-"))
      report("Không tải được tile vector. Có thể trở về chế độ hình học.");};
    map.on("error",listener);
    return ()=>{map.off("error",listener);report("");};
  },[map,report]);
  return null;
}
