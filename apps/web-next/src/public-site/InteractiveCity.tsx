import React,{useEffect,useRef,useState} from "react";
import * as maplibregl from "maplibre-gl";
import type {StyleSpecification} from "maplibre-gl";
import "maplibre-gl/dist/maplibre-gl.css";
import type {Lang} from "./release";
export default function InteractiveCity({lang}:{lang:Lang}){
 const host=useRef<HTMLDivElement>(null),map=useRef<maplibregl.Map|null>(null);
 const [mode,setMode]=useState<"street"|"3d">("street"),[error,setError]=useState(false),[ready,setReady]=useState(false);
 const [selected,setSelected]=useState("");
 useEffect(()=>{let active=true;let instance:maplibregl.Map|undefined;try{
 const style:StyleSpecification={version:8,sources:{city:{type:"geojson",data:"/brand/product/synthetic-city.geojson",attribution:"OpenVietGIS · synthetic sample"}},layers:[
 {id:"background",type:"background",paint:{"background-color":"#0b1929"}},
 {id:"water",type:"fill",source:"city",filter:["==",["get","kind"],"water"],paint:{"fill-color":"#164364"}},
 {id:"park",type:"fill",source:"city",filter:["==",["get","kind"],"park"],paint:{"fill-color":"#27634e"}},
 {id:"parcel",type:"fill",source:"city",filter:["==",["get","kind"],"parcel"],paint:{"fill-color":"#1e3b48","fill-outline-color":"#2d5260"}},
 {id:"street",type:"line",source:"city",filter:["in",["get","kind"],["literal",["street","arterial","bridge"]]],paint:{"line-color":["match",["get","kind"],"street","#75909d","#aebcc5"],"line-width":["interpolate",["linear"],["zoom"],12,0.5,16,2.3]}},
 {id:"building-flat",type:"fill",source:"city",filter:["==",["get","kind"],"building"],paint:{"fill-color":"#597e90"}},
 {id:"building-3d",type:"fill-extrusion",source:"city",filter:["==",["get","kind"],"building"],layout:{visibility:"none"},paint:{"fill-extrusion-color":["interpolate",["linear"],["get","height"],8,"#33576c",100,"#57d6c7"],"fill-extrusion-height":["get","height"],"fill-extrusion-base":0,"fill-extrusion-opacity":.95}},
 {id:"markers",type:"circle",source:"city",filter:["==",["get","kind"],"marker"],paint:{"circle-color":"#55efc7","circle-radius":5,"circle-stroke-color":"#ecfffa","circle-stroke-width":1}}
 ]};
 instance=new maplibregl.Map({container:host.current!,style,center:[0,0],zoom:13.5,minZoom:11,maxZoom:18,maxBounds:[[-.065,-.05],[.065,.05]],attributionControl:false});
 map.current=instance;instance.addControl(new maplibregl.NavigationControl({showCompass:true}),"top-right");instance.addControl(new maplibregl.AttributionControl({compact:true}),"bottom-right");
 instance.once("load",()=>{if(active)setReady(true)});
 instance.on("error",()=>{if(active)setError(true)});
 instance.on("click","building-flat",e=>{if(active)setSelected(String(e.features?.[0]?.properties?.name??""))});
 instance.on("click","building-3d",e=>{if(active)setSelected(String(e.features?.[0]?.properties?.name??""))});
 }catch{setError(true)}return()=>{active=false;map.current=null;instance?.remove()}},[]);
 function change(next:"street"|"3d"){const m=map.current;if(!m||!ready)return;setMode(next);m.setLayoutProperty("building-3d","visibility",next==="3d"?"visible":"none");m.setLayoutProperty("building-flat","visibility",next==="3d"?"none":"visible");m.jumpTo({pitch:next==="3d"?58:0,bearing:next==="3d"?-24:0,zoom:next==="3d"?14.5:13.5});}
 const t=(vi:string,en:string)=>lang==="vi"?vi:en;
 return <div className="mf-live-map"><div ref={host} className="mf-live-canvas" aria-label={t("Bản đồ tương tác dữ liệu tổng hợp","Interactive synthetic map")}/>{error&&<div className="mf-live-fallback"><img src="/brand/product/city-street.svg" alt={t("Bản đồ mẫu","Sample map")}/><p role="status">{t("Không thể mở WebGL; đang hiển thị bản đồ tĩnh.","WebGL unavailable; showing static map.")}</p></div>}<div className="mf-live-tools"><button disabled={!ready||error} aria-pressed={mode==="street"} onClick={()=>change("street")}>2D</button><button disabled={!ready||error} aria-pressed={mode==="3d"} onClick={()=>change("3d")}>3D</button></div><div className="mf-live-note">{selected||t("Chọn công trình để xem mã mẫu","Select a building to inspect its sample ID")} · {t("Dữ liệu tổng hợp","Synthetic data")}</div></div>
}
