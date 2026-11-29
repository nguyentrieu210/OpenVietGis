import {useEffect,useRef,useState} from "react";
import {unified,nativeProviders,type ProcessingRef,type ProcessingOp,type ProcessingRequest,type ProcessingCapability,type ProcessingResult} from "./transport";
export default function ProcessingPanel({handle,revision,picked,onPreview,onCommit}:{handle:string;revision:string;picked?:ProcessingRef;onPreview:(data:GeoJSON.FeatureCollection)=>void;onCommit:(layer:string)=>Promise<void>}){
 const [caps,setCaps]=useState<ProcessingCapability[]>([]),[op,setOp]=useState<ProcessingOp>("buffer"),[left,setLeft]=useState<ProcessingRef[]>([]),[right,setRight]=useState<ProcessingRef[]>([]),[name,setName]=useState("Processing result"),[distance,setDistance]=useState("100"),[result,setResult]=useState<ProcessingResult>(),[error,setError]=useState(""),[job,setJob]=useState<string>();
 const active=useRef<string|undefined>(undefined),live=useRef(true);
 useEffect(()=>{live.current=true;void unified.processingRegistry(handle).then(v=>{if(live.current)setCaps(v)}).catch(e=>{if(live.current)setError(String(e))});return()=>{live.current=false;if(active.current)void nativeProviders.cancel(active.current).catch(()=>{})}},[handle]);
 const request:ProcessingRequest={operation:op,left,right,distance:op==="buffer"?Number(distance):null,name};
 const signature=JSON.stringify(request);
 useEffect(()=>{setResult(undefined);onPreview({type:"FeatureCollection",features:[]})},[signature,revision]);
 const execute=async(publish:boolean)=>{
  if(active.current)return;const id=crypto.randomUUID();active.current=id;setJob(id);setError("");
  try{const r=await unified.process(handle,revision,request,publish,id);if(!live.current)return;
   if(publish&&r.layer){await onCommit(r.layer)}else{setResult(r);if(r.data)onPreview(r.data)}
  }catch(e){if(live.current)setError(String(e))}finally{active.current=undefined;if(live.current)setJob(undefined)}
 };
 const add=(side:"left"|"right")=>{if(!picked)return;const setter=side==="left"?setLeft:setRight;setter(v=>v.length<16&&!v.some(x=>x.layer===picked.layer&&x.feature===picked.feature)?[...v,picked]:v)};
 const cap=caps.find(c=>c.id===op);
 return <details><summary>Processing Engine cục bộ</summary>
 <p>Chọn đối tượng trên bản đồ rồi thêm vào tập A/B. Tối đa 16 đối tượng mỗi tập, 2.048 đỉnh tổng. Kết quả tạo lớp mới, không sửa nguồn; không nằm trong Undo tương tác.</p>
 <select aria-label="Thuật toán" value={op} disabled={!!job} onChange={e=>{setOp(e.target.value as ProcessingOp);setRight([])}}>{caps.filter(c=>c.enabled).map(c=><option key={c.id} value={c.id}>{c.id}</option>)}</select>
 <p>{cap?.input} · {cap?.coordinate_model}</p>
 <button disabled={!!job||!picked||left.length>=16} onClick={()=>add("left")}>Thêm vào A ({left.length})</button>
 <button disabled={!!job||!picked||right.length>=16||op==="buffer"||op==="dissolve"} onClick={()=>add("right")}>Thêm vào B ({right.length})</button>
 <button disabled={!!job} onClick={()=>{setLeft([]);setRight([])}}>Xóa lựa chọn</button>
 <ul>{[...left.map((v,i)=>({v,i,side:"A"})),...right.map((v,i)=>({v,i,side:"B"}))].map(({v,i,side})=><li key={side+i}>{side} · {v.layer.slice(0,8)} / {v.feature.slice(0,8)} <button disabled={!!job} onClick={()=> (side==="A"?setLeft:setRight)(xs=>xs.filter((_,n)=>n!==i))}>Bỏ</button></li>)}</ul>
 {op==="buffer"&&<label>Khoảng đệm (m chiếu EPSG:3857, không phải mét mặt đất)<input value={distance} disabled={!!job} onChange={e=>setDistance(e.target.value)} type="number" min="0.01" max="100000"/></label>}
 <label>Tên lớp kết quả <input value={name} disabled={!!job} maxLength={256} onChange={e=>setName(e.target.value)}/></label>
 <button disabled={!!job||!cap||!left.length||!name.trim()} onClick={()=>void execute(false)}>Xem trước</button>
 <button disabled={!!job||!result?.count||result.revision!==revision} onClick={()=>{if(window.confirm("Tạo lớp kết quả mới? Giữ nguyên các lớp nguồn."))void execute(true)}}>Tạo lớp kết quả</button>
 {job&&<button onClick={()=>void nativeProviders.cancel(job).catch(e=>setError(String(e)))}>Hủy tác vụ</button>}
 {result&&<p>{result.count} đối tượng kết quả ở revision {result.revision}.</p>}{error&&<p role="alert">{error}</p>}
 </details>
}
