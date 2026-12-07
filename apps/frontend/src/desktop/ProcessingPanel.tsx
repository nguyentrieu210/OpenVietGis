import {useEffect,useRef,useState} from "react";
import {desktop,unified,nativeProviders,type ProcessingRef,type ProcessingOp,type ProcessingCapability,type ProcessingRequest,type ProcessingResult} from "../platform/desktop";
import {addProcessingRefs,maxProcessingFeatures,processingRequest,reprojectLayerName,processingSignature,supportsGroupField,validateProcessingRequest} from "./processing-form";
import {analysisTool} from "../workbenches/features/platform/processing-request";
import {EXCHANGE_CRS} from "../crs-display";

/** One panel, two native stores: the advanced SQLite store and GeoPackage projects. */
export type ProcessingBackend={
 key:string;
 registry:()=>Promise<ProcessingCapability[]>;
 run:(request:ProcessingRequest,publish:boolean,requestId:string)=>Promise<ProcessingResult>;
 cancel:(requestId:string)=>Promise<void>;
 /** Feature rows of the active layer, for adding a whole layer to A or B. */
 layerFeatures?:()=>Promise<ProcessingRef[]>;
 /** GeoPackage projects: the active layer and each layer's name and storage CRS, for Reproject (SPEC 101). */
 layers?:{active:string;info:(key:string)=>{name:string;crs:number}|undefined};
};
export const unifiedProcessing=(handle:string,revision:string):ProcessingBackend=>({
 key:handle,
 registry:()=>unified.processingRegistry(handle),
 run:(request,publish,id)=>unified.process(handle,revision,request,publish,id),
 cancel:id=>nativeProviders.cancel(id),
});
export const localProcessing=(root:string,revision:string,layerFeatures?:()=>Promise<ProcessingRef[]>,layers?:ProcessingBackend["layers"]):ProcessingBackend=>({
 key:root,
 registry:()=>desktop.processingRegistry(),
 run:async(request,publish,id)=>({...await desktop.process(root,request,publish,id),revision}),
 cancel:id=>nativeProviders.cancel(id),
 layerFeatures,
 layers,
});

const knownOperations: ProcessingOp[]=["buffer","clip","union","intersect","intersection","difference","dissolve","spatial_join","reproject"];
/** R008 ids plus the SPEC 089/095 tools whose parameters the shared Web table describes. */
const known=(id:string)=>knownOperations.includes(id as ProcessingOp)||!!analysisTool(id);
const emptyPreview: GeoJSON.FeatureCollection={type:"FeatureCollection",features:[]};

