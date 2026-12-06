// SPEC 093: one SVG rendering of a layer symbol for style previews and layout legends.
import React,{useId} from "react";
import {MARKERS,LINE_DASHES,hatchPath,type FillPattern,type LineDash,type MarkerId,type MarkerPart} from "./symbols";
type Props={family?:string;color:string;x:number;y:number;w:number;h:number;opacity?:number;width?:number;marker?:MarkerId;fillPattern?:FillPattern;lineDash?:LineDash;outline?:string};
export function SymbolGlyph({family,color,x,y,w,h,opacity=1,width=1,marker,fillPattern,lineDash,outline}:Props){
 const id=useId().replace(/[^a-zA-Z0-9_-]/g,"");
 const dash=lineDash?LINE_DASHES[lineDash].dash.map(n=>n*width).join(" "):undefined;
 if(family==="Point"){
  const s=Math.min(w,h);
  if(!marker)return <circle cx={x+w/2} cy={y+h/2} r={s*.32} fill={color} fillOpacity={opacity} stroke="#ffffff" strokeWidth={s*.04}/>;
  const parts:readonly MarkerPart[]=MARKERS[marker].parts;
  return <g transform={`translate(${x+w/2-s/2} ${y+h/2-s/2}) scale(${s/24})`} opacity={opacity}>{parts.map(([,d],i)=><path key={"h"+i} d={d} fill="none" stroke="#ffffff" strokeWidth={3} strokeLinejoin="round"/>)}{parts.map(([mode,d],i)=>mode==="s"?<path key={i} d={d} fill="none" stroke={color} strokeWidth={2} strokeLinejoin="round" strokeLinecap="round"/>:<path key={i} d={d} fill={mode==="h"?"#ffffff":color}/>)}</g>;
 }
 if(family==="LineString")return <path d={`M${x} ${y+h*.75} L${x+w*.35} ${y+h*.25} L${x+w*.65} ${y+h*.7} L${x+w} ${y+h*.3}`} fill="none" stroke={color} strokeOpacity={opacity} strokeWidth={width} strokeDasharray={dash} strokeLinecap="round"/>;
 const S=Math.max(1,Math.min(w,h)/3),hatch=fillPattern&&fillPattern!=="solid"&&fillPattern!=="none";
 return <>{hatch&&<defs><pattern id={"ovg-hatch-"+id} width={S} height={S} patternUnits="userSpaceOnUse">{fillPattern==="dots"?<circle cx={S/2} cy={S/2} r={S*.16} fill={color}/>:<path d={hatchPath(fillPattern,S)} stroke={color} strokeWidth={S*.13} fill="none"/>}</pattern></defs>}<rect x={x} y={y} width={w} height={h} fill={fillPattern==="none"?"none":hatch?`url(#ovg-hatch-${id})`:color} fillOpacity={opacity} stroke={outline??color} strokeWidth={Math.max(.2,width*.25)} strokeDasharray={dash}/></>;
}
