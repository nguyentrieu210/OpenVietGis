import {useEffect,useRef,useState} from "react";
import {prepareCesium3d} from "@openvietgis/spatial-workspace/cesium3d";
import {footprint3d} from "@openvietgis/spatial-workspace/footprint3d";
import {parseStaticModel} from "@openvietgis/spatial-workspace/gltf";
import {desktop} from "../../../frontend/src/platform/desktop";
import type {SelectableFootprintEngine} from "@openvietgis/spatial-workspace/maplibre3d";

export default function PhotoTerrainPanel({handle,productId}:{handle:string;productId:string}){
 const div=useRef<HTMLDivElement>(null),[status,setStatus]=useState("Đang kiểm tra DSM…");
 useEffect(()=>{
  const c=new AbortController();let engine:SelectableFootprintEngine|undefined;
  void (async()=>{
   const b=await desktop.photoTerrainScene(handle,productId);c.signal.throwIfAborted();
   if(b.byteLength<8||b.byteLength>4*1024*1024+4096)throw Error("PHOTO_TERRAIN_SCENE_LIMIT");
   const n=new DataView(b).getUint32(0,true);
   if(!n||n>4092||4+n>=b.byteLength)throw Error("INVALID_TERRAIN_HEADER");
   const m=JSON.parse(new TextDecoder().decode(b.slice(4,4+n))) as {anchor:[number,number,number];triangles:number;sha256:string};
   if(!Array.isArray(m.anchor)||m.anchor.length!==3||!m.anchor.every(Number.isFinite)||Math.abs(m.anchor[0])>180||Math.abs(m.anchor[1])>85||m.anchor[2]!==0||!Number.isInteger(m.triangles)||m.triangles<1||m.triangles>100000||!/^[a-f0-9]{64}$/.test(m.sha256))throw Error("INVALID_TERRAIN_HEADER");
   const glb=b.slice(4+n);
   const hash=Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256",glb)),v=>v.toString(16).padStart(2,"0")).join("");
   if(hash!==m.sha256)throw Error("INVALID_TERRAIN_DIGEST");
   const model=parseStaticModel(glb,"glb");
   if(model.triangles!==m.triangles)throw Error("INVALID_TERRAIN_TRIANGLES");
   c.signal.throwIfAborted();if(!div.current)return;
   const next=await prepareCesium3d(div.current,footprint3d([],"EPSG:4326","relative-flat-reference"),{longitude:m.anchor[0],latitude:m.anchor[1],zoom:17,bearing:0,pitch:45},c.signal,()=>{},{offlineOnly:true});
   if(c.signal.aborted){next.dispose();return;}
   engine=next;next.activate();
   if(!next.replaceModels)throw Error("TERRAIN_RENDERER_UNSUPPORTED");
   next.replaceModels([{id:"photo:"+productId,placement:{model,longitude:m.anchor[0],latitude:m.anchor[1],altitude:0,rotationDeg:0,scale:1}}]);
   setStatus("Cesium offline · "+model.triangles.toLocaleString("vi-VN")+" tam giác · DSM, chưa có texture");
  })().catch(e=>{if(!c.signal.aborted){engine?.dispose();engine=undefined;setStatus(String(e))}});
  return()=>{c.abort();engine?.dispose()};
 },[handle,productId]);
 return <section><p role="status">{status}</p><div ref={div} className="studio-terrain-view" style={{position:"relative"}} aria-label="Mô hình địa hình Photogrammetry trong Cesium"/></section>;
}
