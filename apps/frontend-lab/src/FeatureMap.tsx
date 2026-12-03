import {useEffect,useRef,useState} from "react";
import {Alert} from "@openvietgis/ui-react/arco";
import type {SpatialFeature} from "@openvietgis/client-sdk";
// The one MapLibre boundary shared with the existing Studio (renderer, worker and CSS bootstrap).
import {Map as MapSurface,NavigationControl,LngLatBounds,configureMapSurface,type GeoJSONSource,type MapMouseEvent} from "../../web-next/src/map-surface";

type Data=Parameters<GeoJSONSource["setData"]>[0];
// Callers pass pages checked by verifyFeaturePage, so every present geometry is EPSG:4326.
const collection=(features:readonly SpatialFeature[])=>({type:"FeatureCollection",features:features.flatMap(f=>f.geometry_state==="present"&&f.geometry?[{type:"Feature" as const,properties:{fid:f.feature_id},geometry:{type:f.geometry.type,coordinates:f.geometry.coordinates}}]:[])}) as Data;
function extend(bounds:LngLatBounds,value:unknown){
 if(!Array.isArray(value))return;
 if(typeof value[0]==="number")bounds.extend([value[0],Number(value[1])]);else for(const item of value)extend(bounds,item);
}

export default function FeatureMap({features,picked,onPick}:{features:readonly SpatialFeature[];picked:string;onPick:(id:string)=>void}){
 const host=useRef<HTMLDivElement>(null),map=useRef<MapSurface|null>(null),pick=useRef(onPick);
 const [ready,setReady]=useState(false),[failed,setFailed]=useState(false);
 pick.current=onPick;
 useEffect(()=>{
  let instance:MapSurface;
  try{
   configureMapSurface();
   instance=new MapSurface({container:host.current!,center:[106.4,14.7],zoom:4,attributionControl:false,style:{version:8,
    sources:{page:{type:"geojson",data:{type:"FeatureCollection",features:[]}},pick:{type:"geojson",data:{type:"FeatureCollection",features:[]}}},
    layers:[
     {id:"background",type:"background",paint:{"background-color":"#dce7eb"}},
     {id:"fill",type:"fill",source:"page",filter:["==",["geometry-type"],"Polygon"],paint:{"fill-color":"#165dff","fill-opacity":0.25}},
     {id:"line",type:"line",source:"page",paint:{"line-color":"#165dff","line-width":2}},
     {id:"point",type:"circle",source:"page",filter:["==",["geometry-type"],"Point"],paint:{"circle-color":"#165dff","circle-radius":5}},
     {id:"pick-line",type:"line",source:"pick",paint:{"line-color":"#d25f00","line-width":4}},
     {id:"pick-point",type:"circle",source:"pick",filter:["==",["geometry-type"],"Point"],paint:{"circle-color":"#d25f00","circle-radius":8}},
    ]}});
  }catch{setFailed(true);return;}
  map.current=instance;
  instance.addControl(new NavigationControl(),"top-right");
  instance.on("load",()=>setReady(true));
  instance.on("click",(event:MapMouseEvent)=>{const hit=instance.queryRenderedFeatures(event.point,{layers:["point","line","fill"]})[0];if(hit)pick.current(String(hit.properties.fid));});
  const resize=new ResizeObserver(()=>instance.resize());
  resize.observe(host.current!);
  return()=>{resize.disconnect();instance.remove();map.current=null;};
 },[]);
 useEffect(()=>{
  const current=map.current;
  if(!ready||!current)return;
  (current.getSource("page") as GeoJSONSource).setData(collection(features));
  const bounds=new LngLatBounds();
  try{for(const f of features)if(f.geometry_state==="present")extend(bounds,f.geometry?.coordinates);if(!bounds.isEmpty())current.fitBounds(bounds,{padding:32,maxZoom:17,duration:0});}catch{/* out-of-range coordinates: keep the current camera */}
 },[ready,features]);
 useEffect(()=>{
  if(ready&&map.current)(map.current.getSource("pick") as GeoJSONSource).setData(collection(features.filter(f=>f.feature_id===picked)));
 },[ready,features,picked]);
 return <>
  {failed&&<Alert type="warning" content="Thiết bị không hiển thị được bản đồ (WebGL). Bảng thuộc tính vẫn sử dụng được."/>}
  <div ref={host} className="lab-feature-map" role="region" aria-label="Bản đồ xem trước trang dữ liệu" hidden={failed}/>
 </>;
}
