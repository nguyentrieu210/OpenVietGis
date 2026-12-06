// SPEC 093: per-layer symbol, heatmap and cluster options stored in LayerView (Web workspace and Desktop style document).
import {isFillPattern,isLineDash,isMarker,markerImageId,patternImageId,dashArray,type FillPattern,type LineDash,type MarkerId} from "./symbols.ts";
import {numeric} from "./graduated.ts";
import type {Feature} from "geojson";
export type HeatmapOptions={radius:number;intensity:number;weightField:string};
export type ClusterOptions={radius:number;maxZoom:number;minPoints:number};
export type LayerSymbols={marker?:MarkerId;fillPattern?:FillPattern;lineDash?:LineDash;heatmap?:HeatmapOptions;cluster?:ClusterOptions};
const num=(x:unknown,fallback:number,min:number,max:number)=>typeof x==="number"&&Number.isFinite(x)?Math.min(max,Math.max(min,x)):fallback;
export const defaultHeatmap:HeatmapOptions={radius:20,intensity:1,weightField:""};
export const defaultCluster:ClusterOptions={radius:50,maxZoom:14,minPoints:2};
/** Unknown or default values are dropped, so older saved views stay byte-identical. */
export function cleanLayerSymbols(raw:unknown):LayerSymbols{
 const v=(raw&&typeof raw==="object"?raw:{}) as Record<string,unknown>,out:LayerSymbols={};
 if(isMarker(v.marker)&&v.marker!=="circle")out.marker=v.marker;
 if(isFillPattern(v.fillPattern)&&v.fillPattern!=="solid")out.fillPattern=v.fillPattern;
 if(isLineDash(v.lineDash)&&v.lineDash!=="solid")out.lineDash=v.lineDash;
 const h=v.heatmap as Record<string,unknown>|undefined;
 if(h&&typeof h==="object")out.heatmap={radius:Math.round(num(h.radius,20,2,80)),intensity:num(h.intensity,1,.1,5),weightField:typeof h.weightField==="string"?h.weightField.slice(0,128):""};
 const c=v.cluster as Record<string,unknown>|undefined;
 if(c&&typeof c==="object")out.cluster={radius:Math.round(num(c.radius,50,10,200)),maxZoom:Math.round(num(c.maxZoom,14,0,22)),minPoints:Math.round(num(c.minPoints,2,2,100))};
 return out;
}
export const SELECTED_COLOR="#ffd400";
type View=LayerSymbols&{renderer:string};
/**
 * Extra GeoJSON properties for one feature. Point layers drawn as heatmap or clusters are hidden from the normal
 * point templates; their image ids carry the final colour so any map instance can rebuild them.
 */
export function symbolProperties(view:View|undefined,family:string|undefined,color:string,attributes:Record<string,unknown>,heatMax:number){
 if(!view)return {};
 const point=family==="Point",heat=point&&view.renderer==="heatmap",cluster=point&&!heat&&!!view.cluster;
 const w=heat&&view.heatmap?.weightField?numeric(attributes[view.heatmap.weightField]):null;
 return {
  ...(point&&view.marker?{markerImage:markerImageId(view.marker,color),markerSelected:markerImageId(view.marker,SELECTED_COLOR)}:{}),
  ...(family==="Polygon"&&view.fillPattern?{fillStyle:view.fillPattern,patternImage:view.fillPattern==="none"?"":patternImageId(view.fillPattern,color)}:{}),
  ...(heat||cluster?{pointHidden:true}:{}),
  ...(heat?{heat:true,heatWeight:view.heatmap?.weightField?w!==null&&heatMax>0?Math.max(0,Math.min(1,w/heatMax)):0:1}:{}),
 };
}
/**
 * Features for each clustered layer's cluster source. symbolProperties hides Point and MultiPoint alike, and
 * clustering only reads Point geometry, so a MultiPoint becomes one point per member with the same id and properties.
 */
export function clusterPoints(features:readonly Feature[],layers:ReadonlySet<string>){
 const out=new Map<string,Feature[]>();if(!layers.size)return out;
 for(const f of features){
  const id=String(f.properties?.layerId??""),g=f.geometry;if(!layers.has(id))continue;
  const points:Feature[]=g.type==="Point"?[f]:g.type==="MultiPoint"?g.coordinates.map(coordinates=>({...f,geometry:{type:"Point" as const,coordinates}})):[];
  if(!points.length)continue;
  const list=out.get(id);if(!list){out.set(id,points);continue}
  for(const p of points)list.push(p);
 }
 return out;
}
/** Largest positive weight among loaded rows; weights are normalised to 0–1 per layer. */
export function heatMaximum(view:View|undefined,rows:readonly {feature:{attributes:Record<string,unknown>}}[]){
 const f=view?.renderer==="heatmap"?view.heatmap?.weightField:"";if(!f)return 0;
 let max=0;for(const r of rows){const n=numeric(r.feature.attributes[f]);if(n!==null&&n>max)max=n}return max;
}
/** Renderer dash array for a layer, or undefined to reset the paint property to solid. */
export const layerDash=(view:View|undefined)=>view?.lineDash?dashArray(view.lineDash):undefined;
