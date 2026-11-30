type Obj=Record<string,unknown>;
const obj=(v:unknown):Obj|null=>v!==null&&typeof v==="object"&&!Array.isArray(v)?v as Obj:null;
export type SketchReview={actionId:string;raw:string;canUndo:boolean;canRedo:boolean;pointCount:number;length:number;exportGeojson:string|null};
export function sketchReview(value:unknown,raw:string,actionId:string):SketchReview|null{
 const r=obj(value);
 let request:Obj|null;
 try{request=obj(JSON.parse(raw))}catch{return null}
 if(!r||r.schema!=="openvietgis.precision.sketch.v1"||r.effect!=="preview_only"||request?.operation!=="precision_sketch"||r.crs!==request.crs||
 !Array.isArray(request.steps)||request.steps.length>128||!Array.isArray(r.points)||r.points.length<1||r.points.length>129||
 !r.points.every(p=>Array.isArray(p)&&p.length===2&&p.every(v=>typeof v==="number"&&Number.isFinite(v)))||
 typeof r.can_undo!=="boolean"||r.can_undo!==(r.points.length>1)||typeof r.can_redo!=="boolean"||
 typeof r.length_map_units!=="number"||!Number.isFinite(r.length_map_units)||r.length_map_units<0)return null;
 const geo=obj(r.export_geojson);
 const exportGeojson=geo?.type==="FeatureCollection"&&r.crs===3857&&Array.isArray(geo.features)&&geo.features.length===1?JSON.stringify(geo,null,2):null;
 return {actionId,raw,canUndo:r.can_undo,canRedo:r.can_redo,pointCount:r.points.length,length:r.length_map_units,exportGeojson};
}
/** Extend the exact successfully previewed request, never an edited/stale draft. */
export function sketchHistoryRequest(review:SketchReview,current:string,kind:"undo"|"redo"):string|null{
 if(current!==review.raw||!(kind==="undo"?review.canUndo:review.canRedo))return null;
 const r=JSON.parse(review.raw);
 if(!Array.isArray(r.steps)||r.steps.length>=128)return null;
 const next=JSON.stringify({...r,steps:[...r.steps,{kind}]});
 return next.length<=4096?next:null;
}
