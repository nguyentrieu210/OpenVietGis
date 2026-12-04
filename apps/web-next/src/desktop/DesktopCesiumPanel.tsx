import {useEffect,useRef,useState} from "react";
import {loadCesium} from "@openvietgis/spatial-workspace/cesium3d";
import {unifiedAssets,type UnifiedAsset} from "../../../frontend/src/platform/desktop";
import {RenderScheduler} from "./resourceScheduler";
// The shared self-hosted runtime only; no ion, network imagery, terrain or
// external tileset. Raster bytes use the same revision-bound IPC as MapLibre.
export default function DesktopCesiumPanel({handle,revision,asset,style,center}:{handle:string;revision:string;asset?:UnifiedAsset;style:{band:number;min:number;max:number};center:[number,number]}){
 const div=useRef<HTMLDivElement>(null),[status,setStatus]=useState("Đang mở Cesium…");
 const initial=useRef(center);
 useEffect(()=>{
  const abort=new AbortController();const scope=handle+":"+revision+":"+asset?.id;const scheduler=new RenderScheduler(32*1024*1024,4,32);scheduler.activate(scope);
  let widget:InstanceType<Awaited<ReturnType<typeof loadCesium>>["CesiumWidget"]>|undefined;
  let resize:ResizeObserver|undefined;
  void (async()=>{
   const c=await loadCesium();if(abort.signal.aborted||!div.current)return;
   widget=new c.CesiumWidget(div.current,{baseLayer:false,terrainProvider:new c.EllipsoidTerrainProvider(),skyBox:false,skyAtmosphere:false,scene3DOnly:true,requestRenderMode:true,maximumRenderTimeChange:Infinity,showRenderLoopErrors:false,shouldAnimate:false,msaaSamples:1});
   widget.scene.globe.tileCacheSize=64;
   widget.camera.setView({destination:c.Cartesian3.fromDegrees(initial.current[0],initial.current[1],250000)});
   if(asset){
    const provider=new c.UrlTemplateImageryProvider({url:new URL("desktop-local-raster/{z}/{x}/{y}.png",location.origin).href.replace(/%7B/gi,"{").replace(/%7D/gi,"}"),tilingScheme:new c.WebMercatorTilingScheme(),maximumLevel:22});
    provider.requestImage=(x,y,z,request)=>{
     const controller=new AbortController(),cancel=()=>controller.abort();
     if(abort.signal.aborted)return undefined;
     abort.signal.addEventListener("abort",cancel,{once:true});if(request)request.cancelFunction=cancel;
     return scheduler.read(scope,`${z}/${x}/${y}`,controller.signal,s=>unifiedAssets.renderRaster(handle,asset.id,revision,z,x,y,asset.kind==="tiff"?style.band:null,asset.kind==="tiff"?[style.min,style.max]:null,s))
      .then(async b=>{if(controller.signal.aborted)throw new DOMException("Aborted","AbortError");const url=URL.createObjectURL(new Blob([b],{type:"image/png"}));try{const image=new Image();image.src=url;await image.decode();return image}finally{URL.revokeObjectURL(url)}})
      .then(image=>{if(controller.signal.aborted)throw new DOMException("Aborted","AbortError");return image})
      .finally(()=>abort.signal.removeEventListener("abort",cancel));
    };
    widget.imageryLayers.addImageryProvider(provider);
   }
   resize=new ResizeObserver(()=>{if(widget&&!widget.isDestroyed()){widget.resize();widget.scene.requestRender()}});resize.observe(div.current);
   setStatus(asset?"Cesium · raster cục bộ theo revision":"Cesium · ellipsoid WGS84, không tải nền mạng");
  })().catch(e=>{if(!abort.signal.aborted)setStatus(String(e))});
  return()=>{abort.abort();scheduler.activate("");resize?.disconnect();if(widget&&!widget.isDestroyed())widget.destroy()};
 },[handle,revision,asset,style]);
 return <section><p role="status">{status}</p><div ref={div} style={{height:420,width:"100%",position:"relative"}} aria-label="Địa cầu offline"/></section>
}
