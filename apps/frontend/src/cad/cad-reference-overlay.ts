/**
 * SPEC 102: read-only CAD reference overlays on the GIS map. Display only: prefixed sources
 * and layers carry no GIS `layerId`, never use the `core` source, so selection, snapping and
 * editing do not see them. Never touches sources or layers outside the prefix.
 */
import type {FeatureCollection} from "geojson";
import type {CircleLayerSpecification,GeoJSONSource,LineLayerSpecification,Map as MLMap} from "../map-surface";
import type {CadReferenceProps} from "./cad-reference.ts";

export const CAD_REFERENCE_PREFIX="ovg-cad-ref:";
export type OverlayMap=Pick<MLMap,"getStyle"|"getSource"|"addSource"|"removeSource"|"getLayer"|"addLayer"|"removeLayer"|"setLayoutProperty"|"queryRenderedFeatures">;
export type CadReferenceOverlayItem={key:string;collection:FeatureCollection;visible:boolean};

const COLOR="#f97316";
// Collection last given to each source, per map; a style change drops the source and the re-add uses the current collection.
const applied=new WeakMap<OverlayMap,Map<string,FeatureCollection>>();
const own=(id:string)=>id.startsWith(CAD_REFERENCE_PREFIX);

/** Idempotent; call on every change and again after `style.load`. */
export function syncCadReferenceLayers(map:OverlayMap,items:readonly CadReferenceOverlayItem[]):void{
 const style=map.getStyle();if(!style)return;
 const seen=applied.get(map),next=new Map<string,FeatureCollection>(),wanted=new Set(items.map(i=>CAD_REFERENCE_PREFIX+i.key));
 for(const l of style.layers)if(own(l.id)&&!wanted.has("source" in l?l.source:""))map.removeLayer(l.id);
 for(const id of Object.keys(style.sources))if(own(id)&&!wanted.has(id))map.removeSource(id);
 for(const {key,collection,visible} of items){
  const id=CAD_REFERENCE_PREFIX+key,source=map.getSource(id) as GeoJSONSource|undefined,visibility=visible?"visible":"none";
  if(!source)map.addSource(id,{type:"geojson",data:collection});
  else if(seen?.get(id)!==collection)source.setData(collection);
  next.set(id,collection);
  const line:LineLayerSpecification={id:id+":line",type:"line",source:id,filter:["in",["geometry-type"],["literal",["LineString","Polygon"]]],layout:{visibility},paint:{"line-color":COLOR,"line-width":1.5}};
  const point:CircleLayerSpecification={id:id+":point",type:"circle",source:id,filter:["==",["geometry-type"],"Point"],layout:{visibility},paint:{"circle-color":COLOR,"circle-radius":4,"circle-stroke-color":"#ffffff","circle-stroke-width":1}};
  for(const spec of [line,point])if(!map.getLayer(spec.id))map.addLayer(spec);else map.setLayoutProperty(spec.id,"visibility",visibility);
 }
 applied.set(map,next);
}

/** Identify: topmost rendered CAD reference feature at a screen point, or null. */
export function cadReferenceAt(map:OverlayMap,point:[number,number]):CadReferenceProps|null{
 const layers=map.getStyle()?.layers.map(l=>l.id).filter(own)??[];
 if(!layers.length)return null;
 for(const f of map.queryRenderedFeatures(point,{layers})){const p=f.properties;
  if(typeof p?.handle==="string"&&typeof p.cad_layer==="string"&&typeof p.cad_entity==="string"&&typeof p.reference_key==="string")return {handle:p.handle,cad_layer:p.cad_layer,cad_entity:p.cad_entity,reference_key:p.reference_key};
 }
 return null;
}
