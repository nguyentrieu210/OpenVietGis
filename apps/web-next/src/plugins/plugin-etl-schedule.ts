import type {ImportConfirmInput,TransferJob} from "@openvietgis/client-sdk";
import {validEtlJob} from "./plugin-etl-import";
const DAY=86400000;
const uuid=(v:string)=>/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/.test(v)&&v!=="00000000-0000-0000-0000-000000000000";
/** Freeze a finite set of reviewed snapshot imports; never execute them here.
 * Fixed UTC intervals, not local calendar recurrence (DST may shift wall time).
 * IDs are allocated once, then the same immutable intents are retried.
 */
export function planDeferredImports(base:ImportConfirmInput,first:number,everyDays:number,count:number,now:number,nextId:()=>string):ImportConfirmInput[]{
 if(!Number.isFinite(now)||!Number.isFinite(first)||first<=now||!Number.isInteger(count)||count<2||count>10||
 !Number.isInteger(everyDays)||everyDays<1||everyDays>29||first+(count-1)*everyDays*DAY>now+30*DAY)throw Error("Lịch lặp cần 2–10 lần, trong 30 ngày tới.");
 const ids=new Set<string>();
 return Array.from({length:count},(_,i)=>{
  const operation_id=nextId(),scheduled_at=new Date(first+i*everyDays*DAY).toISOString();
  if(!uuid(operation_id)||ids.has(operation_id)||operation_id===base.operation_id)throw Error("Operation ID không hợp lệ.");
  ids.add(operation_id);
  const suffix=" · "+scheduled_at.slice(0,16).replace("T"," ")+" UTC";
  const name=(value:string)=>Array.from(value.trim()).slice(0,120-Array.from(suffix).length).join("")+suffix;
  return {...base,approved_conversions:[...base.approved_conversions],operation_id,scheduled_at,source_name:name(base.source_name),layer_name:name(base.layer_name)};
 });
}
/** Validate a returned scheduled receipt before recording progress. */
export function validScheduledReceipt(job:TransferJob,org:string,project:string,intent:ImportConfirmInput):boolean{
 return validEtlJob(job,org,project,intent)&&typeof intent.scheduled_at==="string"&&
 typeof job.scheduled_at==="string"&&Date.parse(job.scheduled_at)===Date.parse(intent.scheduled_at)&&
 ["queued","active","recoverable_failed","succeeded","failed","cancelled","denied","cancel_requested"].includes(job.status);
}
/** Explicit interactive submission, retaining verified successes across a partial
 * failure. A failed request may have committed: never replace its operation ID.
 */
export async function submitDeferredImports(plan:readonly ImportConfirmInput[],known:ReadonlyMap<string,TransferJob>,org:string,project:string,authorize:()=>Promise<boolean>,send:(body:ImportConfirmInput)=>Promise<TransferJob>,onReceipt:(job:TransferJob)=>void){
 for(const body of plan){
  const prior=known.get(body.operation_id);
  if(prior){if(!validScheduledReceipt(prior,org,project,body))throw Error("Biên nhận lịch không khớp.");continue;}
  if(!await authorize())throw Error("Quyền thực thi hoặc phiên bản plugin đã thay đổi.");
  const job=await send(body);
  if(!validScheduledReceipt(job,org,project,body))throw Error("Biên nhận lịch không khớp; giữ nguyên operation ID.");
  onReceipt(job);
 }
}