export default function ProcessingPanel({backend,revision,picked,onPreview,onCommit,open}:{backend:ProcessingBackend;revision:string;picked?:ProcessingRef;onPreview:(data:GeoJSON.FeatureCollection)=>void;onCommit:(layer:string)=>Promise<void>;open?:boolean}){
 const [caps,setCaps]=useState<ProcessingCapability[]>([]);
 const [op,setOp]=useState<ProcessingOp>("buffer");
 const [left,setLeft]=useState<ProcessingRef[]>([]),[right,setRight]=useState<ProcessingRef[]>([]);
 const [name,setName]=useState("Processing result"),[distance,setDistance]=useState("100"),[field,setField]=useState(""),[values,setValues]=useState<Record<string,string>>({});
 const [preview,setPreview]=useState<{value:ProcessingResult;signature:string}|null>(null);
 const [error,setError]=useState(""),[job,setJob]=useState<string|null>(null);
 const [whole,setWhole]=useState<string|null>(null),[progress,setProgress]=useState<{done:number;total:number}|null>(null);
 const active=useRef<{id:string;signature:string}|null>(null),live=useRef(true);
 const backendRef=useRef(backend);backendRef.current=backend;

 const listed=caps.filter(c=>known(c.id));
 const available=listed.filter(c=>c.enabled);
 const cap=available.find(c=>c.id===op);
 const groupField=supportsGroupField(cap);
 const tool=analysisTool(op);
 // SPEC 101 Reproject: one source layer (whole or selection), named "<source> (EPSG:<target>)".
 const reproject=op==="reproject";
 const source=reproject?whole??left[0]?.layer:undefined;
 const sourceInfo=source?backend.layers?.info(source):undefined;
 const target=Number(values.target_srid)||0;
 // SPEC 101 FR-008: tools run in the CRS of the first A layer; the panel names its unit.
 const runCrs=(left[0]&&backend.layers?.info(left[0].layer)?.crs)||4326;
 const degrees=runCrs===4326||runCrs===4756;
 const reprojectName=reproject&&sourceInfo&&target?reprojectLayerName(sourceInfo.name,target):null;
 const request=processingRequest(op,left,right,reprojectName??name,distance,groupField?field:"",values,reproject?whole??undefined:undefined);
 const signature=processingSignature(backend.key,revision,request);
 const signatureRef=useRef(signature);
 signatureRef.current=signature;
 const invalid=validateProcessingRequest(request,cap)??(reproject&&sourceInfo?.crs===target?"CRS đích trùng CRS của lớp nguồn.":null);
 const max=maxProcessingFeatures(cap);
 const canPublish=!!preview&&preview.signature===signature&&preview.value.revision===revision&&preview.value.count>0;

 useEffect(()=>{
  live.current=true;
  let current=true;
  setCaps([]);
  setLeft([]);
  setRight([]);
  setWhole(null);
  setPreview(null);
  void backendRef.current.registry().then(items=>{
   if(!current)return;
   setCaps(items);
   setOp(old=>items.some(c=>c.id===old&&c.enabled)?old:
     (items.find(c=>c.enabled&&known(c.id))?.id as ProcessingOp|undefined)??"buffer");
  }).catch(e=>{if(current)setError(String(e))});
  return()=>{
   current=false;live.current=false;
   if(active.current)void backendRef.current.cancel(active.current.id).catch(()=>{});
  };
 },[backend.key]);

 useEffect(()=>{
  let off=()=>{},current=true;
  try{
   void desktop.onProcessingProgress(p=>{if(active.current?.id===p.request_id)setProgress({done:p.done,total:p.total})})
    .then(u=>{if(current)off=u;else u()},()=>{});
  }catch{/* No native host: no progress events. */}
  return()=>{current=false;off()};
 },[]);

 useEffect(()=>{
  const old=active.current;
  if(old&&old.signature!==signature){
   active.current=null;
   setJob(null);
   void backendRef.current.cancel(old.id).catch(()=>{});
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
  setJob(id);setError("");setProgress(null);
  try{
   const result=await backend.run(request,publish,id);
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
    if(live.current){setJob(null);setProgress(null)}
   }
  }
 };
 const add=(side:"left"|"right",rows:ProcessingRef[])=>{
  if(job)return;
  if(side==="left")setWhole(null);
  (side==="left"?setLeft:setRight)(items=>addProcessingRefs(items,rows,max));
 };
 const addLayer=(side:"left"|"right")=>{
  if(job)return;
  // Reproject streams the whole layer on the host: no 128-feature list.
  if(reproject&&side==="left"&&backend.layers){setLeft([]);setWhole(backend.layers.active);return}
  const read=backend.layerFeatures;if(!read)return;
  setError("");
  void read().then(rows=>{if(live.current)add(side,rows)}).catch(e=>{if(live.current)setError(String(e))});
 };
 const cancel=()=>{const pending=active.current;if(pending)void backend.cancel(pending.id).catch(e=>setError(String(e)))};
 const noRight=op==="buffer"||op==="dissolve"||op==="reproject"||!!tool&&!tool.overlay;

 return <details open={open}><summary>Processing Engine cục bộ</summary>
 <p>Chọn đối tượng trên bản đồ{backend.layerFeatures?" hoặc thêm cả lớp đang làm việc":""} rồi đưa vào tập A/B. Tối đa {max} đối tượng mỗi tập{reproject&&backend.layers?"; Reproject nhận cả lớp, không giới hạn số đối tượng":""}. Kết quả tạo lớp mới, không sửa nguồn; không nằm trong Undo tương tác.</p>
 <label>Thuật toán
  <select aria-label="Thuật toán" value={op} disabled={!!job||!available.length}
   onChange={e=>{setOp(e.target.value as ProcessingOp);setRight([]);setValues({});setWhole(null)}}>
   {listed.map(c=><option key={c.id} value={c.id} disabled={!c.enabled}>{c.name??c.id}{c.enabled?"":" · "+(c.reason??"chưa hỗ trợ")}</option>)}
  </select>
 </label>
 {!available.length&&<p role="status">Chưa có thuật toán xử lý được Native Host xác nhận hỗ trợ.</p>}
 {cap&&<p>{cap.input} · {cap.coordinate_model}</p>}
 <button disabled={!!job||!picked||left.length>=max} onClick={()=>picked&&add("left",[picked])}>Thêm vào A ({whole?"cả lớp":left.length})</button>
 <button disabled={!!job||!picked||right.length>=max||noRight} onClick={()=>picked&&add("right",[picked])}>Thêm vào B ({right.length})</button>
 {backend.layerFeatures&&<><button disabled={!!job||(!reproject&&left.length>=max)} onClick={()=>addLayer("left")}>Thêm cả lớp vào A</button>
  <button disabled={!!job||right.length>=max||noRight} onClick={()=>addLayer("right")}>Thêm cả lớp vào B</button></>}
 <button disabled={!!job} onClick={()=>{setLeft([]);setRight([]);setWhole(null)}}>Xóa lựa chọn</button>
 <ul>{whole&&<li>A · cả lớp {sourceInfo?.name??whole}</li>}{[...left.map((v,i)=>({v,i,side:"A"})),...right.map((v,i)=>({v,i,side:"B"}))].map(({v,i,side})=>
  <li key={side+i}>{side} · {v.layer.slice(0,8)} / {v.feature.slice(0,8)}
   <button disabled={!!job} onClick={()=>(side==="A"?setLeft:setRight)(xs=>xs.filter((_,n)=>n!==i))}>Bỏ</button>
  </li>)}</ul>
 {op==="buffer"&&<label>Khoảng đệm ({degrees?"m chiếu EPSG:3857, không phải mét mặt đất":"m theo EPSG:"+runCrs})
  <input value={distance} disabled={!!job} onChange={e=>setDistance(e.target.value)} type="number" min="0.01" max="100000" step="any"/>
 </label>}
 {tool&&<><p>{tool.about} Chạy trong CRS của lớp A đầu tiên (EPSG:{runCrs}); lớp khác được chuyển về CRS này. Độ dài, dung sai và khoảng cách tính bằng {degrees?"độ, không phải mét":"mét"}.</p>
  {tool.params.map(p=><label key={p.key}>{p.label}{p.kind===undefined?` (${p.min}–${p.max}${p.integer?", số nguyên":""})`:""}
   {p.kind==="choice"
    ?<select value={values[p.key]??p.default} disabled={!!job} onChange={e=>setValues(v=>({...v,[p.key]:e.target.value}))}>
      {p.choices.map(([c,label])=><option key={c} value={c}>{label}</option>)}
     </select>
    :<input value={values[p.key]??(p.kind===undefined&&p.default!==undefined?String(p.default):"")} disabled={!!job}
      onChange={e=>setValues(v=>({...v,[p.key]:e.target.value}))}
      {...(p.kind===undefined?{type:"number",min:p.min,max:p.max,step:p.integer?1:"any"}:{maxLength:p.max,spellCheck:false,autoCorrect:"off",autoCapitalize:"none"})}/>}
  </label>)}</>}
 {groupField&&<label>Trường nhóm (để trống: gộp tất cả)
  <input value={field} disabled={!!job} maxLength={128} onChange={e=>setField(e.target.value)}/>
 </label>}
 {reproject&&<label>CRS đích
  <select aria-label="CRS đích" value={values.target_srid??""} disabled={!!job} onChange={e=>setValues({target_srid:e.target.value})}>
   <option value="" disabled>Chọn CRS đích</option>
   {EXCHANGE_CRS.filter(c=>c.code!==sourceInfo?.crs).map(c=><option key={c.code} value={c.code}>EPSG:{c.code} · {c.label}</option>)}
  </select>
 </label>}
 {reproject?<p>Tên lớp mới: {reprojectName??"<lớp nguồn> (EPSG:<mã>)"}</p>
  :<label>Tên lớp kết quả <input value={name} disabled={!!job} maxLength={256} onChange={e=>setName(e.target.value)}/></label>}
 {invalid&&<p role="status">{invalid}</p>}
 <button disabled={!!job||!!invalid} onClick={()=>void execute(false)}>Xem trước</button>
 <button disabled={!!job||!!invalid||!canPublish} onClick={()=>{
  if(window.confirm("Tạo lớp kết quả mới? Giữ nguyên các lớp nguồn."))void execute(true);
 }}>Tạo lớp kết quả</button>
 {job&&<button onClick={cancel}>Hủy tác vụ</button>}
 {job&&progress&&<p role="status">Đã xử lý {progress.done}/{progress.total} đối tượng.</p>}
 {preview&&preview.signature===signature&&<p>{preview.value.count} đối tượng kết quả ở revision {preview.value.revision}.</p>}
 {error&&<p role="alert">{error}</p>}
 </details>;
}
