import {planDeferredImports,submitDeferredImports} from "./plugin-etl-schedule";
import React,{useEffect,useRef,useState} from "react";
import {confirmImport,getTransferJob,retryTransferJob,cancelTransferJob,loadCsrfToken,uploadImportAsset,type ApiClient,type ImportConfirmInput,type TransferJob} from "@openvietgis/client-sdk";
import {etlImportIntent,validEtlJob,canDispatchImport,type EtlReview} from "./plugin-etl-import";
/** Trusted human import workflow. No plugin mutation authority or unattended execution. */
export function PluginEtlImport({client,org,project,review,authorize,disabled}:{client:ApiClient;org:string;project:string;review:EtlReview;authorize:()=>Promise<boolean>;disabled:boolean}){
 const [name,setName]=useState(review.kind==="network_route"?"Tuyến đường kết quả":review.kind==="precision_sketch"?"Bản vẽ chính xác":"ETL mapped points"),[body,setBody]=useState<ImportConfirmInput|null>(null),[job,setJob]=useState<TransferJob|null>(null);
 const [scheduled,setScheduled]=useState("");
 const [repeat,setRepeat]=useState("1"),[interval,setIntervalDays]=useState("1");
 const [plan,setPlan]=useState<ImportConfirmInput[]|null>(null),[receipts,setReceipts]=useState<Map<string,TransferJob>>(new Map());
 const known=useRef(new Map<string,TransferJob>());
 const [busy,setBusy]=useState(false),[error,setError]=useState("");
 const flight=useRef(false);
 const mounted=useRef(false),latestDisabled=useRef(disabled);
 latestDisabled.current=disabled;
 useEffect(()=>{mounted.current=true;return()=>{mounted.current=false}},[]);
 const stillAuthorized=async()=>mounted.current&&!latestDisabled.current&&await authorize()&&mounted.current&&!latestDisabled.current;
 const action=async(f:()=>Promise<void>)=>{
  if(disabled||flight.current)return;
  flight.current=true;setBusy(true);setError("");
  try{if(!await stillAuthorized())throw Error("Quyền hoặc phiên bản plugin đã thay đổi.");await loadCsrfToken(client);await f();}
  catch(e){setError(e instanceof Error?e.message:"Không thể xác nhận. Kiểm tra danh sách Jobs của Core.")}
  finally{flight.current=false;setBusy(false)}
 };
 const inspect=()=>action(async()=>{
  const bytes=new TextEncoder().encode(review.geojson);
  const digest=Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256",bytes))).map(x=>x.toString(16).padStart(2,"0")).join("");
  const response=await uploadImportAsset(client,org,project,new Blob([bytes],{type:"application/geo+json"}),review.kind+".geojson");
  const intent=etlImportIntent(review,response,org,project,name,crypto.randomUUID(),digest);
  if(!intent)throw Error("Core inspection không khớp schema, giá trị CRS hoặc yêu cầu chuyển đổi; chưa tạo lớp.");
  if(scheduled){
   const due=new Date(scheduled);
   if(!Number.isFinite(due.getTime())||due.getTime()<=Date.now()||due.getTime()>Date.now()+30*86400000)throw Error("Chọn thời điểm trong 30 ngày tới.");
   intent.scheduled_at=due.toISOString();
  }
  if(repeat!=="1"){
   if(review.kind!=="etl"||!intent.scheduled_at)throw Error("Lịch lặp ETL cần thời điểm bắt đầu.");
   setPlan(planDeferredImports(intent,Date.parse(intent.scheduled_at),Number(interval),Number(repeat),Date.now(),()=>crypto.randomUUID()));
  }
  setBody(intent);
 });
 const run=()=>action(async()=>{
  if(!body||job)return;
  const result=await confirmImport(client,org,project,body);
  if(!validEtlJob(result,org,project,body))throw Error("Biên nhận không khớp. Kiểm tra Jobs; thử lại cùng operation ID.");
  setJob(result);
 });
 const submitPlan=()=>action(async()=>{
  if(!plan)return;
  await submitDeferredImports(plan,known.current,org,project,stillAuthorized,body=>{if(!mounted.current||latestDisabled.current)throw Error("Bản nháp không còn hoạt động.");return confirmImport(client,org,project,body)},j=>{
   known.current.set(j.operation_id,j);if(mounted.current)setReceipts(new Map(known.current));
  });
 });
 const refresh=()=>action(async()=>{
  if(!job||!body)return;
  const result=await getTransferJob(client,org,project,job.id);
  if(!validEtlJob(result,org,project,body))throw Error("Biên nhận không khớp.");
  setJob(result);
 });
 const dispatch=()=>action(async()=>{
  if(!job||!body||!canDispatchImport(job))return;
  const result=await retryTransferJob(client,org,project,job.id);
  if(!validEtlJob(result,org,project,body))throw Error("Biên nhận không khớp.");
  setJob(result);
 });
 const cancel=()=>action(async()=>{
  if(!job||!body)return;
  const result=await cancelTransferJob(client,org,project,job.id);
  if(!validEtlJob(result,org,project,body))throw Error("Biên nhận không khớp.");
  setJob(result);
 });
 return <div className="partner-form"><strong>{review.kind==="etl"?"ETL · nhập lớp điểm qua Core":review.kind==="network_route"?"Network · tạo lớp tuyến qua Core":"Digitizing · tạo lớp đường qua Core"}</strong>
 <p>{review.count} đối tượng · {review.fields.length} trường · EPSG:4326. Không ghi đè nguồn. {review.kind!=="etl"&&"Chiều dài đơn vị bản đồ, làm tròn 6 chữ số thập phân; nguồn tuyến là snapshot đã xem trước. "}Có thể lưu lịch một lần hoặc lịch lặp hữu hạn cho ETL; cần người có quyền xác nhận chạy khi đến hạn.</p>
 <label>Tên lớp<input value={name} disabled={disabled||busy||!!body} maxLength={120} onChange={e=>setName(e.target.value)}/></label>
 <label>Chạy không sớm hơn (giờ thiết bị, không bắt buộc)<input type="datetime-local" value={scheduled} disabled={disabled||busy||!!body} onChange={e=>setScheduled(e.target.value)}/></label>
 {review.kind==="etl"&&<><label>Số lần nhập snapshot (1–10)<input type="number" min={1} max={10} step={1} value={repeat} disabled={disabled||busy||!!body} onChange={e=>setRepeat(e.target.value)}/></label>{repeat!=="1"&&<label>Khoảng cách giữa các lần (ngày, 24 giờ UTC)<input type="number" min={1} max={29} step={1} value={interval} disabled={disabled||busy||!!body} onChange={e=>setIntervalDays(e.target.value)}/></label>}</>}
 {!body&&<button disabled={disabled||busy||!name.trim()} onClick={()=>void inspect()}>Tải tệp lên và kiểm tra Core</button>}
 {plan&&<div><p>Lịch đã kiểm tra: {receipts.size}/{plan.length} job được xác nhận. Mỗi lần tạo một lớp snapshot riêng từ cùng tài sản đã duyệt; không tải dữ liệu mới, không tự chạy. Khi lỗi giữa chừng, thử lại cùng định danh.</p><ol>{plan.map(p=><li key={p.operation_id}>{p.scheduled_at} · {p.layer_name} · {receipts.get(p.operation_id)?.status??"Chưa xác nhận"} <small>{p.operation_id}</small></li>)}</ol><button disabled={disabled||busy||receipts.size===plan.length} onClick={()=>void submitPlan()}>Xác nhận toàn bộ lịch / Thử lại phần còn thiếu</button><p>Job đã lưu có thể xem ở Hàng đợi Core. Bản nháp lịch chưa xác nhận không được lưu khi đóng plugin.</p></div>}
 {body&&!plan&&!job&&<><p>Schema đã đối chiếu. Xác nhận tạo lớp mới. Nếu lỗi mạng, thử lại cùng yêu cầu.</p><button disabled={disabled||busy} onClick={()=>void run()}>{body.scheduled_at?"Lưu lịch / Thử lại cùng operation ID":"Xác nhận import / Thử lại cùng operation ID"}</button><small>Operation: {body.operation_id}</small></>}
 {job&&<><p>Job {job.id} · {job.status} · lần thử {job.attempt_count}</p><button disabled={disabled||busy} onClick={()=>void refresh()}>Kiểm tra trạng thái</button>{job.scheduled_at&&<p>Đến hạn: {new Date(job.scheduled_at).toLocaleString()}</p>}{canDispatchImport(job)&&<button disabled={disabled||busy} onClick={()=>void dispatch()}>Chạy đến hạn / Khôi phục</button>}{["queued","active","recoverable_failed"].includes(job.status)&&<button disabled={disabled||busy} onClick={()=>void cancel()}>Hủy job</button>}<p>Không có tiến trình chạy nền tự động. Khi đến hạn, kiểm tra trạng thái rồi xác nhận chạy.</p></>}
 {error&&<p role="alert">{error}</p>}</div>;
}
