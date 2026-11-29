import {useEffect,useRef,useState} from "react";
import {prepareCesium3d} from "@openvietgis/spatial-workspace/cesium3d";
import {parseStaticModel} from "@openvietgis/spatial-workspace/gltf";
import {footprint3d} from "@openvietgis/spatial-workspace/footprint3d";
import {unifiedAssets,type UnifiedAsset} from "./transport";
import type {SelectableFootprintEngine} from "@openvietgis/spatial-workspace/maplibre3d";
export default function OfflineScenePanel({handle,revision,asset,center}:{handle:string;revision:string;asset:UnifiedAsset;center:[number,number]}){
 const div=useRef<HTMLDivElement>(null),active=useRef<AbortController|undefined>(undefined),engine=useRef<SelectableFootprintEngine|undefined>(undefined),live=useRef(true);
 const [lon,setLon]=useState(String(center[0])),[lat,setLat]=useState(String(center[1])),[height,setHeight]=useState("0"),[rotation,setRotation]=useState("0"),[scale,setScale]=useState("1"),[chunk,setChunk]=useState("0"),[status,setStatus]=useState(""),[busy,setBusy]=useState(false);
 const close=()=>{active.current?.abort();active.current=undefined;engine.current?.dispose();engine.current=undefined};
 useEffect(()=>{live.current=true;return()=>{live.current=false;close()}},[]);
 const load=async()=>{
  close();const controller=new AbortController();active.current=controller;setBusy(true);setStatus("");
  try{
   const n=asset.kind==="glb"?0:Number(chunk);if(!Number.isSafeInteger(n)||n<0||n>4294967295)throw Error("INVALID_CHUNK");
   if(asset.kind!=="glb"&&asset.epsg!==4326)throw Error("POINT_CLOUD_WGS84_REQUIRED");
   if(asset.kind!=="glb"&&!window.confirm("Xác nhận X/Y là kinh/vĩ độ WGS84 và Z là cao ellipsoid mét. Không tự chuyển cao độ."))return;
   const bytes=await unifiedAssets.scene(handle,asset.id,revision,n,controller.signal);if(controller.signal.aborted||!div.current)return;
   let longitude=Number(lon),latitude=Number(lat),altitude=Number(height),rotationDeg=Number(rotation),factor=Number(scale);
   const options:NonNullable<Parameters<typeof prepareCesium3d>[5]>={offlineOnly:true};
   if(asset.kind==="glb"){
    if(![longitude,latitude,altitude,rotationDeg,factor].every(Number.isFinite)||Math.abs(longitude)>180||Math.abs(latitude)>85||altitude< -12000||altitude>22000||Math.abs(rotationDeg)>360||factor<.01||factor>100)throw Error("INVALID_MODEL_PLACEMENT");
    const model=parseStaticModel(bytes,"glb");options.model={model,longitude,latitude,altitude,rotationDeg,scale:factor};setStatus(model.triangles+" tam giác · vị trí do người dùng khai báo");
   }else{
    if(!bytes.byteLength||bytes.byteLength%24||bytes.byteLength>2048*24)throw Error("INVALID_POINT_CHUNK");
    const d=new DataView(bytes),points=[];for(let i=0;i<bytes.byteLength;i+=24){
     const x=d.getFloat64(i,true),y=d.getFloat64(i+8,true),z=d.getFloat64(i+16,true);
     if(![x,y,z].every(Number.isFinite)||Math.abs(x)>180||Math.abs(y)>85||z< -12000||z>100000)throw Error("INVALID_POINT_COORDINATE");
     points.push({longitude:x,latitude:y,height:z,intensity:0});
    }options.pointCloud=points;options.pointStyle={colorMode:"height",pixelSize:3};longitude=points[0]!.longitude;latitude=points[0]!.latitude;setStatus(points.length+" điểm · khối "+n+" · không phải toàn bộ point cloud");
   }
   const next=await prepareCesium3d(div.current,footprint3d([],"EPSG:4326","relative-flat-reference"),{longitude,latitude,zoom:17,bearing:0,pitch:45},controller.signal,()=>{},options);
   if(controller.signal.aborted||!live.current){next.dispose();return}engine.current=next;next.activate();
  }catch(e){if(!controller.signal.aborted&&live.current)setStatus(String(e))}finally{if(active.current===controller&&live.current)setBusy(false)}
 };
 return <details><summary>GLB / Point Cloud 3D offline</summary>
 {asset.kind==="glb"?<><p>Mesh tĩnh tự chứa, không texture/animation/URI ngoài. Khai báo vị trí và tỷ lệ.</p>{[[lon,setLon,"Kinh độ"],[lat,setLat,"Vĩ độ"],[height,setHeight,"Cao ellipsoid (m)"],[rotation,setRotation,"Xoay (°)"],[scale,setScale,"Tỷ lệ"]] .map(([v,set,label])=><label key={String(label)}>{String(label)}<input disabled={busy} value={String(v)} onChange={e=>(set as (v:string)=>void)(e.target.value)}/></label>)}</>:<label>Khối điểm (≤2048) <input disabled={busy} value={chunk} onChange={e=>setChunk(e.target.value)}/></label>}
 <button disabled={busy} onClick={()=>void load()}>Mở cảnh</button><button onClick={()=>{close();setBusy(false);setStatus("Đã đóng cảnh")}}>Đóng cảnh</button><p role="status">{status}</p><div ref={div} style={{height:400,position:"relative"}}/>
 </details>
}
