import {PluginDocumentView,type UniversalNode} from "@openvietgis/ui-react/plugin";
import "@openvietgis/ui-react/styles.css";
import React,{useEffect,useRef,useState} from "react";
import {getPluginV2Runtime,invokePluginV2,confirmPluginProcessing,setPluginV2Grant,loadCsrfToken,type ApiClient,type PluginV2Runtime,type PluginV2Widget,type PluginProcessingProposal} from "@openvietgis/client-sdk";

export function DeclarativePluginPanel({client,org,project,manifest,canManage,onClose,onOpenGeoreference}:{client:ApiClient;org:string;project:string;manifest:string;canManage:boolean;onClose:()=>void;onOpenGeoreference?:()=>boolean}){
 const [runtime,setRuntime]=useState<PluginV2Runtime|null>(null),[values,setValues]=useState<Record<string,string>>({}),[output,setOutput]=useState(""),[error,setError]=useState(""),[busy,setBusy]=useState(false);
 const [proposal,setProposal]=useState<PluginProcessingProposal|null>(null);
 const active=useRef<AbortController|null>(null),flight=useRef(false),generation=useRef(0),runtimeIdentity=useRef("");
 useEffect(()=>{
  const ctrl=new AbortController();active.current=ctrl;setRuntime(null);setProposal(null);setValues({});setOutput("");setError("");setBusy(false);flight.current=false;runtimeIdentity.current="";
  const refresh=()=>{if(flight.current)return;const revision=++generation.current;void getPluginV2Runtime(client,org,project,manifest,ctrl.signal).then(r=>{if(!ctrl.signal.aborted&&!flight.current&&revision===generation.current){const identity=r.release_digest+":"+r.lock_digest+":"+r.grant_revision+":"+r.catalog_epoch;if(runtimeIdentity.current!==identity||!r.granted){setValues({});setOutput("");setProposal(null)}runtimeIdentity.current=identity;setRuntime(r);setError("")}}).catch(()=>{if(!ctrl.signal.aborted&&!flight.current&&revision===generation.current){setRuntime(null);setProposal(null);setOutput("");setError("Plugin khai báo chưa được bật hoặc không còn đủ quyền.")}})};
  refresh();const timer=window.setInterval(refresh,15000);
  return()=>{window.clearInterval(timer);ctrl.abort();active.current=null};
 },[client,org,project,manifest]);
 const execute=async(actionId:string)=>{
  const ctrl=active.current;if(!runtime||!runtime.granted||!ctrl||ctrl.signal.aborted||flight.current)return;
  const action=runtime.document.actions.find(a=>a.id===actionId);
  if(!action||action.consent!=="read")return;
  const input:Record<string,unknown>=Object.create(null) as Record<string,unknown>;
  for(const [key,field] of Object.entries(action.input)){
   const value=Object.hasOwn(values,key)?values[key]:undefined;
   if(value===undefined||value===""){if(field.required){setError("Vui lòng nhập "+key);return}continue}
   if(field.kind==="text")input[key]=value;
   else if(field.kind==="boolean"){if(value!=="true"&&value!=="false"){setError("Giá trị boolean không hợp lệ");return}input[key]=value==="true"}
   else {const n=Number(value);if(!Number.isFinite(n)||(field.kind==="integer"&&!Number.isSafeInteger(n))){setError("Giá trị số không hợp lệ");return}input[key]=n}
  }
  ++generation.current;flight.current=true;setBusy(true);setError("");setOutput("");setProposal(null);
  try{
   await loadCsrfToken(client);if(ctrl.signal.aborted)return;
   const result=await invokePluginV2(client,org,project,runtime,actionId,input,crypto.randomUUID(),ctrl.signal);
   if(!ctrl.signal.aborted){
    setOutput(JSON.stringify(result.output,null,2));
    if(result.command_id==="gis_processing_plan"){
     const p=result.output as Partial<PluginProcessingProposal>;
     if(p&&p.requires_human_confirmation===true&&typeof p.proposal_id==="string"&&typeof p.plan_digest==="string"&&/^[0-9a-f]{64}$/.test(p.plan_digest))setProposal(p as PluginProcessingProposal);
    }
   }
  }catch{if(!ctrl.signal.aborted){setError("Không thể thực hiện. Quyền hoặc phiên bản plugin có thể đã thay đổi; hãy đóng và mở lại.");setRuntime(null)}}
  finally{if(!ctrl.signal.aborted){flight.current=false;setBusy(false)}}
 };
 const changeGrant=async(enabled:boolean)=>{
  const ctrl=active.current;if(!canManage||!runtime||!ctrl||ctrl.signal.aborted||flight.current)return;
  ++generation.current;flight.current=true;setBusy(true);setError("");setOutput("");setProposal(null);
  try{await loadCsrfToken(client);if(ctrl.signal.aborted)return;
   const result=await setPluginV2Grant(client,org,project,runtime,enabled,ctrl.signal);
   if(!ctrl.signal.aborted){runtimeIdentity.current=runtime.release_digest+":"+runtime.lock_digest+":"+result.grant_revision+":"+runtime.catalog_epoch;setValues({});setRuntime({...runtime,granted:result.granted,grant_revision:result.grant_revision})}
  }catch{if(!ctrl.signal.aborted)setError("Không thể cập nhật quyền. Hãy mở lại plugin.")}
  finally{if(!ctrl.signal.aborted){flight.current=false;setBusy(false)}}
 };
 const confirm=async()=>{
  const ctrl=active.current;if(!canManage||!runtime?.granted||!proposal||!ctrl||ctrl.signal.aborted||flight.current)return;
  ++generation.current;flight.current=true;setBusy(true);setError("");
  try{await loadCsrfToken(client);if(ctrl.signal.aborted)return;
   const result=await confirmPluginProcessing(client,org,project,runtime,proposal,ctrl.signal);
   if(!ctrl.signal.aborted){setProposal(null);setOutput("Job "+result.job.id+" · "+result.job.status+". Mở công cụ Processing của Core để chạy hoặc hủy.")}
  }catch{if(!ctrl.signal.aborted)setError("Không thể xác nhận. Đề xuất có thể hết hạn hoặc dữ liệu đã đổi.")}
  finally{if(!ctrl.signal.aborted){flight.current=false;setBusy(false)}}
 };
 const presentation=(nodes:PluginV2Widget[]):UniversalNode[]=>nodes.map(node=>{
  switch(node.kind){
   case "text":return {id:node.id,kind:"text",label:node.text,children:[]};
   case "group":return {id:node.id,kind:"group",label:"",children:presentation(node.children)};
   case "input":return {id:node.id,kind:"input",label:node.label,binding:node.field,children:[]};
   case "button":return {id:node.id,kind:"button",label:node.label,binding:node.action,children:[]};
  }
 });

 return <section className="partner-form" aria-label="Plugin khai báo v2"><button onClick={onClose}>Đóng plugin v2</button><p className="live-note">Runtime thử nghiệm · đọc và đề xuất xử lý · không chạy mã tải về.</p>{!runtime&&!error&&<p>Đang xác minh plugin…</p>}{runtime&&<div><p>Quyền thực thi: {runtime.granted?"Đã cấp":"Chưa cấp"}</p><ul>{runtime.permissions.map(p=><li key={p}>{p.endsWith(".map_view")?"Đọc tên lớp, loại hình học, số đối tượng và mã lớp trong dự án":p.endsWith(".processing_plan")?"Đề xuất job GIS, chỉ quản lý dự án xác nhận mới được xếp hàng":p}</li>)}</ul>{runtime.dependency_lock.length>0&&<details><summary>Phiên bản đã khóa ({runtime.dependency_lock.length})</summary><ul>{runtime.dependency_lock.map(p=><li key={p.key}>{p.key} · {p.version}</li>)}</ul></details>}{canManage&&<button disabled={busy} onClick={()=>void changeGrant(!runtime.granted)}>{runtime.granted?"Thu hồi quyền":"Cấp quyền cho phiên bản này"}</button>}{runtime.granted&&onOpenGeoreference&&<button disabled={busy} onClick={()=>{if(onOpenGeoreference())onClose()}}>Mở Georeferencer của Core</button>}{runtime.granted&&<PluginDocumentView document={{nodes:presentation(runtime.document.widgets),actions:new Set(runtime.document.actions.map(a=>a.id)),fields:new Set(runtime.document.actions.flatMap(a=>Object.keys(a.input)))}} values={values} busy={busy} onValue={(field,value)=>setValues(old=>({...old,[field]:value}))} onAction={id=>void execute(id)} unavailableLabel="Plugin không khả dụng"/>}</div>}{error&&<p role="alert">{error}</p>}{output&&<pre aria-live="polite">{output}</pre>}{proposal&&canManage&&<div><p>Đề xuất hết hạn sau 5 phút. Xác nhận sẽ tạo job có thể xuất lớp dữ liệu mới qua Core; chưa chạy thuật toán.</p><button disabled={busy} onClick={()=>void confirm()}>Xác nhận đưa job vào hàng đợi</button><button disabled={busy} onClick={()=>{setProposal(null);setOutput("")}}>Bỏ đề xuất</button></div>}</section>
}
