import type {EditBody} from "../../../frontend/src/platform/edit-transaction";
import type {PluginV2Runtime} from "@openvietgis/client-sdk";
type Obj=Record<string,unknown>;
const record=(v:unknown):Obj|null=>v!==null&&typeof v==="object"&&!Array.isArray(v)?v as Obj:null;
const pin=(v:unknown):v is string=>typeof v==="string"&&/^[0-9a-f]{64}$/.test(v);
const uuid=(v:unknown):v is string=>typeof v==="string"&&/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/.test(v)&&v!=="00000000-0000-0000-0000-000000000000";
const fid=(v:unknown):v is string=>typeof v==="string"&&/^[A-Za-z0-9_-]{1,128}$/.test(v);
export function repairRuntimeIdentity(r:PluginV2Runtime){
 return [r.manifest_id,r.release_digest,r.activation_revision,r.lock_digest,r.grant_revision,r.catalog_epoch].join(":");
}
export type RepairDraft={sourceId:string;layerId:string;featureId:string;receiptId:string;runtimeIdentity:string;body:EditBody};
/** Structural preflight only. Core validates geometry, ACL and both revisions on commit. */
export function repairDraft(output:unknown,raw:string,receiptId:string,operationId:string,runtime:PluginV2Runtime):RepairDraft|null{
 const r=record(output);
 if(!r||r.schema!=="openvietgis.repair.review.v1"||r.apply_eligible!==true||r.effect!=="preview_only"||
 r.original_invalid!==true||r.restore_invalid_original_supported!==false||r.crs!==4326||!runtime.granted||
 !uuid(r.source_id)||!uuid(r.layer_id)||!fid(r.feature_id)||!pin(r.content_revision)||!pin(r.schema_revision)||!uuid(receiptId)||!uuid(operationId))return null;
 let input:Obj|null;
 try{input=record(JSON.parse(raw))}catch{return null}
 const p=record(input?.primary);
 if(input?.operation!=="repair_feature"||!p||p.layer_id!==r.layer_id||p.content_revision!==r.content_revision||p.schema_revision!==r.schema_revision||
 !Array.isArray(p.feature_ids)||p.feature_ids.length!==1||p.feature_ids[0]!==r.feature_id)return null;
 const result=record(r.result),g=record(result?.repaired);
 if(!result||result.valid!==true||result.empty!==false||result.type!=="POLYGON"||!g||g.type!=="Polygon"||
 Object.keys(g).length!==2||!Array.isArray(g.coordinates)||g.coordinates.length===0)return null;
 let positions=0;
 for(const ring of g.coordinates){
  if(!Array.isArray(ring)||ring.length<4)return null;
  for(const point of ring){
   if(!Array.isArray(point)||point.length!==2||typeof point[0]!=="number"||typeof point[1]!=="number"||
      !Number.isFinite(point[0])||!Number.isFinite(point[1])||Math.abs(point[0])>180||Math.abs(point[1])>85.05112878||++positions>4096)return null;
  }
  if(ring[0][0]!==ring[ring.length-1][0]||ring[0][1]!==ring[ring.length-1][1])return null;
  for(let i=1;i<ring.length;i++)if(Math.abs(ring[i][0]-ring[i-1][0])>180)return null;
 }
 return {sourceId:r.source_id,layerId:r.layer_id,featureId:r.feature_id,receiptId,runtimeIdentity:repairRuntimeIdentity(runtime),
 body:{base_content_revision:r.content_revision,base_schema_revision:r.schema_revision,operation_id:operationId,
 summary:"Geometry Repair · preview receipt "+receiptId,operations:[{op_type:"update",feature_id:r.feature_id,geometry:JSON.parse(JSON.stringify(g))}]}};
}
