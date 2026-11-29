import type {ImportInspectionResponse,ImportConfirmInput,TransferJob} from "@openvietgis/client-sdk";
type Obj=Record<string,unknown>;
const obj=(v:unknown):Obj|null=>v!==null&&typeof v==="object"&&!Array.isArray(v)?v as Obj:null;
const hex=(v:unknown):v is string=>typeof v==="string"&&/^[0-9a-f]{64}$/.test(v);
const uuid=(v:unknown):v is string=>typeof v==="string"&&/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/.test(v);
export type EtlReview={geojson:string;count:number;fields:{field_id:string;type:string;nullable:boolean}[]};
export function parseEtlReview(value:unknown):EtlReview|null{
 const r=obj(value),g=obj(r?.export_geojson);
 if(!r||r.schema!=="openvietgis.etl.review.v1"||r.effect!=="preview_only"||r.schema_roundtrip_verified!==true||r.target_crs!==4326||
 !g||g.type!=="FeatureCollection"||!Array.isArray(g.features)||g.features.length!==r.row_count||g.features.length<1||g.features.length>100||
 !Array.isArray(r.field_schema)||r.field_schema.length<1||r.field_schema.length>32)return null;
 const fields=r.field_schema;
 if(!fields.every(f=>f&&typeof f.field_id==="string"&&/^[A-Za-z][A-Za-z0-9_]{0,63}$/.test(f.field_id)&&
 ["text","integer","decimal","timestamp","boolean"].includes(f.type)&&typeof f.nullable==="boolean")||
 new Set(fields.map(f=>f.field_id)).size!==fields.length)return null;
 const ids=new Set<string>();
 for(const f of g.features){
  const p=f?.geometry?.coordinates;
  if(f?.type!=="Feature"||typeof f.id!=="string"||!/^[A-Za-z0-9_-]{1,64}$/.test(f.id)||ids.has(f.id)||
   f.geometry?.type!=="Point"||!Array.isArray(p)||p.length!==2||!p.every(x=>typeof x==="number"&&Number.isFinite(x))||Math.abs(p[0])>180||Math.abs(p[1])>85.05112878||
   !obj(f.properties)||Object.keys(f.properties).length!==fields.length||!fields.every(k=>Object.hasOwn(f.properties,k.field_id)))return null;
  ids.add(f.id);
 }
 const geojson=JSON.stringify(g);
 if(new TextEncoder().encode(geojson).length>256*1024)return null;
 return {geojson,count:g.features.length,fields:fields.map(f=>({field_id:f.field_id,type:f.type,nullable:f.nullable}))};
}
export function etlImportIntent(review:EtlReview,r:ImportInspectionResponse,org:string,project:string,name:string,operationId:string,sha256:string):ImportConfirmInput|null{
 const i=r.inspection,a=r.asset;
 if(!uuid(operationId)||!uuid(a.id)||a.organization_id!==org||a.project_id!==project||a.sha256!==sha256||i.asset_sha256!==sha256||
 !hex(sha256)||!hex(i.inspection_fingerprint)||!i.confirmable||i.sample_only||i.detected_format!=="geojson"||i.feature_count!==review.count||
 i.geometry_family!=="Point"||i.dimensions!=="XY"||i.resolved_source_crs!==4326||i.target_crs!==4326||!i.selected_member||
 i.requires_crs_resolution||i.requires_encoding_resolution||i.requires_member_selection||i.findings.some(f=>f.severity==="error")||
 i.conversions.some(c=>c.requires_approval)||i.fields.length!==review.fields.length||
 !review.fields.every(f=>i.fields.some(k=>k.field_id===f.field_id&&k.source_name===f.field_id&&k.type===f.type&&k.nullable===f.nullable))||
 !name.trim()||name.trim().length>120)return null;
 return {operation_id:operationId,source_asset_id:a.id,selected_member:i.selected_member,source_name:name.trim(),layer_name:name.trim(),
 declared_source_crs:4326,target_crs:4326,declared_encoding:i.resolved_encoding,approved_conversions:[],inspection_fingerprint:i.inspection_fingerprint};
}
export function validEtlJob(j:TransferJob,org:string,project:string,body:ImportConfirmInput){
 return j.organization_id===org&&j.project_id===project&&j.kind==="import"&&j.operation_id===body.operation_id&&j.source_asset_id===body.source_asset_id&&uuid(j.id);
}

/** Server is authoritative for time, attempts and authorization. */
export function canDispatchImport(job:TransferJob,now=Date.now()):boolean{
 if(job.kind!=="import"||!Number.isInteger(job.attempt_count)||job.attempt_count<0||job.attempt_count>=5)return false;
 if(job.status==="queued")return job.attempt_count===0&&typeof job.scheduled_at==="string"&&Date.parse(job.scheduled_at)<=now;
 if(job.status==="recoverable_failed")return job.attempt_count>=1;
 return job.status==="active"&&job.attempt_count>=1&&Date.parse(job.updated_at)<=now-900000;
}

export function validQueueJob(job:TransferJob,org:string,project:string,id?:string):boolean{
 return !!job&&uuid(job.id)&&uuid(job.operation_id)&&job.organization_id===org&&job.project_id===project&&
 (id===undefined||job.id===id)&&(job.kind==="import"||job.kind==="export")&&Number.isInteger(job.attempt_count)&&job.attempt_count>=0&&
 ["accepted","queued","active","awaiting_confirmation","cancel_requested","recoverable_failed","succeeded","failed","denied","cancelled"].includes(job.status)&&
 Number.isFinite(Date.parse(job.updated_at))&&(job.scheduled_at==null||Number.isFinite(Date.parse(job.scheduled_at)));
}
