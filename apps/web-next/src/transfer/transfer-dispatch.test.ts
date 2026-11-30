import {it,expect} from "vitest";
import type {TransferJob} from "@openvietgis/client-sdk";
import {dispatchPlan,dispatchConfirmedBatch,type DispatchOutcome} from "./transfer-dispatch";
const id=(n:number)=>"10000000-0000-0000-0000-"+String(n).padStart(12,"0"),org=id(1),project=id(2);
const now=Date.parse("2026-11-29T00:00:00Z");
const job=(n:number)=>({id:id(n),organization_id:org,project_id:project,kind:"import",operation_id:id(n+100),source_asset_id:id(3),request_fingerprint:"a".repeat(64),status:"queued",attempt_count:0,scheduled_at:"2026-11-28T00:00:00Z",updated_at:"2026-11-27T00:00:00Z"} as TransferJob);
const completed=(j:TransferJob)=>({...j,status:"succeeded",attempt_count:j.attempt_count+1} as TransferJob);
it("caps candidates and rejects foreign and duplicate records",()=>{
 const jobs=Array.from({length:12},(_,i)=>job(i+10));
 expect(dispatchPlan(jobs,org,project,now)).toHaveLength(10);
 expect(()=>dispatchPlan([...jobs,jobs[0]],org,project,now)).toThrow();
 expect(()=>dispatchPlan([{...jobs[0],project_id:org}],org,project,now)).toThrow();
 expect(dispatchPlan([{...jobs[0],scheduled_at:"2026-12-01T00:00:00Z"}],org,project,now)).toEqual([]);
});
it("skips a changed job, stops on ambiguous response, never retries automatically",async()=>{
 const jobs=[job(10),job(11),job(12),job(13)],pins=dispatchPlan(jobs,org,project,now),calls:string[]=[],outcomes:DispatchOutcome[]=[];
 await expect(dispatchConfirmedBatch(pins,org,project,{
  alive:()=>true,now:()=>now,read:async key=>key===jobs[0].id?completed(jobs[0]):jobs.find(j=>j.id===key)!,
  dispatch:async key=>{calls.push(key);if(key===jobs[2].id)throw Error("network");return completed(jobs[1])},onOutcome:o=>outcomes.push(o)
 })).rejects.toThrow();
 expect(calls).toEqual([jobs[1].id,jobs[2].id]);expect(outcomes.map(o=>o.status)).toEqual(["changed","completed","uncertain"]);
});
it("stops when scope disappears, rejects foreign read and mismatched attempt receipts",async()=>{
 const j=job(10),p=dispatchPlan([j],org,project,now);let calls=0;
 const io={alive:()=>true,now:()=>now,read:async()=>j,dispatch:async()=>{calls++;return completed(j)},onOutcome:()=>{}};
 await dispatchConfirmedBatch(p,org,project,{...io,alive:()=>false});expect(calls).toBe(0);
 await expect(dispatchConfirmedBatch(p,org,project,{...io,read:async()=>({...j,organization_id:project})})).rejects.toThrow();expect(calls).toBe(0);
 await expect(dispatchConfirmedBatch(p,org,project,{...io,dispatch:async()=>({...completed(j),attempt_count:3})})).rejects.toThrow();
});

it("passes original reviewed pin to server instead of an unguarded retry",async()=>{
 const j=job(10),pins=dispatchPlan([j],org,project,now);
 await dispatchConfirmedBatch(pins,org,project,{alive:()=>true,now:()=>now,read:async()=>j,dispatch:async(id,pin)=>{
  expect(id).toBe(j.id);expect(pin).toEqual({operation_id:j.operation_id,source_asset_id:j.source_asset_id,request_fingerprint:j.request_fingerprint,attempt_count:0,status:"queued",updated_at:j.updated_at,scheduled_at:j.scheduled_at});
  return completed(j);
 },onOutcome:()=>{}});
});
