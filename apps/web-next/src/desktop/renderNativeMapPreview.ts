// Native MapLibre WebGPU consumer of the current, authorized local query page.
// No network sources, public basemap substitutions or changes to editing state.
import type {Feature,FeatureCollection} from "geojson";
import type {MapHandle,RenderSessionHandle} from "@maplibre/native-ffi";

export const nativeWebGpuAvailable=()=>import.meta.env.VITE_OVG_NATIVE_WEBGPU==="1"&&globalThis.crossOriginIsolated&&"gpu" in navigator;
export type NativeCamera={longitude:number;latitude:number;zoom:number;bearing:number;pitch:number};
export async function loadNativeWebGpu(){
 if(!nativeWebGpuAvailable())throw Error("NATIVE_WEBGPU_NOT_AVAILABLE");
 const api=await import("@maplibre/native-ffi");
 await api.loadModule(new URL(import.meta.env.BASE_URL+"native-maplibre/maplibre_native_ffi.mjs",location.origin));
 if(!(api.supportedRenderBackendMask()&api.RenderBackendFlag.webGpu))throw Error("NATIVE_WEBGPU_BACKEND_REQUIRED");
 return api;
}
export async function renderNativeQueryPage(features:readonly Feature[],camera:NativeCamera,signal:AbortSignal):Promise<ImageData>{
 signal.throwIfAborted();
 if(!nativeWebGpuAvailable())throw Error("NATIVE_WEBGPU_NOT_AVAILABLE");
 if(features.length===0||features.length>1000||!Object.values(camera).every(Number.isFinite))throw Error("NATIVE_WEBGPU_INPUT_LIMIT");
 const deadline=performance.now()+30_000;
 const data:FeatureCollection={type:"FeatureCollection",features:features.map(f=>({type:"Feature",geometry:f.geometry,properties:{}}))};
 if(new TextEncoder().encode(JSON.stringify(data)).byteLength>2*1024*1024)throw Error("NATIVE_WEBGPU_INPUT_LIMIT");
 const timed=async<T>(start:()=>Promise<T>):Promise<T>=>{
  signal.throwIfAborted();
  const remaining=deadline-performance.now();
  if(remaining<=0)throw Error("NATIVE_WEBGPU_TIMEOUT");
  let timer:ReturnType<typeof setTimeout>|undefined;
  let abort=()=>{};
  const cancellation=new Promise<never>((_,reject)=>{
   abort=()=>reject(signal.reason);
   signal.addEventListener("abort",abort,{once:true});
   timer=setTimeout(()=>reject(Error("NATIVE_WEBGPU_TIMEOUT")),remaining);
  });
  try{return await Promise.race([cancellation,start()])}
  finally{signal.removeEventListener("abort",abort);clearTimeout(timer)}
 };
 // navigator.gpu alone does not prove hardware; the interactive map stays on the compatible renderer.
 const gpu=(navigator as Navigator&{gpu?:{requestAdapter():Promise<{info?:{isFallbackAdapter?:boolean}}|null>}}).gpu;
 const adapter=await timed(async()=>gpu?.requestAdapter());
 if(!adapter||adapter.info?.isFallbackAdapter)throw Error("NATIVE_WEBGPU_HARDWARE_REQUIRED");
 const api=await timed(loadNativeWebGpu);
 // A late-created runtime must not survive cancellation.
 let runtime:Awaited<ReturnType<typeof api.RuntimeHandle.create>>;
 let pendingRuntime:ReturnType<typeof api.RuntimeHandle.create>|undefined;
 try{runtime=await timed(()=>(pendingRuntime=api.RuntimeHandle.create()))}
 catch(e){void pendingRuntime?.then(v=>v.dispose()).catch(()=>{});throw e}
 let map:MapHandle|undefined;
 let session:RenderSessionHandle|undefined;
 const width=800,height=600;
 try{
  const activeMap=runtime.createMap({initialExtent:{width,height,scaleFactor:1},mapMode:api.MapMode.static});
  map=activeMap;
  await timed(()=>activeMap.ready);
  const activeSession=activeMap.attachOffscreen({logicalSize:{width,height}},{driver:api.RenderDriverKind.coreWorker});
  session=activeSession;
  await timed(()=>activeSession.ready);
  await timed(()=>activeMap.setStyleJson({version:8,sources:{query:{type:"geojson",data}},layers:[
   {id:"background",type:"background",paint:{"background-color":"#eef2f4"}},
   {id:"polygon",type:"fill",source:"query",filter:["==",["geometry-type"],"Polygon"],paint:{"fill-color":"#1976a3","fill-opacity":0.25}},
   {id:"line",type:"line",source:"query",filter:["in",["geometry-type"],["literal",["Polygon","LineString"]]],paint:{"line-color":"#1976a3","line-width":2}},
   {id:"point",type:"circle",source:"query",filter:["==",["geometry-type"],"Point"],paint:{"circle-color":"#1976a3","circle-radius":5}}
  ]}));
  await timed(()=>activeMap.updateCamera({mode:api.CameraUpdateMode.jump,camera:{center:{latitude:camera.latitude,longitude:camera.longitude},zoom:camera.zoom,bearing:camera.bearing,pitch:camera.pitch}}));
  await timed(()=>activeMap.requestStillImage());
  const frame=await timed(()=>activeSession.readTexture());
  if(frame.info.width!==width||frame.info.height!==height||frame.info.stride<width*4||frame.data.byteLength!==frame.info.stride*height)throw Error("NATIVE_WEBGPU_FRAME");
  const pixels=new Uint8ClampedArray(width*height*4);
  for(let y=0;y<height;y++)pixels.set(frame.data.subarray(y*frame.info.stride,y*frame.info.stride+width*4),y*width*4);
  return new ImageData(pixels,width,height);
 }finally{
  // Immediate disposal prevents a timed-out GPU operation keeping a project open.
  try{session?.dispose()}finally{try{map?.dispose()}finally{runtime.dispose()}}
 }
}
