import {dispatchPlan,dispatchConfirmedBatch,type DispatchPin,type DispatchOutcome} from "./transfer-dispatch";
import React,{useEffect,useRef,useState} from "react";
import {listTransferJobs,getTransferJob,retryTransferJob,retryPinnedTransferJob,cancelTransferJob,loadCsrfToken,type ApiClient,type TransferJob} from "@openvietgis/client-sdk";
import {canDispatchImport,validQueueJob} from "../plugins/plugin-etl-import";
const LIMIT=100;
export function TransferQueue({client,org,project,onPublished}:{client:ApiClient;org:string;project:string;onPublished:()=>void}){
 const [jobs,setJobs]=useState<TransferJob[]>([]),[mode,setMode]=useState<"all"|"pending_imports"|"dispatchable_imports">("dispatchable_imports"),[busy,setBusy]=useState(false),[error,setError]=useState(""),[selected,setSelected]=useState<{id:string;kind:"run"|"cancel"}|null>(null),[revision,setRevision]=useState(0);
 const [batch,setBatch]=useState<DispatchPin[]|null>(null),[outcomes,setOutcomes]=useState<DispatchOutcome[]>([]);
 const mounted=useRef(false),flight=useRef(false),scope=useRef({client,org,project});scope.current={client,org,project};
 useEffect(()=>{mounted.current=true;return()=>{mounted.current=false}},[]);
 useEffect(()=>{
  let live=true;setJobs([]);setSelected(null);setBatch(null);setError("");setBusy(true);
  listTransferJobs(client,org,project,LIMIT,mode).then(r=>{
   if(!live)return;
   if(r.items.length>LIMIT||!r.items.every(j=>validQueueJob(j,org,project)))throw Error("Job scope mismatch");
   setJobs(r.items);
  }).catch(()=>{if(live)setError("Không tải được hàng đợi Core.")}).finally(()=>{if(live)setBusy(false)});
  return()=>{live=false};
 },[client,org,project,mode,revision]);
 const prepareBatch=()=>{
  try{const plan=dispatchPlan(jobs,org,project);if(plan.length){setSelected(null);setOutcomes([]);setBatch(plan)}}catch{setError("Danh sách job không hợp lệ; tải lại trạng thái.")}
 };
 const runBatch=async()=>{
  if(!batch||busy||flight.current)return;
  const pins=batch;flight.current=true;setBusy(true);setError("");setOutcomes([]);
  const alive=()=>mounted.current&&scope.current.client===client&&scope.current.org===org&&scope.current.project===project;
  let published=false;
  try{
   await dispatchConfirmedBatch(pins,org,project,{alive,now:Date.now,
    read:id=>getTransferJob(client,org,project,id),
    dispatch:async (id,pin)=>{await loadCsrfToken(client);if(!alive())throw Error("Phạm vi đã thay đổi.");return retryPinnedTransferJob(client,org,project,id,pin)},
    onOutcome:o=>{setOutcomes(prev=>[...prev,o]);if(o.jobStatus==="succeeded")published=true}
   });
  }catch(e){if(alive())setError("Đã dừng lô; kiểm tra lịch sử trước khi xác nhận lại. "+(e instanceof Error?e.message:""))}
  finally{flight.current=false;if(alive()){setBatch(null);setBusy(false);setRevision(v=>v+1);if(published)onPublished()}}
 };
 const confirm=async()=>{
  const choice=selected;if(!choice||busy||flight.current)return;
  flight.current=true;setBusy(true);setError("");
  try{
   // Read the exact current record, not a stale UI snapshot.
   const current=await getTransferJob(client,org,project,choice.id);
   if(!mounted.current)return;
   if(!validQueueJob(current,org,project,choice.id)||current.kind!=="import"||
      (choice.kind==="run"?!canDispatchImport(current):!["queued","active","recoverable_failed"].includes(current.status)))
    throw Error("Job đã thay đổi hoặc chưa đủ điều kiện.");
   await loadCsrfToken(client);if(!mounted.current)return;
   const result=await (choice.kind==="run"?retryTransferJob:cancelTransferJob)(client,org,project,current.id);
   if(!validQueueJob(result,org,project,current.id)||result.operation_id!==current.operation_id||result.source_asset_id!==current.source_asset_id)
    throw Error("Biên nhận không khớp; kiểm tra lịch sử trước khi thử lại.");
   if(mounted.current){if(result.status==="succeeded")onPublished();setSelected(null);setRevision(v=>v+1);}
  }catch(e){if(mounted.current)setError(e instanceof Error?e.message:"Không xác nhận được kết quả; kiểm tra lại Job.")}
  finally{flight.current=false;if(mounted.current)setBusy(false)}
 };
 return <section aria-label="Hàng đợi chuyển dữ liệu">
  <h3>Hàng đợi & khôi phục import</h3>
  <p>Lịch lưu trên máy chủ. Chạy đến hạn hoặc khôi phục bằng quyền Core hiện tại, không tự chạy nền.</p>
  <label>Hiển thị<select disabled={busy} value={mode} onChange={e=>setMode(e.target.value==="all"?"all":e.target.value==="pending_imports"?"pending_imports":"dispatchable_imports")}><option value="dispatchable_imports">Đến hạn / cần khôi phục</option><option value="pending_imports">Import chưa kết thúc</option><option value="all">Lịch sử gần đây</option></select></label>
  <button disabled={busy} onClick={()=>setRevision(v=>v+1)}>Tải lại trạng thái</button>
  {mode==="dispatchable_imports"&&<button disabled={busy||!jobs.some(j=>canDispatchImport(j))} onClick={prepareBatch}>Chuẩn bị chạy lô (tối đa 10)</button>}
  {batch&&<div role="group" aria-label="Xác nhận lô import"><p>Xác nhận chạy {batch.length} job đã chọn, tuần tự, mỗi job có thể tạo lớp mới. Job thay đổi sẽ bỏ qua; dừng khi có lỗi hoặc kết quả chưa xác định. Không tự chạy lại.</p><ol>{batch.map(p=><li key={p.id}>{p.id} · {p.status} · lần thử {p.attempt+1}</li>)}</ol><button disabled={busy} onClick={()=>void runBatch()}>Xác nhận chạy lô</button><button disabled={busy} onClick={()=>setBatch(null)}>Bỏ qua</button></div>}
  {outcomes.length>0&&<div aria-live="polite"><p>Kết quả lô:</p><ul>{outcomes.map(o=><li key={o.id}>{o.id} · {o.status==="changed"?"Đã thay đổi, bỏ qua":o.status==="uncertain"?"Chưa xác nhận kết quả":o.jobStatus}</li>)}</ul></div>}
  {error&&<p role="alert">{error}</p>}{busy&&<p role="status">Đang xử lý…</p>}
  {jobs.length===LIMIT&&<p>Đang hiển thị tối đa {LIMIT} job; danh sách có thể còn job khác.</p>}
  <div className="cat-scroll"><table className="cat-table"><thead><tr><th>Job / người tạo</th><th>Trạng thái</th><th>Lịch / lần thử</th><th>Thao tác</th></tr></thead><tbody>
  {jobs.map(j=><tr key={j.id}><td><code>{j.id}</code><br/>{j.actor_display_snapshot}</td><td>{j.kind} · {j.status}{j.error_code&&<p>{j.error_code}</p>}</td><td>{j.scheduled_at?new Date(j.scheduled_at).toLocaleString():"—"}<br/>{j.attempt_count}/5</td><td>
   {canDispatchImport(j)&&<button disabled={busy} onClick={()=>{setBatch(null);setSelected({id:j.id,kind:"run"})}}>Chạy / khôi phục</button>}
   {j.kind==="import"&&["queued","active","recoverable_failed"].includes(j.status)&&<button disabled={busy} onClick={()=>{setBatch(null);setSelected({id:j.id,kind:"cancel"})}}>Hủy</button>}
  </td></tr>)}
  {!busy&&!jobs.length&&<tr><td colSpan={4}>Không có job trong danh sách này.</td></tr>}
  </tbody></table></div>
  {selected&&<div role="group" aria-label="Xác nhận thao tác job"><p>{selected.kind==="run"?"Xác nhận thực thi import đã lưu, có thể tạo lớp mới.":"Xác nhận hủy import chưa xuất bản."} Job: {selected.id}</p><button disabled={busy} onClick={()=>void confirm()}>Xác nhận</button><button disabled={busy} onClick={()=>setSelected(null)}>Bỏ qua</button></div>}
 </section>
}
