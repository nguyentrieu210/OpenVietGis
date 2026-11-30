import {expect,it} from "vitest";
import type {ImportConfirmInput,TransferJob} from "@openvietgis/client-sdk";
import {planDeferredImports,submitDeferredImports,validScheduledReceipt} from "./plugin-etl-schedule";
const id=(n:number)=>"10000000-0000-0000-0000-"+String(n).padStart(12,"0");
const org=id(1),project=id(2),now=Date.parse("2026-11-29T00:00:00Z");
const base={operation_id:id(3),source_asset_id:id(4),source_name:"ETL",layer_name:"ETL",approved_conversions:[],inspection_fingerprint:"a".repeat(64),selected_member:"default",target_crs:4326} as ImportConfirmInput;
const fixture=()=>{let n=10;return planDeferredImports(base,now+86400000,2,3,now,()=>id(n++));};
const receipt=(p:ImportConfirmInput)=>({id:p.operation_id,operation_id:p.operation_id,organization_id:org,project_id:project,source_asset_id:p.source_asset_id,scheduled_at:p.scheduled_at,status:"queued",kind:"import",attempt_count:0} as TransferJob);
it("freezes bounded UTC occurrences and distinct snapshot names",()=>{
 const plan=fixture();expect(plan.map(p=>p.scheduled_at)).toEqual(["2026-11-30T00:00:00.000Z","2026-12-02T00:00:00.000Z","2026-12-04T00:00:00.000Z"]);
 expect(new Set(plan.map(p=>p.operation_id)).size).toBe(3);expect(new Set(plan.map(p=>p.layer_name)).size).toBe(3);
 for(const [first,days,count] of [[now,1,2],[now+1,29,3],[now+1,0,2],[now+1,1,11]])expect(()=>planDeferredImports(base,first,days,count,now,()=>id(20))).toThrow();
 expect(()=>planDeferredImports(base,now+1,1,2,now,()=>id(20))).toThrow();
});
it("preserves the same intent after a partial failure, skips verified receipts, rechecks authorization",async()=>{
 const plan=fixture(),known=new Map<string,TransferJob>(),calls:string[]=[];
 const send=async(p:ImportConfirmInput)=>{calls.push(p.operation_id);if(calls.length===2)throw Error("ambiguous network failure");return receipt(p)};
 const save=(j:TransferJob)=>known.set(j.operation_id,j);
 await expect(submitDeferredImports(plan,known,org,project,async()=>true,send,save)).rejects.toThrow();
 expect(known.size).toBe(1);
 await submitDeferredImports(plan,known,org,project,async()=>true,send,save);
 expect(calls).toEqual([plan[0].operation_id,plan[1].operation_id,plan[1].operation_id,plan[2].operation_id]);expect(known.size).toBe(3);
 await expect(submitDeferredImports(plan,new Map(),org,project,async()=>false,send,save)).rejects.toThrow();
 expect(validScheduledReceipt({...receipt(plan[0]),scheduled_at:plan[1].scheduled_at},org,project,plan[0])).toBe(false);
 expect(validScheduledReceipt({...receipt(plan[0]),project_id:org},org,project,plan[0])).toBe(false);
});

it("stops a batch at revoked authorization without submitting subsequent occurrences",async()=>{
 const plan=fixture(),calls:string[]=[],known=new Map<string,TransferJob>();
 await expect(submitDeferredImports(plan,known,org,project,async()=>calls.length===0,async p=>{calls.push(p.operation_id);return receipt(p)},j=>known.set(j.operation_id,j))).rejects.toThrow();
 expect(calls).toEqual([plan[0].operation_id]);expect(known.size).toBe(1);
});
