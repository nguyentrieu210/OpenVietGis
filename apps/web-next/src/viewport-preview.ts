import {useEffect,useRef} from "react";
import {loadMapViewport,type ApiClient,type MapBounds,type SpatialLayer} from "@openvietgis/client-sdk";
import type {Feature,Geometry} from "geojson";
import * as ml from "./map-surface";
import {isLayoutResize} from "@openvietgis/spatial-workspace/map-resize";
import {verifyReadContext} from "../../frontend/src/platform/snapshot-guard";
import {tileLayerPolicy} from "./tile-layer-policy";
import type {LayerView} from "./LayerProperties";
import type {StudioRow} from "./studio-contract";

const MAX_LATITUDE=85.0511287798066;

/** Larger than one feature page, within the server's whole-source viewport ceiling. */
export const viewportPreviewEligible=(l:SpatialLayer)=>{const n=l.source.feature_count??0;return n>1000&&n<=50000&&l.lifecycle==="active"&&l.capabilities.some(c=>c.name==="feature_read"&&c.available&&c.actor_authorized)};

export function viewportBounds(west:number,south:number,east:number,north:number):MapBounds|null{
 const w=Math.max(-180,west),s=Math.max(-MAX_LATITUDE,south),e=Math.min(180,east),n=Math.min(MAX_LATITUDE,north);
 return w<e&&s<n?[w,s,e,n]:null;
}

/** Geometry-only, revision-pinned viewport read. Arrow and the JSON fallback pass the same scope guard. */
export async function loadViewportGeometry(client:ApiClient,org:string,pid:string,layer:SpatialLayer,[west,south,east,north]:MapBounds,signal:AbortSignal):Promise<Feature[]>{
 const page=await loadMapViewport(client,org,pid,layer.id,{content_revision:layer.source.content_revision,schema_revision:layer.source.schema_revision,west,south,east,north,limit:1000},signal);
 verifyReadContext(page.context,layer,org,pid);
 return page.items.map(i=>({type:"Feature",geometry:{type:i.geometry.type,coordinates:i.geometry.coordinates} as Geometry,properties:{}}));
}

type H={client:ApiClient;org:string;pid:string;map:React.RefObject<ml.Map|null>;ready:boolean;enabled:boolean;layers:SpatialLayer[];rows:StudioRow[];hidden:Set<string>;views:Record<string,LayerView>;styleFor:(l:SpatialLayer)=>{color:string;opacity:number;width:number;radius:number}};

/**
 * Progressive paint only (opt-in, VITE_OVG_ARROW_VIEWPORT=1): while the canonical attribute pages
 * are still loading, draw what the camera sees. Preview geometry never becomes a row, so it is not
 * selectable, editable, cached or exported, and it is removed when loading ends.
 */
export function useViewportPreview(h:H){
 const ref=useRef(h);ref.current=h;
 const targets=h.enabled&&import.meta.env.VITE_OVG_ARROW_VIEWPORT==="1"?h.layers.filter(l=>viewportPreviewEligible(l)&&!h.hidden.has(l.id)&&!tileLayerPolicy(h.views[l.id]).unsupported):[];
 const key=JSON.stringify(targets.map(l=>[l.id,l.source.content_revision,l.source.schema_revision]));
 useEffect(()=>{
  const m=h.map.current;if(!h.ready||!m||!targets.length)return;
  const drawn=new Set<string>();let abort=new AbortController(),timer:number|undefined;
  const remove=(id:string)=>{if(!drawn.delete(id))return;try{m.removeLayer(id);m.removeSource(id)}catch{/* map disposed */}};
  const draw=(layer:SpatialLayer,features:Feature[])=>{
   const id="viewport-preview-"+layer.id,data={type:"FeatureCollection" as const,features};
   if(drawn.has(id)){void (m.getSource(id) as ml.GeoJSONSource).setData(data);return}
   const s=ref.current,style=s.styleFor(layer),view=tileLayerPolicy(s.views[layer.id]),opacity=style.opacity*view.opacity,family=layer.source.schema?.geometry_family;
   const base={id,source:id,minzoom:view.min,maxzoom:Math.max(view.min,view.max)};
   const spec:ml.LayerSpecification=family==="Point"?{...base,type:"circle",paint:{"circle-color":style.color,"circle-radius":style.radius,"circle-opacity":opacity}}
    :family==="LineString"?{...base,type:"line",paint:{"line-color":style.color,"line-width":style.width,"line-opacity":opacity}}
    :{...base,type:"fill",paint:{"fill-color":style.color,"fill-opacity":opacity,"fill-outline-color":style.color}};
   m.addSource(id,{type:"geojson",data});
   m.addLayer(spec,m.getLayer("polygon")?"polygon":undefined);
   drawn.add(id);
  };
  // One request at a time keeps the preview from competing with the paged load.
  const load=async(signal:AbortSignal)=>{
   for(const layer of targets){
    const s=ref.current,b=m.getBounds(),bounds=viewportBounds(b.getWest(),b.getSouth(),b.getEast(),b.getNorth());
    if(signal.aborted||!bounds)return;
    if(s.rows.filter(r=>r.layer.id===layer.id).length>=(layer.source.feature_count??0)){remove("viewport-preview-"+layer.id);continue}
    try{const features=await loadViewportGeometry(s.client,s.org,s.pid,layer,bounds,signal);if(!signal.aborted)draw(layer,features)}
    catch{
     // The paged load reports errors. Remove geometry this refresh could not revalidate.
     if(!signal.aborted)remove("viewport-preview-"+layer.id);
    }
   }
  };
  // The delay lets cached and small projects finish without any extra read.
  const schedule=()=>{abort.abort();abort=new AbortController();window.clearTimeout(timer);const signal=abort.signal;timer=window.setTimeout(()=>void load(signal),500)};
  const moved=(event:unknown)=>{if(!isLayoutResize(event))schedule()};
  m.on("moveend",moved);schedule();
  return()=>{abort.abort();window.clearTimeout(timer);m.off("moveend",moved);for(const id of [...drawn])remove(id)};
 },[h.ready,key,h.org,h.pid]);
}
