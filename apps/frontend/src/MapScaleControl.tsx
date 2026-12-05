import {useEffect,useId,useRef,useState} from "react";
import type {Map as GisMap} from "./map-surface";

const presets=[500,1000,2000,2500,5000,10000,25000,50000,100000,250000,500000,1000000];
const format=(scale:number)=>"1:"+Math.round(scale).toLocaleString("vi-VN");

/** Nominal screen scale at the map centre, at 96 CSS pixels per inch. */
export function screenMapScale(map:GisMap){
 const canvas=map.getCanvas(),x=canvas.clientWidth/2,y=canvas.clientHeight/2;
 return Math.max(1,map.unproject([x,y]).distanceTo(map.unproject([x+100,y]))/100*96/.0254);
}

export function MapScaleControl({map,ready}:{map:{readonly current:GisMap|null|undefined};ready:boolean}){
 const list=useId(),editing=useRef(false);
 const [text,setText]=useState("—");
 useEffect(()=>{
  const m=map.current;if(!m||!ready){setText("—");return}
  const refresh=()=>{if(!editing.current)setText(format(screenMapScale(m)))};
  refresh();m.on("moveend",refresh);m.on("resize",refresh);
  return ()=>{m.off("moveend",refresh);m.off("resize",refresh)};
 },[map,ready]);
 const apply=(value:string)=>{
  const m=map.current;if(!m||!ready)return;
  const raw=value.trim().replace(/^1\s*:\s*/,""),digits=raw.replace(/[.,\s]/g,"");
  const requested=/^\d+$/.test(digits)?Number(digits):NaN;
  if(requested>0&&Number.isSafeInteger(requested))m.setZoom(Math.min(m.getMaxZoom(),Math.max(m.getMinZoom(),m.getZoom()+Math.log2(screenMapScale(m)/requested))));
  setText(format(screenMapScale(m)));
 };
 return <label className="ovg-map-scale">Tỷ lệ <input list={list} aria-label="Tỷ lệ bản đồ" title="Tỷ lệ bản đồ · chọn hoặc gõ rồi Enter" value={text} disabled={!ready}
  onFocus={e=>{editing.current=true;e.currentTarget.select()}} onBlur={()=>{editing.current=false;if(ready&&map.current)setText(format(screenMapScale(map.current)))}}
  onChange={e=>{const v=e.target.value;setText(v);if(presets.some(n=>format(n)===v))apply(v)}}
  onKeyDown={e=>{if(e.key==="Enter"){e.preventDefault();apply(text);e.currentTarget.blur()}}}/>
  <datalist id={list}>{presets.map(n=><option key={n} value={format(n)}/>)}</datalist></label>;
}
