import {useEffect,useRef,useState} from "react";
import {prepareCesium3d} from "@openvietgis/spatial-workspace/cesium3d";
import {parseStaticModel} from "@openvietgis/spatial-workspace/gltf";
import {footprint3d} from "@openvietgis/spatial-workspace/footprint3d";
import {unifiedAssets,type UnifiedAsset} from "../platform/desktop";
import {streamPointWindow,cameraRegion,readCameraPoints,decodePointChunk} from "./pointStream";
import {RenderScheduler} from "./resourceScheduler";
import {CopcSceneSession,copcMetadata} from "./copcScene";
import type {SelectableFootprintEngine} from "@openvietgis/spatial-workspace/maplibre3d";
import type {Scene3dAnalysis} from "@openvietgis/spatial-workspace/point-analysis";
import {PointCloudTools} from "../point-cloud/PointCloudTools";
import {PointGroundPanel} from "./PointGroundPanel";
export default function OfflineScenePanel({handle,revision,asset,center}:{handle:string;revision:string;asset:UnifiedAsset;center:[number,number]}){
 const scheduler=useRef(new RenderScheduler(2*1024*1024,1,16,4*1024*1024));
 const scope=handle+":"+revision+":"+asset.id;
 const div=useRef<HTMLDivElement>(null),active=useRef<AbortController|undefined>(undefined),engine=useRef<SelectableFootprintEngine|undefined>(undefined),live=useRef(true);
 const [lon,setLon]=useState(String(center[0])),[lat,setLat]=useState(String(center[1])),[height,setHeight]=useState("0"),[rotation,setRotation]=useState("0"),[scale,setScale]=useState("1"),[chunk,setChunk]=useState("0"),[windowChunks,setWindowChunks]=useState("8"),[status,setStatus]=useState(""),[busy,setBusy]=useState(false);
 const cameraRead=useRef<AbortController|undefined>(undefined),unsubscribe=useRef<(()=>void)|undefined>(undefined);
 const meta=copcMetadata(asset);
 const [cameraMode,setCameraMode]=useState(!!meta);
 const [confirmedScope,setConfirmedScope]=useState("");
 const datumScope=JSON.stringify([scope,asset.epsg]);
 const datumConfirmed=confirmedScope===datumScope;
 const nativeView=useRef<CopcSceneSession|undefined>(undefined);
 const sceneResize=useRef<ResizeObserver|undefined>(undefined);
 const [analysis,setAnalysis]=useState<Scene3dAnalysis|undefined>(undefined);
 const close=()=>{unsubscribe.current?.();unsubscribe.current=undefined;sceneResize.current?.disconnect();sceneResize.current=undefined;nativeView.current?.dispose();nativeView.current=undefined;cameraRead.current?.abort();cameraRead.current=undefined;active.current?.abort();active.current=undefined;engine.current?.dispose();engine.current=undefined;setAnalysis(undefined)};
 useEffect(()=>{live.current=true;scheduler.current.activate(scope);return()=>{live.current=false;scheduler.current.activate("");close()}},[scope]);
 const load=async()=>{
  close();const controller=new AbortController();active.current=controller;setBusy(true);setStatus("");
  try{
   const n=asset.kind==="glb"||(asset.kind==="copc"&&cameraMode)?0:Number(chunk);if(!Number.isSafeInteger(n)||n<0||n>4294967295)throw Error("INVALID_CHUNK");
   const nativeMode=asset.kind==="copc"&&cameraMode&&!!meta;
   if(asset.kind!=="glb"&&!nativeMode&&asset.epsg!==4326)throw Error("POINT_CLOUD_WGS84_REQUIRED");
   if(asset.kind!=="glb"&&!datumConfirmed)throw Error("POINT_CLOUD_DATUM_CONFIRMATION_REQUIRED");
   let longitude=Number(lon),latitude=Number(lat),altitude=Number(height),rotationDeg=Number(rotation),factor=Number(scale);
   const options:NonNullable<Parameters<typeof prepareCesium3d>[5]>={offlineOnly:true};
   const read=(index:number,signal:AbortSignal)=>scheduler.current.read(scope,"scene:"+index,signal,s=>unifiedAssets.scene(handle,asset.id,revision,index,s));
   if(nativeMode&&meta){
    if(controller.signal.aborted||!div.current)return;
    const next=await prepareCesium3d(div.current,footprint3d([],"EPSG:4326","relative-flat-reference"),{longitude:meta.center[0],latitude:meta.center[1],zoom:meta.zoom,bearing:0,pitch:45},controller.signal,()=>{},{offlineOnly:true,pointStyle:{colorMode:meta.has_rgb?"rgb":"height",pixelSize:3}});
    if(controller.signal.aborted||!live.current){next.dispose();return}
    if(!next.replacePointCloud||!next.onCameraSettled){next.dispose();throw Error("POINT_UPDATE_UNSUPPORTED")}
    engine.current=next;next.activate();setAnalysis(next.analysis);
    const current=()=>!controller.signal.aborted&&live.current&&engine.current===next;
    const session=new CopcSceneSession(meta,(request,signal)=>unifiedAssets.copcView(handle,asset.id,revision,request,signal),frame=>{
     if(!current())return;
     next.replacePointCloud!(frame.points);
     next.setLayerVisible("point-cloud",true);
    },message=>{if(current())setStatus(message)});
    nativeView.current=session;
    const update=()=>{if(current()&&div.current){const rect=div.current.getBoundingClientRect();if(rect.width>0&&rect.height>0)void session.update(next.getCamera(),{width:rect.width,height:rect.height})}};
    unsubscribe.current=next.onCameraSettled(update);
    sceneResize.current=new ResizeObserver(update);sceneResize.current.observe(div.current);
    update();return;
   }
   if(asset.kind==="copc"&&cameraMode){
    // Seed the camera from a verified point; then query only settled regions.
    const bytes=await read(0,controller.signal),first=decodePointChunk(bytes,Math.min(2048,asset.count))[0]!;
    if(controller.signal.aborted||!div.current)return;
    const next=await prepareCesium3d(div.current,footprint3d([],"EPSG:4326","relative-flat-reference"),{longitude:first.longitude,latitude:first.latitude,zoom:17,bearing:0,pitch:45},controller.signal,()=>{},{offlineOnly:true,pointStyle:{colorMode:"height",pixelSize:3}});
    if(controller.signal.aborted||!live.current){next.dispose();return}
    engine.current=next;next.activate();setAnalysis(next.analysis);
    const update=async(camera:ReturnType<SelectableFootprintEngine["getCamera"]>)=>{
     cameraRead.current?.abort();const job=new AbortController();cameraRead.current=job;
     const current=()=>!job.signal.aborted&&!controller.signal.aborted&&live.current&&engine.current===next;
     next.setLayerVisible("point-cloud",false);
     try{
      const region=cameraRegion(camera);setStatus("Đang truy vấn COPC theo camera…");
      const result=await readCameraPoints(region,job.signal,(bounds,level,signal)=>scheduler.current.read(scope,"copc:"+JSON.stringify([bounds,level]),signal,s=>unifiedAssets.scene(handle,asset.id,revision,0,s,{bounds,level})));
      if(!current())return;
      if(result.points.length){if(!next.replacePointCloud)throw Error("POINT_UPDATE_UNSUPPORTED");next.replacePointCloud(result.points);next.setLayerVisible("point-cloud",true)}
      setStatus(result.points.length+" điểm · LOD 0–"+result.level+" · vùng camera xấp xỉ (tối đa 2.048 điểm)");
     }catch(e){if(current())setStatus(String(e))}
    };
    if(!next.onCameraSettled)throw Error("CAMERA_QUERY_UNSUPPORTED");
    unsubscribe.current=next.onCameraSettled(camera=>void update(camera));await update(next.getCamera());return;
   }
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
      if(controller.signal.aborted||!live.current){next.dispose();throw new DOMException("Aborted","AbortError")}engine.current=next;next.activate();setAnalysis(next.analysis);
     }else{if(!engine.current.replacePointCloud)throw Error("POINT_UPDATE_UNSUPPORTED");engine.current.replacePointCloud(points)}
     setStatus(points.length+" / "+asset.count+" điểm · "+loaded+"/"+chunks+" khối · khung giới hạn");
    });
    return;
   }
   const next=await prepareCesium3d(div.current,footprint3d([],"EPSG:4326","relative-flat-reference"),{longitude,latitude,zoom:17,bearing:0,pitch:45},controller.signal,()=>{},options);
   if(controller.signal.aborted||!live.current){next.dispose();return}engine.current=next;next.activate();setAnalysis(next.analysis);
  }catch(e){if(!controller.signal.aborted&&live.current){close();setBusy(false);setStatus(String(e))}}finally{if(active.current===controller&&live.current)setBusy(false)}
 };
 return <details><summary>GLB / Point Cloud 3D offline</summary>
 {asset.kind==="glb"?<><p className="studio-hint">Mesh tĩnh tự chứa, không texture/animation/URI ngoài. Khai báo vị trí và tỷ lệ.</p>{[[lon,setLon,"Kinh độ"],[lat,setLat,"Vĩ độ"],[height,setHeight,"Cao ellipsoid (m)"],[rotation,setRotation,"Xoay (°)"],[scale,setScale,"Tỷ lệ"]] .map(([v,set,label])=><label key={String(label)}>{String(label)}<input disabled={busy} value={String(v)} onChange={e=>(set as (v:string)=>void)(e.target.value)}/></label>)}</>:<>{asset.kind==="copc"&&<label><input type="checkbox" checked={cameraMode} disabled={busy||!!meta&&asset.epsg!==4326} onChange={e=>{close();setCameraMode(e.target.checked);setStatus("")}}/> Theo camera (LOD)</label>}{!(asset.kind==="copc"&&cameraMode)&&<><label>Khối bắt đầu <input disabled={busy} value={chunk} onChange={e=>setChunk(e.target.value)}/></label><label>Số khối (1–16) <input disabled={busy} type="number" min="1" max="16" value={windowChunks} onChange={e=>setWindowChunks(e.target.value)}/></label><p className="studio-hint">{asset.count.toLocaleString()} điểm · mỗi khối tối đa 2.048 điểm, tải tuần tự, tối đa 32.768 điểm trong cảnh.</p><button disabled={busy||!Number.isSafeInteger(Number(chunk))||Number(chunk)<=0} onClick={()=>setChunk(String(Math.max(0,Number(chunk)-Math.min(16,Math.max(1,Number(windowChunks)||1)))))}>Khung trước</button><button disabled={busy||Number(chunk)+Number(windowChunks)>=Math.ceil(asset.count/2048)} onClick={()=>setChunk(String(Number(chunk)+Number(windowChunks)))}>Khung sau</button></>}{asset.kind==="copc"&&cameraMode&&<p className="studio-hint">{meta?`EPSG:${meta.source_epsg} · ${meta.has_rgb?"RGB gốc":"màu theo cao độ"} · tối đa 16.384 điểm mỗi vùng nhìn, cache native giới hạn 8 MiB. Z phải là cao ellipsoid mét; vùng camera xấp xỉ.`:"Chỉ WGS84 XY, Z ellipsoid mét; truy vấn vùng xấp xỉ khi camera dừng. Tối đa 2.048 điểm, tự giảm LOD khi mật độ vượt giới hạn."}</p>}</>}
 {asset.kind!=="glb"&&<label className="studio-cloud-note"><input type="checkbox" checked={datumConfirmed} disabled={busy} onChange={e=>{setConfirmedScope(e.target.checked?datumScope:"");if(!e.target.checked){close();setBusy(false);setStatus("Đã đóng cảnh do bỏ xác nhận hệ tọa độ.");}}}/> Tôi xác nhận CRS nguồn EPSG:{asset.epsg??"chưa xác định"} là đúng và Z là cao ellipsoid WGS84 (m); không tự chuyển mốc cao độ.</label>}
 <button disabled={busy||asset.kind!=="glb"&&!datumConfirmed} onClick={()=>void load()}>Mở cảnh</button><button onClick={()=>{close();setBusy(false);setStatus("Đã đóng cảnh")}}>Đóng cảnh</button><p role="status">{status}</p><div ref={div} style={{height:400,position:"relative"}}/>{analysis&&<PointCloudTools analysis={analysis} hasPoints={asset.kind!=="glb"}/>}{asset.kind!=="glb"&&<PointGroundPanel handle={handle} revision={revision} asset={asset}/>}
 </details>
}