// SPEC 088: GeoPackage layers reuse the Web style document (LayerView) and symbology modules.
import type {Geometry} from "geojson";
import type {MapStyle,SpatialLayer,SpatialFeature} from "@openvietgis/client-sdk";
import type {StudioRow} from "../studio-contract";
import {categoryColor,categoryKey,gradClassIndex,gradColor,matchesLayerView,type LayerView} from "../LayerProperties";
import {ruleFor} from "../symbology/rule-style";
import type {AttributeField,FeatureRow,LayerStyle} from "../platform/desktop";
import {attributeColumns} from "./layer-presentation";

type SourceField=SpatialLayer["source"]["schema"]["fields"][number];
/** Feature property carrying the computed renderer color; prefixed so it never shadows an attribute. */
export const COLOR_PROPERTY="__ovg_color";
const MAX_STYLE_FIELDS=16;
const kinds={text:"text",integer:"integer",number:"decimal",boolean:"boolean"} as const;

/** Local attributes are keyed by name, so `field_id` is the name. Schemaless layers infer from a page. */
export function sourceFields(schema:readonly AttributeField[]|null,rows:readonly FeatureRow[]):SourceField[]{
 if(schema?.length)return schema.map((f,i)=>({field_id:f.name,name:f.name,ordinal:i,type:kinds[f.kind],nullable:!f.required}));
 return attributeColumns(rows).map((name,i)=>{
  const sample=rows.map(r=>r.attributes[name]).find(v=>v!==null&&v!==undefined);
  return {field_id:name,name,ordinal:i,type:typeof sample==="number"?"decimal":typeof sample==="boolean"?"boolean":"text",nullable:true};
 });
}

const capability=(name:SpatialLayer["capabilities"][number]["name"])=>({name,technical_supported:true,available:true,required_permission:null,actor_authorized:true});
/** The Web layer contract for a project layer; storage is always canonical WGS 84. */
export function localLayer(id:string,name:string,fields:SourceField[],featureCount:number|null=null):SpatialLayer{
 const now=new Date(0).toISOString();
 return {id,organization_id:"local",project_id:"local",name,source_id:id,lifecycle:"active",layer_revision:0,created_at:now,updated_at:now,retired_at:null,
  capabilities:(["metadata_read","feature_read","render","edit","style","query","analysis","export"] as const).map(capability),
  source:{id,organization_id:"local",project_id:"local",name,kind:"manual",lifecycle:"active",validation_state:"ready",validation_reason:null,
   provenance:{reference_key:"geopackage",fixture_version:"",manifest_digest:"",source_asset_id:null},
   source_crs:null,stored_crs:null,feature_count_state:featureCount===null?"unavailable":"known",feature_count:featureCount,extent_state:"unavailable",extent:null,
   catalog_revision:0,content_revision:"local",schema_revision:"local",created_at:now,updated_at:now,retired_at:null,
   schema:{schema_revision:"local",fields,geometry_family:"mixed",dimensions:"XY",state:"known"}}};
}
export function localRow(layer:SpatialLayer,key:string,attributes:Record<string,unknown>,geometry:Geometry|null,color=""):StudioRow{
 return {key,layer,color,geometry,feature:{feature_id:key,attributes:attributes as SpatialFeature["attributes"],geometry_state:geometry?"present":"absent"}};
}

/** Attribute names the renderer, filter and labels need; nothing else is read from the store. */
// shortcut: data-defined paint and diagram fields are not requested, so Desktop does not render them; add them when the local map adopts the Web paint pipeline.
export function styleFields(view:LayerView|undefined,names:readonly string[]):string[]{
 if(!view)return [];
 const out=new Set<string>();
 // The host bounds field names at 128 UTF-8 bytes.
 const add=(f:string|undefined)=>{if(f&&f!=="__expression__"&&new TextEncoder().encode(f).length<=128)out.add(f)};
 const fromExpression=(e:string)=>{for(const n of names)if(e.includes(n))add(n)};
 if(view.renderer==="categorized")add(view.categoryField);
 if(view.renderer==="graduated")add(view.gradField);
 if(view.renderer==="rules")for(const r of view.rules??[])add(r.field);
 add(view.filterField);
 if(!view.labelHidden){
  if(view.labelField==="__expression__")fromExpression(view.labelExpression);else add(view.labelField);
  for(const r of view.labelRules??[]){add(r.field);fromExpression(r.expression)}
 }
 return [...out].slice(0,MAX_STYLE_FIELDS);
}

/** The renderer's color, or undefined for single/default styles and unmatched rules, which use the layer's own fill and stroke. */
export function featureColor(attrs:Record<string,unknown>,view:LayerView,fields:readonly SourceField[]):string|undefined{
 if(view.renderer==="categorized")return categoryColor(categoryKey(attrs[view.categoryField]),view);
 if(view.renderer==="graduated")return gradColor(gradClassIndex(attrs[view.gradField],view.gradBreaks),view);
 if(view.renderer==="rules")return ruleFor(attrs,view.rules??[],fields)?.color;
 return undefined;
}

/** Applies the style document to one viewport: drops filtered features, colors the rest, returns label rows. */
export function styleViewport(data:GeoJSON.FeatureCollection,layer:SpatialLayer,view:LayerView,fallback:string){
 const rows:StudioRow[]=[],features:GeoJSON.Feature[]=[];
 for(const f of data.features){
  const attrs=f.properties??{},row=localRow(layer,String(f.id),attrs,f.geometry);
  if(!matchesLayerView(row,view))continue;
  // Only a computed color is written: the map paint falls back to the live layer style.
  const color=featureColor(attrs,view,layer.source.schema.fields);
  row.color=color??fallback;
  rows.push(row);features.push(color===undefined?f:{...f,properties:{...attrs,[COLOR_PROPERTY]:color}});
 }
 return {data:{type:"FeatureCollection",features} as GeoJSON.FeatureCollection,rows};
}

/** One `size` drives point radius and line width in the GeoPackage style. */
export function mapStyle(s:LayerStyle):MapStyle{return {color:s.color,opacity:s.opacity,width:s.size??2,radius:s.size??5}}
export function layerStyle(next:MapStyle,old:LayerStyle):LayerStyle{
 const before=mapStyle(old);
 const size=next.radius!==before.radius?next.radius:next.width!==before.width?next.width:old.size;
 return {...old,color:next.color,opacity:next.opacity,...(size===undefined?{}:{size})};
}
