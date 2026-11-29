import React,{useRef,useState} from "react";
import {confirmImport,getTransferJob,loadCsrfToken,uploadImportAsset,type ApiClient,type ImportConfirmInput,type TransferJob} from "@openvietgis/client-sdk";
import {etlImportIntent,validEtlJob,type EtlReview} from "./plugin-etl-import";
/** Trusted human import workflow. No plugin mutation authority or scheduler. */
export function PluginEtlImport({client,org,project,review,authorize,disabled}:{client:ApiClient;org:string;project:string;review:EtlReview;authorize:()=>Promise<boolean>;disabled:boolean}){
 const [name,setName]=useState("ETL mapped points"),[body,setBody]=useState<ImportConfirmInput|null>(null),[job,setJob]=useState<TransferJob|null>(null);
 const [busy,setBusy]=useState(false),[error,setError]=useState("");
 const flight=useRef(false);
 const action=async(f:()=>Promise<void>)=>{
  if(disabled||flight.current)return;
  flight.current=true;setBusy(true);setError("");
  try{if(!await authorize())throw Error("Quyền hoặc phiên bản plugin đã thay đổi.");await loadCsrfToken(client);await f();}
  catch(e){setError(e instanceof Error?e.message:"Không thể xác nhận. Kiểm tra danh sách Jobs của Core.")}
  finally{flight.current=false;setBusy(false)}
 };
 const inspect=()=>action(async()=>{
  const bytes=new TextEncoder().encode(review.geojson);
  const digest=Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256",bytes))).map(x=>x.toString(16).padStart(2,"0")).join("");
  const response=await uploadImportAsset(client,org,project,new Blob([bytes],{type:"application/geo+json"}),"etl-points.geojson");
  const intent=etlImportIntent(review,response,org,project,name,crypto.randomUUID(),digest);
  if(!intent)throw Error("Core inspection không khớp schema, giá trị CRS hoặc yêu cầu chuyển đổi; chưa tạo lớp.");
  setBody(intent);
 });
 const run=()=>action(async()=>{
  if(!body||job)return;
  const result=await confirmImport(client,org,project,body);
  if(!validEtlJob(result,org,project,body))throw Error("Biên nhận không khớp. Kiểm tra Jobs; thử lại cùng operation ID.");
  setJob(result);
 });
 const refresh=()=>action(async()=>{
  if(!job||!body)return;
  const result=await getTransferJob(client,org,project,job.id);
  if(!validEtlJob(result,org,project,body))throw Error("Biên nhận không khớp.");
  setJob(result);
 });
 return <div className="partner-form"><strong>ETL · nhập lớp điểm qua Core</strong>
 <p>{review.count} đối tượng · {review.fields.length} trường · EPSG:4326. Không ghi đè nguồn. Lịch chạy tự động chưa hỗ trợ.</p>
 <label>Tên lớp<input value={name} disabled={disabled||busy||!!body} maxLength={120} onChange={e=>setName(e.target.value)}/></label>
 {!body&&<button disabled={disabled||busy||!name.trim()} onClick={()=>void inspect()}>Tải tệp lên và kiểm tra Core</button>}
 {body&&!job&&<><p>Schema đã đối chiếu. Xác nhận tạo lớp mới. Nếu lỗi mạng, thử lại cùng yêu cầu.</p><button disabled={disabled||busy} onClick={()=>void run()}>Xác nhận import / Thử lại cùng operation ID</button><small>Operation: {body.operation_id}</small></>}
 {job&&<><p>Job {job.id} · {job.status} · lần thử {job.attempt_count}</p><button disabled={disabled||busy} onClick={()=>void refresh()}>Kiểm tra trạng thái</button><p>Dùng Jobs của Core để khôi phục hoặc hủy tác vụ theo quyền hiện tại.</p></>}
 {error&&<p role="alert">{error}</p>}</div>;
}
