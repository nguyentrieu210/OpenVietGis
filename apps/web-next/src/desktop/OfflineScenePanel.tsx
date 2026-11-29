import {useEffect,useRef,useState} from "react";
import {prepareCesium3d} from "@openvietgis/spatial-workspace/cesium3d";
import {parseStaticModel} from "@openvietgis/spatial-workspace/gltf";
import {footprint3d} from "@openvietgis/spatial-workspace/footprint3d";
import {unifiedAssets,type UnifiedAsset} from "./transport";
import {streamPointWindow} from "./pointStream";
import {RenderScheduler} from "./resourceScheduler";
import type {SelectableFootprintEngine} from "@openvietgis/spatial-workspace/maplibre3d";
export default function OfflineScenePanel({handle,revision,asset,center}:{handle:string;revision:string;asset:UnifiedAsset;center:[number,number]}){
 const scheduler=useRef(new RenderScheduler(2*1024*1024,1,16,4*1024*1024));
 const scope=handle+":"+revision+":"+asset.id;
 const div=useRef<HTMLDivElement>(null),active=useRef<AbortController|undefined>(undefined),engine=useRef<SelectableFootprintEngine|undefined>(undefined),live=useRef(true);
 const [lon,setLon]=useState(String(center[0])),[lat,setLat]=useState(String(center[1])),[height,setHeight]=useState("0"),[rotation,setRotation]=useState("0"),[scale,setScale]=useState("1"),[chunk,setChunk]=useState("0"),[windowChunks,setWindowChunks]=useState("8"),[status,setStatus]=useState(""),[busy,setBusy]=useState(false);
 const close=()=>{active.current?.abort();active.current=undefined;engine.current?.dispose();engine.current=undefined};
 useEffect(()=>{live.current=true;scheduler.current.activate(scope);return()=>{live.current=false;scheduler.current.activate("");close()}},[scope]);
 const load=async()=>{
  close();const controller=new AbortController();active.current=controller;setBusy(true);setStatus("");
  try{
   const n=asset.kind==="glb"?0:Number(chunk);if(!Number.isSafeInteger(n)||n<0||n>4294967295)throw Error("INVALID_CHUNK");
   if(asset.kind!=="glb"&&asset.epsg!==4326)throw Error("POINT_CLOUD_WGS84_REQUIRED");
   if(asset.kind!=="glb"&&!window.confirm("Xác nhận X/Y là kinh/vĩ độ WGS84 và Z là cao ellipsoid mét. Không tự chuyển cao độ."))return;
   let longitude=Number(lon),latitude=Number(lat),altitude=Number(height),rotationDeg=Number(rotation),factor=Number(scale);
   const options:NonNullable<Parameters<typeof prepareCesium3d>[5]>={offlineOnly:true};
   const read=(index:number,signal:AbortSignal)=>scheduler.current.read(scope,"scene:"+index,signal,s=>unifiedAssets.scene(handle,asset.id,revision,index,s));
   if(asset.kind==="glb"){
    const bytes=await read(0,controller.signal);if(controller.signal.aborted||!div.current)return;
    if(![longitude,latitude,altitude,rotationDeg,factor].every(Number.isFinite)||Math.abs(longitude)>180||Math.abs(latitude)>85||altitude< -12000||altitude>22000||Math.abs(rotationDeg)>360||factor<.01||factor>100)throw Error("INVALID_MODEL_PLACEMENT");
    const model=parseStaticModel(bytes,"glb");options.model={model,longitude,latitude,altitude,rotationDeg,scale:factor};setStatus(model.triangles+" tam giác · vị trí do người dùng khai báo");
   }else{
    const requested=Number(windowChunks);
    await streamPointWindow(asset.count,n,requested,controller.signal,read,async(points,loaded,chunks)=>{
     if(controller.signal.aborted||!live.current||!div.current)throw new DOMException("Aborted","AbortError");
     if(!engine.current){
      const first=points[0]!;const next=await prepareCesium3d(div.current,footprint3d([],"EPSG:4326","relative-flat-reference"),{longitude:first.longitude,latitude:first.latitude,zoom:17,bearing:0,pitch:45},controller.signal,()=>{},{offlineOnly:true,pointCloud:points,pointStyle:{colorMode:"height",pixelSize:3}});
      if(controller.signal.aborted||!live.current){next.dispose();throw new DOMException("Aborted","AbortError")}engine.current=next;next.activate();
     }else{if(!engine.current.replacePointCloud)throw Error("POINT_UPDATE_UNSUPPORTED");engine.current.replacePointCloud(points)}
     setStatus(points.length+" / "+asset.count+" điểm · "+loaded+"/"+chunks+" khối · khung giới hạn");
    });
    return;
   }
   const next=await prepareCesium3d(div.current,footprint3d([],"EPSG:4326","relative-flat-reference"),{longitude,latitude,zoom:17,bearing:0,pitch:45},controller.signal,()=>{},options);
   if(controller.signal.aborted||!live.current){next.dispose();return}engine.current=next;next.activate();
  }catch(e){if(!controller.signal.aborted&&live.current)setStatus(String(e))}finally{if(active.current===controller&&live.current)setBusy(false)}
 };
 return <details><summary>GLB / Point Cloud 3D offline</summary>
 {asset.kind==="glb"?<><p>Mesh tĩnh tự chứa, không texture/animation/URI ngoài. Khai báo vị trí và tỷ lệ.</p>{[[lon,setLon,"Kinh độ"],[lat,setLat,"Vĩ độ"],[height,setHeight,"Cao ellipsoid (m)"],[rotation,setRotation,"Xoay (°)"],[scale,setScale,"Tỷ lệ"]] .map(([v,set,label])=><label key={String(label)}>{String(label)}<input disabled={busy} value={String(v)} onChange={e=>(set as (v:string)=>void)(e.target.value)}/></label>)}</>:<><label>Khối bắt đầu <input disabled={busy} value={chunk} onChange={e=>setChunk(e.target.value)}/></label><label>Số khối (1–16) <input disabled={busy} type="number" min="1" max="16" value={windowChunks} onChange={e=>setWindowChunks(e.target.value)}/></label><p>{asset.count.toLocaleString()} điểm · mỗi khối tối đa 2.048 điểm, tải tuần tự, tối đa 32.768 điểm trong cảnh.</p><button disabled={busy||!Number.isSafeInteger(Number(chunk))||Number(chunk)<=0} onClick={()=>setChunk(String(Math.max(0,Number(chunk)-Math.min(16,Math.max(1,Number(windowChunks)||1)))))}>Khung trước</button><button disabled={busy||Number(chunk)+Number(windowChunks)>=Math.ceil(asset.count/2048)} onClick={()=>setChunk(String(Number(chunk)+Number(windowChunks)))}>Khung sau</button></>}
 <button disabled={busy} onClick={()=>void load()}>Mở cảnh</button><button onClick={()=>{close();setBusy(false);setStatus("Đã đóng cảnh")}}>Đóng cảnh</button><p role="status">{status}</p><div ref={div} style={{height:400,position:"relative"}}/>
 </details>
}
