import type {TransferJob,RetryTransferPin} from "@openvietgis/client-sdk";
import {canDispatchImport,validQueueJob} from "../plugins/plugin-etl-import";
export const MAX_DISPATCH_BATCH=10;
export type DispatchPin={id:string;operationId:string;assetId:string;fingerprint:string;attempt:number;status:string;updatedAt:string;scheduledAt:string|null};
export type DispatchOutcome={id:string;status:"completed"|"changed"|"uncertain";jobStatus?:string};
export function dispatchPlan(jobs:readonly TransferJob[],org:string,project:string,now=Date.now()):DispatchPin[]{
 const seen=new Set<string>(),pins:DispatchPin[]=[];
 for(const j of jobs){
  if(!validQueueJob(j,org,project)||seen.has(j.id))throw Error("Danh sách job không hợp lệ.");
  seen.add(j.id);
  if(!canDispatchImport(j,now)||!j.source_asset_id)continue;
  if(!/^[a-f0-9]{64}$/.test(j.request_fingerprint))throw Error("Thiếu fingerprint của job.");
  if(pins.length<MAX_DISPATCH_BATCH)pins.push({id:j.id,operationId:j.operation_id,assetId:j.source_asset_id,fingerprint:j.request_fingerprint,
   attempt:j.attempt_count,status:j.status,updatedAt:j.updated_at,scheduledAt:j.scheduled_at??null});
 }
 return pins;
}
function samePin(j:TransferJob,p:DispatchPin,org:string,project:string,now:number){
 return validQueueJob(j,org,project,p.id)&&j.operation_id===p.operationId&&j.source_asset_id===p.assetId&&
 j.request_fingerprint===p.fingerprint&&j.attempt_count===p.attempt&&j.status===p.status&&j.updated_at===p.updatedAt&&(j.scheduled_at??null)===p.scheduledAt&&canDispatchImport(j,now);
}
/** A finite, user-confirmed foreground batch. Never automatically retries an
 * ambiguous mutation; stop and require fresh discovery. Server owns all ACL,
 * attempt claims, and publication. A changed candidate is skipped. */
export async function dispatchConfirmedBatch(pins:readonly DispatchPin[],org:string,project:string,io:{
 alive:()=>boolean;now:()=>number;read:(id:string)=>Promise<TransferJob>;
 dispatch:(id:string,pin:RetryTransferPin)=>Promise<TransferJob>;onOutcome:(outcome:DispatchOutcome)=>void;
}):Promise<void>{
 if(pins.length<1||pins.length>MAX_DISPATCH_BATCH||new Set(pins.map(p=>p.id)).size!==pins.length)throw Error("Danh sách xác nhận không hợp lệ.");
 for(const p of pins){
  if(!io.alive())return;
  const current=await io.read(p.id);
  if(!io.alive())return;
  if(!validQueueJob(current,org,project,p.id)||current.operation_id!==p.operationId||current.source_asset_id!==p.assetId)
   throw Error("Job không khớp phạm vi hoặc định danh.");
  if(!samePin(current,p,org,project,io.now())){io.onOutcome({id:p.id,status:"changed"});continue;}
  try{
   const result=await io.dispatch(p.id,{operation_id:p.operationId,source_asset_id:p.assetId,request_fingerprint:p.fingerprint,attempt_count:p.attempt,status:p.status,updated_at:p.updatedAt,scheduled_at:p.scheduledAt});
   if(!validQueueJob(result,org,project,p.id)||result.kind!=="import"||
      result.operation_id!==p.operationId||result.source_asset_id!==p.assetId||
      result.request_fingerprint!==p.fingerprint||result.attempt_count!==p.attempt+1||(result.scheduled_at??null)!==p.scheduledAt||
      !["active","succeeded","recoverable_failed","failed","cancelled","denied","cancel_requested"].includes(result.status))
     throw Error("Biên nhận không khớp.");
   if(io.alive())io.onOutcome({id:p.id,status:"completed",jobStatus:result.status});
   if(result.status!=="succeeded")return;
  }catch(e){
   if(io.alive())io.onOutcome({id:p.id,status:"uncertain"});
   throw e;
  }
 }
}
