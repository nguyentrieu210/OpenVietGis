// Canonical GIS layer drawn read-only under a CAD drawing (SPEC 102 FR-006). Pure: no fetch or React.
import {checkReference,displayToCad,gisLayerReference} from "@openvietgis/spatial-workspace/spatial-reference";
import type {CadPlacement,GisLayerRecord,ReferenceRejection,SpatialReference} from "@openvietgis/spatial-workspace/spatial-reference";
import type {ProjectScope} from "@openvietgis/spatial-workspace/session";

/** SVG coordinates of the drawing viewer: (x,-y) in drawing units. id is the feature id; a MultiPoint yields one point per position. */
export type SvgShape={id:string;kind:"point";x:number;y:number}|{id:string;kind:"path";d:string;closed:boolean};
type Rec=Record<string,unknown>;

/** Exact match of a canonical feature page to the pinned layer revision, EPSG:3857 response with geometry. */
export function checkGisPage(page:unknown,layer:GisLayerRecord,scope:ProjectScope):boolean{
 const p=page as Rec|null,c=p?.context as Rec|null|undefined;
 if(!c||typeof c!=="object"||!Array.isArray(p!.items))return false;
 if(c.organization_id!==scope.organizationId||c.project_id!==scope.projectId||c.layer_id!==layer.id||c.source_id!==layer.source_id||c.content_revision!==layer.source.content_revision||c.schema_revision!==layer.source.schema_revision||(c.response_crs as Rec|null)?.code!==3857||c.geometry_included!==true)return false;
 const ids=(p!.items as unknown[]).map(f=>(f as Rec|null)?.feature_id);
 return ids.every(id=>typeof id==="string"&&id.length>0)&&new Set(ids).size===ids.length;
}

const LIMIT={};
/** EPSG:3857 feature geometry → drawing SVG through the inverse placement. Fails closed: no truncation or partial result. */
export function gisToDrawing(placement:CadPlacement,items:readonly {feature_id:string;geometry?:unknown}[],caps:{maxFeatures?:number;maxVertices?:number}={}):{ok:true;shapes:SvgShape[];skipped:number}|{ok:false;reason:"limit"|"invalid"}{
 if(!Array.isArray(items))return {ok:false,reason:"invalid"};
 if(items.length>(caps.maxFeatures??5000))return {ok:false,reason:"limit"};
 const maxVertices=caps.maxVertices??100_000,shapes:SvgShape[]=[];let vertices=0,skipped=0;
 const list=(v:unknown,min:number)=>{if(!Array.isArray(v)||v.length<min)throw Error("Geometry");return v};
 const xy=(q:unknown)=>{
  if(!Array.isArray(q)||(q.length!==2&&q.length!==3)||!q.every(Number.isFinite))throw Error("Position");
  if(++vertices>maxVertices)throw LIMIT;
  const [x,y]=displayToCad(placement,[q[0],q[1]]);return {x,y:-y};
 };
 const pt=(q:unknown)=>{const p=xy(q);return p.x+" "+p.y};
 const line=(v:unknown)=>"M"+list(v,2).map(pt).join("L");
 const poly=(v:unknown)=>list(v,1).map(r=>"M"+list(r,4).map(pt).join("L")+"Z").join("");
 try{
  for(const f of items){
   if(typeof f?.feature_id!=="string"||!f.feature_id)throw Error("Feature");
   const g=f.geometry as Rec|null|undefined,id=f.feature_id;
   if(g===null||g===undefined){skipped++;continue}
   if(typeof g!=="object"||(g.coordinate_reference!==undefined&&(g.coordinate_reference as Rec|null)?.code!==3857))throw Error("CRS");
   const c=g.coordinates;
   if(g.type==="Point")shapes.push({id,kind:"point",...xy(c)});
   else if(g.type==="MultiPoint")for(const q of list(c,1))shapes.push({id,kind:"point",...xy(q)});
   else if(g.type==="LineString")shapes.push({id,kind:"path",d:line(c),closed:false});
   else if(g.type==="MultiLineString")shapes.push({id,kind:"path",d:list(c,1).map(line).join(""),closed:false});
   else if(g.type==="Polygon")shapes.push({id,kind:"path",d:poly(c),closed:true});
   else if(g.type==="MultiPolygon")shapes.push({id,kind:"path",d:list(c,1).map(poly).join(""),closed:true});
   else skipped++;
  }
 }catch(e){return {ok:false,reason:e===LIMIT?"limit":"invalid"}}
 return {ok:true,shapes,skipped};
}

/** Re-check before each render: current layer record still authorizes render/feature_read and pins the same revision. */
export function gisReferenceState(ref:SpatialReference,layer:GisLayerRecord|undefined,scope:ProjectScope):{ok:true}|{ok:false;reason:ReferenceRejection}{
 const current=layer?gisLayerReference(scope,layer):null;
 if(current&&!current.ok){const base=checkReference(ref,scope,"render");return base.ok?current:base}
 return checkReference(ref,scope,"render",current?.ok?current.reference:null);
}
