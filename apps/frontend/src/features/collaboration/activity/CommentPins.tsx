import {useEffect,useLayoutEffect,useMemo,useRef,useState} from "react";
import {COMMENT_LAYER,COMMENT_SOURCE,removePointLabels,syncPointLabels} from "../../../../../web-next/src/collaboration/gpu-collaboration";
import {canRead,useGis} from "../../gis/context";
import {access,projectPath} from "./client";
import {useRead,type Tools} from "./data";

type Pin={source_id:string;feature_id:string;comment_count:number;longitude:number;latitude:number};

export function CommentPins({tools}:{tools:Tools}) {
  const gis=useGis(),[show,setShow]=useState(false);
  const enabled=gis.access.full && !gis.editBusy && !gis.editDraft && !!gis.surface.current;
  const {t}=tools;
  return <>{gis.access.full && <label><input type="checkbox" disabled={!enabled} checked={enabled && show}
    onChange={e=>setShow(e.target.checked)}/>{t("Hiện ghim bình luận trên bản đồ","Show comment pins on map")}</label>}
    {enabled && show && <PinLayer tools={tools}/>}</>;
}

function PinLayer({tools}:{tools:Tools}){
  const {entries,activeLayerId,surface,selectFeatures}=useGis();
  const map=surface.current!,{scope,t}=tools;
  const response=useRead("comment-pins",async signal=>{
    if(!(await access(scope,signal)).read){tools.deny();return {items:[]};}
    const page=await scope.client.request<{items:Pin[]}>(projectPath(scope)+"/collaboration/comment-pins",{signal,cache:"no-store"});
    if(!(await access(scope,signal)).read){tools.deny();return {items:[]};}
    return page;
  },tools);
  const pins=useMemo(()=>{
    const bySource=new Map<string,string>();
    for(const entry of entries.values()){
      if(canRead(entry) && entry.layer.lifecycle==="active" && (!bySource.has(entry.layer.source_id) || entry.layer.id===activeLayerId))
        bySource.set(entry.layer.source_id,entry.layer.id);
    }
    // Refreshes may overlap a click. Keep the last authorized page active until its replacement arrives.
    const items=response?.value?.items;
    if(!Array.isArray(items) || items.length>200)return [];
    return items.flatMap(pin=>{
      const layer=pin && bySource.get(pin.source_id);
      if(!layer || typeof pin.feature_id!=="string" || !pin.feature_id || !Number.isSafeInteger(pin.comment_count) || pin.comment_count<1 ||
        !Number.isFinite(pin.longitude) || !Number.isFinite(pin.latitude) || Math.abs(pin.longitude)>180 || Math.abs(pin.latitude)>90)return [];
      return [{id:JSON.stringify([pin.source_id,pin.feature_id]),point:[pin.longitude,pin.latitude] as [number,number],
        color:"#2563eb",label:String(pin.comment_count),fid:pin.feature_id,layer}];
    });
  },[response,entries,activeLayerId]);
  const latest=useRef({pins,selectFeatures});
  useLayoutEffect(()=>{latest.current={pins,selectFeatures};},[pins,selectFeatures]);
  useEffect(()=>{
    const draw=()=>syncPointLabels(map,COMMENT_SOURCE,pins);
    if(map.isStyleLoaded())draw();else map.once("idle",draw);
    return ()=>{map.off("idle",draw);};
  },[map,pins]);
  useEffect(()=>()=>removePointLabels(map,COMMENT_SOURCE),[map]);
  useEffect(()=>{
    const clicked=(event:{features?:{properties?:Record<string,unknown>}[]})=>{
      if(document.body.dataset.ovgSpacePan || !map.getLayer(COMMENT_LAYER))return;
      const key=event.features?.[0]?.properties?.key;
      const pin=latest.current.pins.find(p=>p.id===key);
      if(pin)latest.current.selectFeatures(pin.layer,[pin.fid],"replace");
    };
    map.on("click",COMMENT_LAYER,clicked);
    return ()=>{map.off("click",COMMENT_LAYER,clicked);};
  },[map]);
  return <>{response?.error && <p role="alert">{response.error}</p>}
    <label>{t("Mở ghim bình luận","Open comment pin")}<select value="" onChange={e=>{
      const pin=pins.find(p=>p.id===e.target.value);
      if(pin){selectFeatures(pin.layer,[pin.fid],"replace");map.easeTo({center:pin.point});}
    }}><option value="">—</option>{pins.map(p=><option key={p.id} value={p.id}>{p.fid} · {p.label}</option>)}</select></label></>;
}
