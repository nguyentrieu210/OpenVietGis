import {useEffect,useRef,useState} from "react";
import {prepareCesium3d} from "@openvietgis/spatial-workspace/cesium3d";
import {footprint3d} from "@openvietgis/spatial-workspace/footprint3d";
import type {SelectableFootprintEngine} from "@openvietgis/spatial-workspace/maplibre3d";
import {unifiedAssets,type UnifiedAsset} from "../../../frontend/src/platform/desktop";
import {localManifest,selectLocalTiles,loadLocalTiles} from "./localTiles";
import {RenderScheduler} from "./resourceScheduler";
export default function LocalTilesPanel({handle,revision,asset}:{handle:string;revision:string;asset:UnifiedAsset}){
 const scope=handle+":"+revision+":"+asset.id;
 const div=useRef<HTMLDivElement>(null),engine=useRef<SelectableFootprintEngine|undefined>(undefined),life=useRef<AbortController|undefined>(undefined),job=useRef<AbortController|undefined>(undefined),off=useRef<(()=>void)|undefined>(undefined);
 const scheduler=useRef(new RenderScheduler(16*1024*1024,1,16,4*1024*1024));
 const [status,setStatus]=useState(""),[busy,setBusy]=useState(false);
 const close=()=>{off.current?.();off.current=undefined;job.current?.abort();job.current=undefined;life.current?.abort();life.current=undefined;engine.current?.dispose();engine.current=undefined};
 useEffect(()=>{scheduler.current.activate(scope);return()=>{close();scheduler.current.activate("")}},[scope]);
 const open=async()=>{
  close();const c=new AbortController();life.current=c;setBusy(true);setStatus("");
  try{
   const m=localManifest(asset.metadata?.tileset);if(!div.current)return;
   const next=await prepareCesium3d(div.current,footprint3d([],"EPSG:4326","relative-flat-reference"),{longitude:m.anchor[0]!,latitude:m.anchor[1]!,zoom:17,bearing:0,pitch:45},c.signal,()=>{},{offlineOnly:true});
   if(c.signal.aborted){next.dispose();return}
   engine.current=next;next.activate();if(!next.replaceModels||!next.onCameraSettled)throw Error("TILESET_RENDERER_UNSUPPORTED");
   let displayed="";
   const update=async(camera:ReturnType<SelectableFootprintEngine["getCamera"]>)=>{
    job.current?.abort();const q=new AbortController();job.current=q;
    const valid=()=>!c.signal.aborted&&!q.signal.aborted&&engine.current===next;
    try{
     const ids=selectLocalTiles(m,camera),key=ids.join(",");
     if(key===displayed)return;
     setStatus("Đang đọc "+ids.length+" tile…");
     let models;
     const read=(id:number,s:AbortSignal)=>scheduler.current.read(scope,"tile:"+id,s,t=>unifiedAssets.scene(handle,asset.id,revision,id,t));
     try{models=await loadLocalTiles(m,ids,q.signal,read)}catch(e){
      if(!valid())return;
      if(!ids.length||key==="0")throw e;
      // Only resource-budget refusals may fall back to the root, not invalid content.
      if(!String(e).includes("TILESET_SCENE_LIMIT"))throw e;
      models=await loadLocalTiles(m,[0],q.signal,read);
     }
     if(!valid())return;
     next.replaceModels!(models);displayed=models.map(v=>v.id.slice(5)).join(",");
     setStatus(models.length+" tile · "+models.reduce((a,v)=>a+v.placement.model.triangles,0).toLocaleString()+" tam giác");
    }catch(e){if(valid())setStatus(String(e)+" · giữ cảnh đã xác minh trước đó")}
   };
   off.current=next.onCameraSettled(v=>void update(v));await update(next.getCamera());
  }catch(e){if(!c.signal.aborted){close();setStatus(String(e))}}finally{if(life.current===c||!life.current)setBusy(false)}
 };
 return <details><summary>Local 3D Tiles 1.1</summary><p>ZIP offline · region, REPLACE, ENU, GLB tĩnh. Tối đa 8 tile và 250.000 tam giác đang hiển thị. Chưa hỗ trợ texture, implicit tiling.</p><button disabled={busy} onClick={()=>void open()}>Mở cảnh tile</button><button onClick={()=>{close();setBusy(false);setStatus("Đã đóng cảnh")}}>Đóng cảnh</button><p role="status">{status}</p><div ref={div} style={{height:440,position:"relative"}}/></details>
}
