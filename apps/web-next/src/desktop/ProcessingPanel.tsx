import {useEffect,useRef,useState} from "react";
import {unified,nativeProviders,type ProcessingRef,type ProcessingOp,type ProcessingCapability,type ProcessingResult} from "../../../frontend/src/platform/desktop";
import {processingRequest,processingSignature,validateProcessingRequest} from "./processing-form";

const knownOperations: ProcessingOp[]=["buffer","clip","union","intersect","dissolve","spatial_join"];
const emptyPreview: GeoJSON.FeatureCollection={type:"FeatureCollection",features:[]};

export default function ProcessingPanel({handle,revision,picked,onPreview,onCommit}:{handle:string;revision:string;picked?:ProcessingRef;onPreview:(data:GeoJSON.FeatureCollection)=>void;onCommit:(layer:string)=>Promise<void>}){
 const [caps,setCaps]=useState<ProcessingCapability[]>([]);
 const [op,setOp]=useState<ProcessingOp>("buffer");
 const [left,setLeft]=useState<ProcessingRef[]>([]),[right,setRight]=useState<ProcessingRef[]>([]);
 const [name,setName]=useState("Processing result"),[distance,setDistance]=useState("100");
 const [preview,setPreview]=useState<{value:ProcessingResult;signature:string}|null>(null);
 const [error,setError]=useState(""),[job,setJob]=useState<string|null>(null);
 const active=useRef<{id:string;signature:string}|null>(null),live=useRef(true);

 const request=processingRequest(op,left,right,name,distance);
 const signature=processingSignature(handle,revision,request);
 const signatureRef=useRef(signature);
 signatureRef.current=signature;
 const available=caps.filter(c=>c.enabled&&knownOperations.includes(c.id as ProcessingOp));
 const cap=available.find(c=>c.id===op);
 const invalid=validateProcessingRequest(request,cap);
 const canPublish=!!preview&&preview.signature===signature&&preview.value.revision===revision&&preview.value.count>0;

 useEffect(()=>{
  live.current=true;
  let current=true;
  setCaps([]);
  setLeft([]);
  setRight([]);
  setPreview(null);
  void unified.processingRegistry(handle).then(items=>{
   if(!current)return;
   setCaps(items);
   setOp(old=>items.some(c=>c.id===old&&c.enabled)?old:
     (items.find(c=>c.enabled&&knownOperations.includes(c.id as ProcessingOp))?.id as ProcessingOp|undefined)??"buffer");
  }).catch(e=>{if(current)setError(String(e))});
  return()=>{
   current=false;live.current=false;
   if(active.current)void nativeProviders.cancel(active.current.id).catch(()=>{});
  };
 },[handle]);

 useEffect(()=>{
  const old=active.current;
  if(old&&old.signature!==signature){
   active.current=null;
   setJob(null);
   void nativeProviders.cancel(old.id).catch(()=>{});
  }
  setPreview(null);
  setError("");
  onPreview(emptyPreview);
 },[signature]);

 const execute=async(publish:boolean)=>{
  if(active.current||invalid||(publish&&!canPublish))return;
  const id=crypto.randomUUID();
  const currentSignature=signature;
  active.current={id,signature:currentSignature};
  setJob(id);setError("");
  try{
   const result=await unified.process(handle,revision,request,publish,id);
   if(!live.current||signatureRef.current!==currentSignature)return;
   if(publish){
    if(!result.layer)throw Error("Native Host chưa xác nhận lớp kết quả được tạo.");
    await onCommit(result.layer);
    setPreview(null);
    onPreview(emptyPreview);
   }else{
    setPreview({value:result,signature:currentSignature});
    onPreview(result.data??emptyPreview);
   }
  }catch(e){if(live.current&&signatureRef.current===currentSignature)setError(String(e))}
  finally{
   if(active.current?.id===id){
    active.current=null;
    if(live.current)setJob(null);
   }
  }
 };
 const add=(side:"left"|"right")=>{
  if(!picked||job)return;
  const setter=side==="left"?setLeft:setRight;
  setter(items=>items.length<16&&!items.some(item=>item.layer===picked.layer&&item.feature===picked.feature)?[...items,picked]:items);
 };
 const cancel=()=>{const pending=active.current;if(pending)void nativeProviders.cancel(pending.id).catch(e=>setError(String(e)))};

 return <details><summary>Processing Engine cục bộ</summary>
 <p>Chọn đối tượng trên bản đồ rồi thêm vào tập A/B. Tối đa 16 đối tượng mỗi tập, 2.048 đỉnh tổng. Kết quả tạo lớp mới, không sửa nguồn; không nằm trong Undo tương tác.</p>
 <label>Thuật toán
  <select aria-label="Thuật toán" value={op} disabled={!!job||!available.length}
   onChange={e=>{setOp(e.target.value as ProcessingOp);setRight([])}}>
   {available.map(c=><option key={c.id} value={c.id}>{c.id}</option>)}
  </select>
 </label>
 {!available.length&&<p role="status">Chưa có thuật toán xử lý được Native Host xác nhận hỗ trợ.</p>}
 {cap&&<p>{cap.input} · {cap.coordinate_model}</p>}
 <button disabled={!!job||!picked||left.length>=16} onClick={()=>add("left")}>Thêm vào A ({left.length})</button>
 <button disabled={!!job||!picked||right.length>=16||op==="buffer"||op==="dissolve"} onClick={()=>add("right")}>Thêm vào B ({right.length})</button>
 <button disabled={!!job} onClick={()=>{setLeft([]);setRight([])}}>Xóa lựa chọn</button>
 <ul>{[...left.map((v,i)=>({v,i,side:"A"})),...right.map((v,i)=>({v,i,side:"B"}))].map(({v,i,side})=>
  <li key={side+i}>{side} · {v.layer.slice(0,8)} / {v.feature.slice(0,8)}
   <button disabled={!!job} onClick={()=>(side==="A"?setLeft:setRight)(xs=>xs.filter((_,n)=>n!==i))}>Bỏ</button>
  </li>)}</ul>
 {op==="buffer"&&<label>Khoảng đệm (m chiếu EPSG:3857, không phải mét mặt đất)
  <input value={distance} disabled={!!job} onChange={e=>setDistance(e.target.value)} type="number" min="0.01" max="100000" step="any"/>
 </label>}
 <label>Tên lớp kết quả <input value={name} disabled={!!job} maxLength={256} onChange={e=>setName(e.target.value)}/></label>
 {invalid&&<p role="status">{invalid}</p>}
 <button disabled={!!job||!!invalid} onClick={()=>void execute(false)}>Xem trước</button>
 <button disabled={!!job||!!invalid||!canPublish} onClick={()=>{
  if(window.confirm("Tạo lớp kết quả mới? Giữ nguyên các lớp nguồn."))void execute(true);
 }}>Tạo lớp kết quả</button>
 {job&&<button onClick={cancel}>Hủy tác vụ</button>}
 {preview&&preview.signature===signature&&<p>{preview.value.count} đối tượng kết quả ở revision {preview.value.revision}.</p>}
 {error&&<p role="alert">{error}</p>}
 </details>;
}
