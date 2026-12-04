import {useLayoutEffect,useRef} from "react";
import {partnerOverlay,shareGeometry,type PartnerMapBridge} from "../../../../web-next/src/plugins/partner-map-bridge";
import {executeWorkspace} from "../../../../web-next/src/ai-copilot/workspace-actions";
import {currentHit} from "../gis/map-interaction";
import {useGis} from "../gis/context";
import {checkedNavigation,reviewableMapCommand} from "./map-command-policy";
import {loadProcessingAccess} from "../processing/processing-access";
import {getSpatialLayer} from "../../../../../packages/client-sdk/src/spatial";
import type {Map as MapSurface} from "../../../../web-next/src/map-surface";

/** Only mounted in the unrestricted, authenticated project panel. Plugin RPC and AI consent stay with their owners. */
export function useMapBridge(consumer:"plugin"|"copilot") {
  const state=useGis();
  const latest=useRef(state), ref=useRef<PartnerMapBridge|null>(null);
  useLayoutEffect(()=>{latest.current=state;},[state]);
  useLayoutEffect(()=>{
    if(!state.access.full)return;
    let live=true, overlayMap:MapSurface|null=null;
    const source="ovg-"+consumer+"-overlay";
    const ids=["fill","line","circle"].map(kind=>source+"-"+kind);
    function map() {
      const s=latest.current, m=s.surface.current;
      if(!live || !s.access.full || s.editDraft || s.editBusy || !m || !m.getCanvas().checkVisibility() || !m.isStyleLoaded())
        throw Error("Bản đồ chưa sẵn sàng hoặc đang biên tập.");
      return m;
    }
    function clearOverlay(){
      const m=overlayMap; overlayMap=null;
      if(!m?.getStyle())return;
      for(const id of ids)if(m.getLayer(id))m.removeLayer(id);
      if(m.getSource(source))m.removeSource(source);
    }
    const bridge:PartnerMapBridge={
      view:()=>{const m=map(),p=m.getCenter().wrap(),b=m.getBounds();
        return {crs:"EPSG:4326",center:[p.lng,p.lat],bbox:[b.getWest(),b.getSouth(),b.getEast(),b.getNorth()],zoom:m.getZoom()};},
      navigate:input=>{const target=checkedNavigation(input);map().easeTo({center:[target.longitude,target.latitude],zoom:target.zoom,duration:350});},
      selection:()=>{
        const m=map(),s=latest.current,id=s.activeLayerId,fid=s.selectedFeatureId;
        const entry=id?s.entries.get(id):undefined;
        const row=id && fid ? s.snapRows.current.get(JSON.stringify([id,fid])) : undefined;
        if(!entry || !id || !fid || !row || row.layer.source_id!==entry.layer.source_id ||
          row.layer.source.content_revision!==entry.layer.source.content_revision || row.layer.source.schema_revision!==entry.layer.source.schema_revision ||
          !s.mapDraft.references.some(r=>r.visible && r.layer_id===id) || !m.getLayer("layer-"+id))
          throw Error("Chọn một đối tượng đang hiển thị và có quyền đọc.");
        const visible=new Set([id]);
        if(!m.queryRenderedFeatures(undefined,{layers:["layer-"+id]}).some(f=>currentHit(f,s.entries,visible)?.fid===fid))
          throw Error("Đối tượng nằm ngoài vùng hiển thị.");
        return {crs:"EPSG:4326",geometry:shareGeometry(row.geometry)};
      },
      overlay:input=>{
        const m=map(), data=partnerOverlay(input);
        if(!data)throw Error("Lớp tạm không hợp lệ.");
        clearOverlay();overlayMap=m;
        try {
          m.addSource(source,{type:"geojson",data:data.geojson});
          m.addLayer({id:ids[0]!,source,type:"fill",filter:["==",["geometry-type"],"Polygon"],paint:{"fill-color":"#1971c2","fill-opacity":0.16}});
          m.addLayer({id:ids[1]!,source,type:"line",filter:["!=",["geometry-type"],"Point"],paint:{"line-color":"#1971c2","line-width":2}});
          m.addLayer({id:ids[2]!,source,type:"circle",filter:["==",["geometry-type"],"Point"],paint:{"circle-color":"#1971c2","circle-radius":5}});
        } catch(e){clearOverlay();throw e;}
      },
      clearOverlay
    };
    if(consumer==="copilot")bridge.workspace=async(method,args,checkSession)=>{
      if(!reviewableMapCommand(method))throw Error("Lệnh chưa được cấp cho AI trên Workbench.");
      const s=latest.current;
      const guard=(min?:number)=>{checkSession(min);map();};
      const recheck=async()=>{
        const a=await loadProcessingAccess(s.client,s.project.organization_id,s.project.id,s.accountId);
        if(!a.unrestricted || !a.canRead)throw Error("Quyền đọc dự án đã thay đổi.");
        if(method==="gis_query"){
          if(typeof args.layer_id!=="string")throw Error("Thiếu lớp truy vấn.");
          const layer=await getSpatialLayer(s.client,s.project.organization_id,s.project.id,args.layer_id);
          if(layer.organization_id!==s.project.organization_id || layer.project_id!==s.project.id || layer.id!==args.layer_id ||
            layer.source.content_revision!==args.content_revision || layer.source.schema_revision!==args.schema_revision ||
            !layer.capabilities.some(p=>p.name==="query" && p.available && p.actor_authorized))throw Error("Lớp chưa cho phép truy vấn.");
        }
        guard();
      };
      guard();
      await recheck();
      const unsupported=()=>{throw Error("Lệnh ngoài phạm vi phiên đọc.");};
      const result=await executeWorkspace({client:s.client,org:s.project.organization_id,pid:s.project.id,guard,
        refresh:unsupported,visibility:unsupported,select:unsupported,overlay:unsupported},method,args);
      await recheck();
      return result;
    };
    ref.current=bridge;
    return ()=>{live=false;ref.current=null;clearOverlay();};
  },[consumer,state.access.full,state.project.id,state.project.organization_id,state.accountId]);
  return ref;
}
