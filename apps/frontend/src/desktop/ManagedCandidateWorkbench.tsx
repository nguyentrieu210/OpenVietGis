import {useCallback,useEffect,useRef,useState} from "react";
import * as maplibregl from "maplibre-gl";
import {managedCandidate,type ManagedCandidateStatus,type ManagedCommand,type ManagedFeature,type ManagedIntent,type ManagedViewport,type ManagedWorkspaceState,type ManagedRawForm,type ManagedWorkbenchRecord} from "../platform/desktop";
import {uiConfirm} from "../ui-dialog";
import {ManagedCheckpointWriter,type CheckpointStatus} from "./managed-workbench-state";

const safeFeatures=(value:unknown):ManagedFeature[]=>{
 if(!value||typeof value!=="object"||!("features" in value))throw Error("INVALID_MANAGED_REPLY");
 const rows=(value as {features:unknown}).features;
 if(!Array.isArray(rows)||rows.length>50)throw Error("INVALID_MANAGED_REPLY");
 const checked=rows.filter((row):row is ManagedFeature=>{
  if(!row||typeof row!=="object")return false;
  const f=row as Partial<ManagedFeature>;
  return typeof f.feature_id==="string"&&f.feature_id.length<=128&&
    !!f.geometry&&typeof f.geometry==="object"&&!!f.properties&&typeof f.properties==="object";
 });
 if(checked.length!==rows.length)throw Error("INVALID_MANAGED_REPLY");
 return checked;
};
const initialViewport:ManagedViewport={longitude:106.7,latitude:11,zoom:5,bearing:0,pitch:0};
const sameCamera=(a:ManagedViewport,b:ManagedViewport)=>Object.keys(a).every(k=>Math.abs(a[k as keyof ManagedViewport]-b[k as keyof ManagedViewport])<1e-7);
const coordinates=(feature:ManagedFeature|null)=>feature?.geometry.type==="Point"&&Array.isArray(feature.geometry.coordinates)?
 [String(feature.geometry.coordinates[0]),String(feature.geometry.coordinates[1])]:["",""];
const originalForm=(feature:ManagedFeature|null):Omit<ManagedRawForm,"operation">=>{
 const [longitude,latitude]=coordinates(feature);
 return {attributes:JSON.stringify(feature?.properties??{},null,2),longitude,latitude};
};
function MapPreview({features,onSelect,viewport,onViewport,disabled}:{features:ManagedFeature[];onSelect:(feature:string)=>void;viewport:ManagedViewport;onViewport:(view:ManagedViewport)=>void;disabled:boolean}){
 const holder=useRef<HTMLDivElement>(null),map=useRef<maplibregl.Map|null>(null);
 const inputs=useRef({onSelect,onViewport,disabled,viewport});
 inputs.current={onSelect,onViewport,disabled,viewport};
 useEffect(()=>{
  if(!holder.current)return;
  const camera=inputs.current.viewport;
  const m=new maplibregl.Map({
   container:holder.current,interactive:true,attributionControl:false,renderWorldCopies:false,
   center:[camera.longitude,camera.latitude],zoom:camera.zoom,bearing:camera.bearing,pitch:camera.pitch,
   maxZoom:24,maxPitch:85,
   style:{version:8,sources:{managed:{type:"geojson",data:{type:"FeatureCollection",features:[]}}},layers:[
    {id:"managed-fill",type:"fill",source:"managed",filter:["==",["geometry-type"],"Polygon"],paint:{"fill-color":"#2b7a9b","fill-opacity":0.25}},
    {id:"managed-line",type:"line",source:"managed",filter:["==",["geometry-type"],"LineString"],paint:{"line-color":"#2876a1","line-width":2}},
    {id:"managed-point",type:"circle",source:"managed",filter:["==",["geometry-type"],"Point"],paint:{"circle-radius":6,"circle-color":"#2076a0"}},
   ]},
  });
  map.current=m;
  const onClick=(event:maplibregl.MapMouseEvent)=>{
   if(inputs.current.disabled||!m.isStyleLoaded())return;
   const hit=m.queryRenderedFeatures(event.point,{layers:["managed-fill","managed-line","managed-point"]})[0];
   const key=hit?.properties?.__managed_feature_id;
   if(typeof key==="string")inputs.current.onSelect(key);
  };
  const moved=()=>{
   if(inputs.current.disabled)return;
   const center=m.getCenter().wrap();
   const next={longitude:center.lng,latitude:Math.max(-85.051129,Math.min(85.051129,center.lat)),zoom:m.getZoom(),bearing:((m.getBearing()+180)%360+360)%360-180,pitch:m.getPitch()};
   if(!sameCamera(next,inputs.current.viewport))inputs.current.onViewport(next);
  };
  m.on("click",onClick);m.on("moveend",moved);
  const resize=new ResizeObserver(()=>m.resize());resize.observe(holder.current);
  return()=>{resize.disconnect();m.off("click",onClick);m.off("moveend",moved);m.remove();map.current=null};
 },[]);
 useEffect(()=>{
  const m=map.current;if(!m)return;
  const handlers=[m.dragPan,m.dragRotate,m.scrollZoom,m.boxZoom,m.doubleClickZoom,m.keyboard,m.touchZoomRotate];
  for(const handler of handlers)if(disabled)handler.disable();else handler.enable();
 },[disabled]);
 useEffect(()=>{
  const m=map.current;if(!m)return;
  const center=m.getCenter().wrap();
  const current={longitude:center.lng,latitude:center.lat,zoom:m.getZoom(),bearing:m.getBearing(),pitch:m.getPitch()};
  if(!sameCamera(current,viewport))m.jumpTo({center:[viewport.longitude,viewport.latitude],zoom:viewport.zoom,bearing:viewport.bearing,pitch:viewport.pitch});
 },[viewport]);
 useEffect(()=>{
  const collection:GeoJSON.FeatureCollection={type:"FeatureCollection",features:features.map(f=>({
   type:"Feature",geometry:f.geometry,properties:{...f.properties,__managed_feature_id:f.feature_id},
  }))};
  const replace=()=>{
   const source=map.current?.getSource("managed") as maplibregl.GeoJSONSource|undefined;
   if(source)source.setData(collection);
  };
  const m=map.current;if(!m)return;
  if(m.isStyleLoaded())replace();else m.once("load",replace);
  return()=>{m.off("load",replace)};
 },[features]);
 return <>
  <div ref={holder} style={{height:230,minHeight:140,width:"100%",borderRadius:5,overflow:"hidden"}} aria-label="Bản đồ bản nháp native đang cấp quyền"/>
  <output aria-label="Vùng nhìn bản đồ" style={{fontSize:12,display:"block"}}>{viewport.longitude.toFixed(7)}, {viewport.latitude.toFixed(7)} · Z {viewport.zoom.toFixed(5)} · B {viewport.bearing.toFixed(5)} · P {viewport.pitch.toFixed(5)}</output>
 </>;
}
type LayerPins={source:string;content_revision:string;schema_revision:string};
const send=(command:ManagedCommand)=>managedCandidate.request(command);
// Signed leases last at most 5 minutes: renew with 2 minutes left, retry at most every 30 s.
const RENEW_BEFORE_MS=120_000,RENEW_RETRY_MS=30_000;
export default function ManagedCandidateWorkbench(){
 const [state,setState]=useState<ManagedCandidateStatus|null>(null);
 const [layers,setLayers]=useState<string[]>([]);
 const [canEdit,setCanEdit]=useState(false);
 const [leaseRemaining,setLeaseRemaining]=useState<number|null>(null);
 const [workspace,setWorkspace]=useState<ManagedWorkspaceState|null>(null);
 const current=useRef<ManagedWorkspaceState|null>(null);
 const [pins,setPins]=useState<LayerPins|null>(null);
 const [features,setFeatures]=useState<ManagedFeature[]>([]);
 const [selected,setSelected]=useState<ManagedFeature|null>(null);
 const [stale,setStale]=useState(false);
 const [outbox,setOutbox]=useState<{operation:string;state:string}[]>([]);
 const [recovered,setRecovered]=useState<{operation_id:string;session:string;source_id:string;state:string}[]>([]);
 const [recoveryMore,setRecoveryMore]=useState(false);
 const [recoveryReview,setRecoveryReview]=useState("");
 const [replacementDraft,setReplacementDraft]=useState<{
  oldId:string;operation:string;layer:string;content:string;schema:string;
  original:string;current:string;edits:string;reviewed:boolean;stale:boolean
 }|null>(null);
 const [busy,setBusy]=useState(false),[error,setError]=useState(""),[notice,setNotice]=useState("");
 const [saveStatus,setSaveStatus]=useState<CheckpointStatus>("empty");
 const guard=useRef(false),live=useRef(true);
 const [autoSync,setAutoSync]=useState(false);
 const autoSyncOn=useRef(false);
 // Timers call the latest closures, not the ones captured when they started.
 const latest=useRef({autoRenew:async()=>{},afterSync:async()=>{}});
 const writerRef=useRef<ManagedCheckpointWriter|null>(null);
 if(!writerRef.current)writerRef.current=new ManagedCheckpointWriter(async(next,expected)=>{
   const receipt=await send({kind:"workbench_save",expected,state:next});
   if(receipt.kind!=="workbench_saved"||typeof receipt.revision!=="number")throw Error("INVALID_MANAGED_RECEIPT");
   return receipt.revision;
 },(status,reason)=>{if(live.current){setSaveStatus(status);if(reason)setError(String(reason));}});
 const writer=writerRef.current;

 const [replacementSaveStatus,setReplacementSaveStatus]=useState<CheckpointStatus>("empty");
 const replacementWriterRef=useRef<ManagedCheckpointWriter<string>|null>(null);
 if(!replacementWriterRef.current)replacementWriterRef.current=new ManagedCheckpointWriter<string>(async(raw,expected)=>{
   const receipt=await send({kind:"recovery_draft_save",expected,raw});
   if(receipt.kind!=="recovery_draft_saved"||typeof receipt.revision!=="number")throw Error("INVALID_RECOVERY_DRAFT_RECEIPT");
   return receipt.revision;
 },(status,reason)=>{if(live.current){setReplacementSaveStatus(status);if(reason)setError(String(reason));}});
 const replacementWriter=replacementWriterRef.current;
 const attachReplacement=(reply:Record<string,unknown>)=>{
  if(reply.kind!=="recovery_draft"||typeof reply.revision!=="number"||!Number.isSafeInteger(reply.revision)||reply.revision<0||typeof reply.stale!=="boolean")throw Error("INVALID_RECOVERY_DRAFT_REPLY");
  if(reply.draft===null){replacementWriter.attach(null,reply.revision);setReplacementDraft(null);return}
  const d=reply.draft as {version?:number;old_id?:string;operation?:string;layer?:string;base_content_revision?:string;base_schema_revision?:string;raw_edits?:string};
  const original=reply.original as {operation_id?:string;operations?:unknown[]}|undefined;
  if(!d||d.version!==1||typeof d.old_id!=="string"||typeof d.operation!=="string"||typeof d.layer!=="string"||
    typeof d.base_content_revision!=="string"||typeof d.base_schema_revision!=="string"||typeof d.raw_edits!=="string"||
    original?.operation_id!==d.old_id||!Array.isArray(original.operations)||!Array.isArray(reply.current)||reply.current.length!==original.operations.length)throw Error("INVALID_RECOVERY_DRAFT_REPLY");
  replacementWriter.attach(d.raw_edits,reply.revision);
  // A prior click is never a new review confirmation after restart/recheck.
  setReplacementDraft({oldId:d.old_id,operation:d.operation,layer:d.layer,content:d.base_content_revision,schema:d.base_schema_revision,
   original:JSON.stringify(original.operations,null,2),current:JSON.stringify(reply.current,null,2),edits:d.raw_edits,reviewed:false,stale:reply.stale});
 };
 const clearReplacement=()=>{replacementWriter.attach(null,0);setReplacementDraft(null)};
 const attach=(next:ManagedWorkspaceState|null,revision:number)=>{
  current.current=next;setWorkspace(next);writer.attach(next,revision);
 };
 const change=(next:ManagedWorkspaceState)=>{
  current.current=next;setWorkspace(next);writer.update(next);
 };
 const refreshStatus=useCallback(async()=>{const value=await managedCandidate.status();if(live.current)setState(value);return value},[]);
 useEffect(()=>{
  live.current=true;void refreshStatus().catch(e=>setError(String(e)));
  let removed=false,unlisten:(()=>void)|undefined;
  void managedCandidate.onAuthUpdated(()=>{if(!removed)void refreshStatus().catch(e=>setError(String(e)))})
    .then(fn=>{if(removed)fn();else unlisten=fn}).catch(()=>{});
  const beforeUnload=(event:BeforeUnloadEvent)=>{if(writer.pending()||replacementWriter.pending()){event.preventDefault();event.returnValue="";}};
  window.addEventListener("beforeunload",beforeUnload);
  return()=>{live.current=false;removed=true;unlisten?.();window.removeEventListener("beforeunload",beforeUnload)};
 },[refreshStatus,writer,replacementWriter]);
 // Native checks the original signed anchor; the heartbeat never extends it. While online it starts the same
 // explicit renewal (pull, then rotate) before expiry. A lapsed lease still locks; queued edits stay on disk.
 useEffect(()=>{
  if(!state?.connected)return;
  let disposed=false,running=false,lastRenew=0;
  const check=async()=>{
   if(disposed||running||guard.current)return;
   running=true;
   try{
    const reply=await send({kind:"status"});
    if(reply.kind!=="status"||typeof reply.lease_remaining_ms!=="number"||reply.lease_remaining_ms<=0)throw Error("INVALID_MANAGED_STATUS");
    if(!disposed)setLeaseRemaining(reply.lease_remaining_ms);
    if(!disposed&&reply.lease_remaining_ms<RENEW_BEFORE_MS&&Date.now()-lastRenew>=RENEW_RETRY_MS){
     lastRenew=Date.now();void latest.current.autoRenew();
    }
   }catch(e){
    if(!disposed){
     setLeaseRemaining(null);setCanEdit(false);setNotice("");
     setError("Không còn xác nhận được phiên native. Bản đã lưu vẫn nằm trong kho mã hóa.");
     await refreshStatus().catch(()=>{if(!disposed)setState(null)});
    }
   }finally{running=false}
  };
  const timer=window.setInterval(()=>void check(),5000);
  return()=>{disposed=true;window.clearInterval(timer)};
 },[state?.connected,refreshStatus]);
 const drafting=!!replacementDraft,saveFailed=saveStatus==="failed";
 useEffect(()=>{
  if(!state?.connected||!autoSync||drafting||saveFailed)return;
  let disposed=false,timer=0;
  const tick=async()=>{
   let wait=5000;
   if(!guard.current){
    guard.current=true;
    try{
     const reply=await send({kind:"sync_tick"});
     if(reply.kind!=="sync_ticked")throw Error("INVALID_MANAGED_REPLY");
     const next=(reply.status as {next_tick_in_ms?:unknown}|undefined)?.next_tick_in_ms;
     if(typeof next==="number")wait=Math.min(Math.max(next,1000),60000);
     if(reply.phase&&!disposed)await latest.current.afterSync();
    }catch(e){
     if(!disposed){
      const detail=String(e);
      if(detail.includes("MANAGED_UNKNOWN"))setNotice("Có thao tác chưa xác định kết quả. Kiểm tra biên nhận hoặc gửi lại đúng thao tác trong hàng chờ.");
      else setError(detail);
      await latest.current.afterSync().catch(()=>{});
     }
    }finally{guard.current=false}
   }
   if(!disposed)timer=window.setTimeout(()=>void tick(),wait);
  };
  timer=window.setTimeout(()=>void tick(),1000);
  return()=>{disposed=true;window.clearTimeout(timer)};
 },[state?.connected,autoSync,drafting,saveFailed]);
 const execute=useCallback(async(action:()=>Promise<void>)=>{
  if(guard.current)return;guard.current=true;setBusy(true);setError("");setNotice("");
  try{await action()}catch(e){if(live.current)setError(String(e))}
  finally{guard.current=false;if(live.current)setBusy(false)}
 },[]);
 const refreshOutbox=useCallback(async()=>{
  const value=await send({kind:"outbox",after:null,limit:100});
  const rows=value.items;
  if(!Array.isArray(rows)||rows.length>100)throw Error("INVALID_MANAGED_REPLY");
  if(live.current)setOutbox(rows.filter(x=>x&&typeof x.operation==="string"&&typeof x.state==="string"));
 },[]);
 const refreshRecovery=async(append=false)=>{
  const after=append?recovered[recovered.length-1]?.operation_id??null:null;
  const result=await send({kind:"recovery_list",after,limit:100});
  if(result.kind!=="recovery_list"||!Array.isArray(result.items)||result.items.length>100)throw Error("INVALID_MANAGED_REPLY");
  const rows=result.items.filter(row=>row&&typeof row.operation_id==="string"&&typeof row.session==="string"&&typeof row.source_id==="string"&&typeof row.state==="string");
  if(rows.length!==result.items.length)throw Error("INVALID_MANAGED_REPLY");
  setRecovered(old=>append?[...old,...rows]:rows);setRecoveryMore(rows.length===100);setRecoveryReview("");
 };
 const inspectRecovery=(operation:string)=>execute(async()=>{
  const result=await send({kind:"recovery_inspect",operation});
  if(result.kind!=="recovery_intent"||!result.intent||typeof result.intent!=="object")throw Error("INVALID_MANAGED_REPLY");
  setRecoveryReview(JSON.stringify(result.intent,null,2));
 });
 const reconcileRecovery=(operation:string)=>execute(async()=>{
  await writer.flush();
  // An archived operation is never uploaded. The native host supplies its
  // immutable bytes to the separate server receipt-verification endpoint.
  try{
   const result=await send({kind:"recovery_reconcile",operation});
   if(result.kind!=="done")throw Error("INVALID_MANAGED_REPLY");
   await refreshRecovery();
   setNotice("Máy chủ đã xác nhận đúng nội dung thao tác cũ. Đã đối soát biên nhận; không gửi lại dữ liệu.");
  }catch(e){
   if(String(e).includes("MANAGED_UNKNOWN")||String(e).includes("MANAGED_OFFLINE")){
    setNotice("Chưa có biên nhận xác thực khớp thao tác. Giữ nguyên trạng thái; không được tự gửi lại.");
   }
   throw e;
  }
 });
 const prepareRecovery=(operation:string)=>execute(async()=>{
  if(!canEdit||!(await uiConfirm("Máy chủ sẽ đối chiếu thao tác gốc. Nếu chưa thực hiện, phiên managed cũ sẽ bị thu hồi vĩnh viễn để không còn gửi được thao tác cũ. Tiếp tục?")))return;
  await writer.flush();
  await send({kind:"recovery_prepare",operation});
  await refreshRecovery();
  setNotice("Máy chủ đã trả biên nhận hoặc xác nhận phiên cũ đã khóa và thao tác chưa thực hiện. Không tự gửi lại.");
 });
 const beginReplacement=(operation:string)=>execute(async()=>{
  if(!canEdit)return;
  if(replacementDraft){
   setNotice("Đã có bản thay thế được lưu. Hoàn tất hoặc hủy bản hiện tại trước khi mở thao tác khác.");
   return;
  }
  await writer.flush();
  const expected=await replacementWriter.flush();
  attachReplacement(await send({kind:"recovery_draft_begin",operation,expected}));
 });
 const updateReplacement=(raw:string)=>{
  if(!replacementDraft||guard.current||!canEdit)return;
  const bytes=new TextEncoder();
  if(bytes.encode(raw).length>32*1024||bytes.encode(JSON.stringify(raw)).length>47*1024){
   setError("Nội dung bản thay thế vượt giới hạn lưu trữ 32 KiB. Bản trước vẫn được giữ.");return;
  }
  setReplacementDraft({...replacementDraft,edits:raw,reviewed:false});
  replacementWriter.update(raw);
 };
 const recheckReplacement=()=>execute(async()=>{
  if(!replacementDraft||!canEdit)return;
  await writer.flush();
  const expected=await replacementWriter.flush();
  attachReplacement(await send({kind:"recovery_draft_recheck",expected}));
  setNotice("Đã tải dữ liệu hiện tại. Nội dung đang soạn vẫn giữ nguyên; cần đối chiếu và xác nhận lại.");
 });
 const discardReplacement=()=>execute(async()=>{
  if(!replacementDraft||!(await uiConfirm("Bỏ bản thay thế đang soạn? Thao tác gốc vẫn được giữ nguyên.")))return;
  const expected=await replacementWriter.flush();
  const result=await send({kind:"recovery_draft_discard",expected});
  if(result.kind!=="recovery_draft_saved"||result.revision!==expected+1)throw Error("INVALID_RECOVERY_DRAFT_RECEIPT");
  replacementWriter.attach(null,expected+1);setReplacementDraft(null);
 });
 const saveReplacement=()=>execute(async()=>{
  const draft=replacementDraft;
  if(!draft||!draft.reviewed||draft.stale||!canEdit)return;
  await writer.flush();
  const expected=await replacementWriter.flush();
  // Native parses the persisted raw JSON, checks the reviewed revision
  // against live authority, and queues with the archive link + tombstone
  // atomically. No renderer can change the saved source, target or ID.
  try{
   const result=await send({kind:"recovery_draft_submit",expected});
   if(result.kind!=="recovery_draft_queued"||result.operation!==draft.operation||result.revision!==expected+1)throw Error("INVALID_RECOVERY_DRAFT_RECEIPT");
   replacementWriter.attach(null,expected+1);setReplacementDraft(null);await refreshRecovery();await refreshOutbox();
   setNotice("Đã lưu bản thay thế vào hàng chờ với mã mới. Thao tác gốc vẫn được giữ để đối soát; chưa gửi lên máy chủ.");
  }catch(e){
   // A conflict may have advanced the local cache during the native pull.
   // Keep exact raw bytes and require a new explicit comparison.
   setReplacementDraft(d=>d?{...d,reviewed:false}:d);
   if(String(e).includes("MANAGED_CONFLICT")){
    attachReplacement(await send({kind:"recovery_draft_get"}));
    setNotice("Dữ liệu đã thay đổi. Bản thay thế vẫn được lưu; cập nhật đối chiếu trước khi xác nhận.");
   }
   throw e;
  }
 });
 const readLayer=async(layer:string,feature:string|null)=>{
  const p=await send({kind:"layer_pins",layer});
  if(typeof p.source!=="string"||typeof p.content_revision!=="string"||typeof p.schema_revision!=="string")throw Error("INVALID_MANAGED_REPLY");
  const nextPins={source:p.source,content_revision:p.content_revision,schema_revision:p.schema_revision};
  const rows=safeFeatures(await send({kind:"features",layer,after:null,limit:50}));
  let picked=rows.find(f=>f.feature_id===feature)??null;
  // A previously selected feature may be outside the first page.
  if(feature&&!picked){
   const value=await send({kind:"feature",layer,feature});
   if(value.kind!=="feature")throw Error("INVALID_MANAGED_REPLY");
   if(value.feature){
    [picked]=safeFeatures({features:[value.feature]});
    if(picked?.feature_id!==feature)throw Error("INVALID_MANAGED_REPLY");
    rows.push(picked);
   }
  }
  setPins(nextPins);setFeatures(rows);setSelected(picked);
  return nextPins;
 };
 const cleanState=(layer:string,p:LayerPins,viewport:ManagedViewport,feature:string|null=null):ManagedWorkspaceState=>({version:1,layer,source:p.source,selected_feature:feature,base_content_revision:p.content_revision,base_schema_revision:p.schema_revision,viewport,form:null});
 const loadLayer=(layer:string)=>execute(async()=>{
  const previous=current.current;
  if(previous?.layer===layer)return;
  if(previous?.form&&!(await uiConfirm("Bỏ phần nhập dở của đối tượng đang chọn? Bản đã vào hàng chờ vẫn được giữ.")))return;
  await writer.flush();
  const nextPins=await readLayer(layer,null);
  change(cleanState(layer,nextPins,previous?.viewport??initialViewport));setStale(false);
  await writer.flush();
 });
 const choose=async(feature:ManagedFeature)=>{
  const previous=current.current;
  if(!previous||!pins||guard.current||previous.selected_feature===feature.feature_id)return;
  if(previous.form&&!(await uiConfirm("Bỏ phần nhập dở? Bản đã vào hàng chờ vẫn được giữ.")))return;
  if(current.current!==previous||guard.current)return; // state may have moved while the dialog was open
  setSelected(feature);setStale(false);
  change(cleanState(previous.layer,pins,previous.viewport,feature.feature_id));
 };
 const editRaw=(key:keyof Omit<ManagedRawForm,"operation">,value:string)=>{
  const previous=current.current;
  if(!previous?.selected_feature||!canEdit||guard.current)return;
  const form=previous.form??{operation:crypto.randomUUID(),...originalForm(selected)};
  change({...previous,form:{...form,[key]:value}});
 };
 const onViewport=(viewport:ManagedViewport)=>{
  const previous=current.current;if(!previous||guard.current||sameCamera(previous.viewport,viewport))return;
  change({...previous,viewport});
 };
 const discardRaw=()=>execute(async()=>{
  const previous=current.current;
  if(!previous?.form||!pins)return;
  if(!(await uiConfirm("Bỏ bản nhập dở và lấy lại thuộc tính của phiên hiện tại?")))return;
  await writer.flush();
  change(cleanState(previous.layer,pins,previous.viewport,selected?.feature_id??null));setStale(false);
  await writer.flush();
 });
 const queue=()=>execute(async()=>{
  if(!current.current?.form||stale)throw Error("MANAGED_DRAFT_CONFLICT");
  if(outbox.some(row=>row.state==="queued")&&!(await uiConfirm("Hàng chờ có bản nháp. Tiếp tục ghi một thao tác mới?")))return;
  const revision=await writer.flush();
  // Native parses the exact persisted form, verifies its original revisions,
  // and queues it atomically with clearing the raw form. Never retry a submit.
  const result=await send({kind:"workbench_submit",expected:revision});
  if(result.kind!=="workbench_queued"||typeof result.revision!=="number"||result.revision!==revision+1)throw Error("INVALID_MANAGED_REPLY");
  attach({...current.current!,form:null},result.revision);
  await refreshOutbox();setNotice("Đã mã hóa và lưu bản nháp vào hàng chờ trên máy.");
 });
 const openStatus=async(status:Awaited<ReturnType<typeof managedCandidate.resume>>)=>{
  if(status.kind!=="status"||!Array.isArray(status.layers)||status.layers.length<1||status.layers.length>8||
    !Number.isSafeInteger(status.lease_remaining_ms)||status.lease_remaining_ms<=0||status.lease_remaining_ms>300000)throw Error("INVALID_MANAGED_REPLY");
  setLayers(status.layers);setCanEdit(status.can_edit===true);setLeaseRemaining(status.lease_remaining_ms);
  const reply=await send({kind:"workbench_get"});
  if(reply.kind!=="workbench"||typeof reply.revision!=="number"||!Number.isSafeInteger(reply.revision)||reply.revision<0||typeof reply.stale!=="boolean")throw Error("INVALID_MANAGED_REPLY");
  const saved=reply as unknown as ManagedWorkbenchRecord;
  if(saved.state){
   if(!status.layers.includes(saved.state.layer)||saved.state.version!==1)throw Error("INVALID_MANAGED_REPLY");
   await readLayer(saved.state.layer,saved.state.selected_feature);
   attach(saved.state,saved.revision);setStale(saved.stale);
  }else{
   const p=await readLayer(status.layers[0],null);
   attach(null,saved.revision);change(cleanState(status.layers[0],p,initialViewport));setStale(false);
   await writer.flush();
  }
  await refreshOutbox();await refreshRecovery();
  attachReplacement(await send({kind:"recovery_draft_get"}));await refreshStatus();
  // Each native session starts in manual sync; keep the user's choice across renewal.
  if(autoSyncOn.current)await send({kind:"configure_sync",enabled:true,allow_upload:status.can_edit===true});
 };
 const reopen=()=>execute(async()=>openStatus(await managedCandidate.resume()));
 const renew=()=>execute(()=>renewNow());
 // Apply pending deltas first: our own acknowledged changesets then carry queued intents forward instead of
 // the fresh snapshot flagging them as conflicts.
 const autoRenew=()=>execute(async()=>{
  if(replacementDraft||saveStatus==="failed")return;
  await writer.flush();
  for(let page=0;page<20&&await syncCurrent();page++);
  await renewNow();
 });
 const renewNow=async()=>{
  const revision=await writer.flush();await replacementWriter.flush();
  try{
   const result=await send({kind:"renew",expected:revision});
   await openStatus(result as Awaited<ReturnType<typeof managedCandidate.resume>>);
   setNotice("Đã gia hạn quyền native. Bản nhập dở và hàng chờ được giữ nguyên.");
  }catch(e){
   const detail=String(e);
   if(detail.includes("MANAGED_OFFLINE")){
    // The native GET preflight did not consume the refresh token.
    setNotice("Mất kết nối máy chủ. Phiên offline cũ vẫn có hiệu lực trong thời hạn còn lại.");
   }else{
    const next=await refreshStatus().catch(()=>null);
    if(!next?.connected){
     // All form edits were durable before attempting rotation. Do not
     // continue showing protected data from a now-invalid generation.
     attach(null,0);setLayers([]);setPins(null);setFeatures([]);setSelected(null);
     setOutbox([]);setRecovered([]);setRecoveryMore(false);setRecoveryReview("");clearReplacement();setCanEdit(false);setLeaseRemaining(null);setStale(false);
     if(!next)setState(null);
     setNotice("Phiên đã khóa. Dữ liệu đã lưu vẫn nằm trong kho mã hóa; không tạo kho mới.");
    }
   }
   throw e;
  }
 };

 const enroll=()=>execute(async()=>{
  if((!state?.enrollment_available&&!state?.recovery_available)||state.authorization_status!=="callback_validated")return;
  const recovering=state.recovery_available;
  if(!(await uiConfirm(recovering?"Xác thực lại bằng đúng tài khoản đã tạo kho. Hàng chờ phiên cũ được bảo toàn để đối soát, không tự gửi lại.":"Tạo kho offline đầu tiên cho dự án đã cấu hình? Bản thử nghiệm không thay thế bất kỳ kho dữ liệu cũ nào.")))return;
  try{await openStatus(await managedCandidate.completeEnrollment());setNotice(recovering?"Đã xác thực lại đúng tài khoản và mở kho cũ. Xem các thao tác phiên trước trong mục phục hồi.":"Đã xác minh gói dữ liệu có chữ ký và mở kho native.")}
  finally{await refreshStatus();}
 });
 const disconnect=(lock:boolean)=>execute(async()=>{
  // Both independent checkpoints must be durable before closing.
  await writer.flush();await replacementWriter.flush();
  await send({kind:lock?"lock":"close"});
  attach(null,0);setLayers([]);setPins(null);setFeatures([]);setSelected(null);setOutbox([]);setRecovered([]);setRecoveryMore(false);setRecoveryReview("");clearReplacement();setCanEdit(false);setLeaseRemaining(null);setStale(false);await refreshStatus();
 });
 // Refresh the view from the signed local snapshot and its stale-form flag,
 // never clear/rebase an incomplete raw form implicitly.
 const refreshView=async()=>{
  const active=current.current;
  if(!active)return;
  const nextPins=await readLayer(active.layer,active.selected_feature);
  const record=await send({kind:"workbench_get"});
  if(record.kind!=="workbench"||typeof record.stale!=="boolean")throw Error("INVALID_MANAGED_REPLY");
  if(active.form)setStale(record.stale);
  else{
   const selectedId=active.selected_feature;
   const exists=selectedId?await send({kind:"feature",layer:active.layer,feature:selectedId}):null;
   const next=cleanState(active.layer,nextPins,active.viewport,exists?.feature?selectedId:null);
   change(next);await writer.flush();setStale(false);
  }
 };
 const syncCurrent=async()=>{
  const result=await send({kind:"pull"});
  if(result.kind!=="pulled"||typeof result.has_more!=="boolean")throw Error("INVALID_MANAGED_REPLY");
  await refreshView();
  if(result.has_more)setNotice("Còn trang dữ liệu chưa tải; tiếp tục đồng bộ trước khi gửi.");
  return result.has_more;
 };
 // Opt-in background sync: native decides when a tick is due and what it may do (pull, reconcile a
 // receipt, and upload only with edit rights). Uncertain intents are never resent automatically.
 const toggleAutoSync=(enabled:boolean)=>execute(async()=>{
  const reply=await send({kind:"configure_sync",enabled,allow_upload:enabled&&canEdit});
  if(reply.kind!=="connection")throw Error("INVALID_MANAGED_REPLY");
  autoSyncOn.current=enabled;setAutoSync(enabled);
 });
 const afterSync=async()=>{await refreshView();await refreshOutbox()};
 const pullNow=()=>execute(async()=>{
  if(replacementDraft)throw Error("Hoàn tất hoặc hủy phần soạn bản thay thế trước khi làm mới revision.");
  await writer.flush();
  if(!await syncCurrent())setNotice("Đã cập nhật dữ liệu từ máy chủ.");
  await refreshOutbox();await refreshRecovery();
 });
 const submitOperation=(operation:string,recovering:boolean)=>execute(async()=>{
  if(replacementDraft)throw Error("Hoàn tất hoặc hủy phần soạn bản thay thế trước khi đồng bộ.");
  if(!recovering&&(!canEdit||!(await uiConfirm("Gửi đúng thao tác đã lưu lên máy chủ? Nếu mất phản hồi, hệ thống chỉ đối soát biên nhận, không gửi lại."))))return;
  await writer.flush();
  try{
   const result=await send({kind:recovering?"recover":"send",operation});
   if(result.kind!=="done")throw Error("INVALID_MANAGED_REPLY");
   await syncCurrent();
   setNotice(recovering?"Đã xác nhận biên nhận của thao tác.":"Máy chủ đã xác nhận thao tác.");
  }catch(e){
   if(String(e).includes("MANAGED_UNKNOWN"))setNotice("Chưa xác định kết quả. Không tự gửi lại: kiểm tra biên nhận, hoặc chủ động gửi lại đúng thao tác (cùng mã).");
   throw e;
  }finally{
   await refreshStatus().catch(()=>null);
   await refreshOutbox().catch(()=>{});
  }
 });
 const review=(operation:string)=>execute(async()=>{
  const result=await send({kind:"inspect",operation});
  const intent=result.intent as {edits?:Array<{properties?:Record<string,unknown>;geometry?:GeoJSON.Geometry}>}|undefined;
  if(!intent?.edits?.length)throw Error("MANAGED_DRAFT_NOT_FOUND");
  setNotice("Bản nháp đã lưu: "+JSON.stringify(intent.edits[0]).slice(0,500));
 });
 // Same stored bytes under the same operation ID: the server replays a landed commit instead of applying it twice.
 const resend=(operation:string)=>execute(async()=>{
  if(replacementDraft)throw Error("Hoàn tất hoặc hủy phần soạn bản thay thế trước khi đồng bộ.");
  if(!canEdit||!(await uiConfirm("Gửi lại đúng thao tác này với cùng mã? Nếu lần trước đã tới máy chủ, máy chủ chỉ trả lại biên nhận cũ, không ghi lần hai.")))return;
  await writer.flush();
  try{
   const result=await send({kind:"resend",operation});
   if(result.kind!=="done")throw Error("INVALID_MANAGED_REPLY");
   await syncCurrent();
   setNotice("Máy chủ đã xác nhận thao tác.");
  }finally{
   await refreshStatus().catch(()=>null);
   await refreshOutbox().catch(()=>{});
  }
 });
 const discardConflict=(operation:string)=>execute(async()=>{
  if(!(await uiConfirm("Bỏ thao tác xung đột này? Nội dung vẫn nằm trong kho mã hóa nhưng sẽ không được gửi.")))return;
  const result=await send({kind:"discard",operation});
  if(result.kind!=="done")throw Error("INVALID_MANAGED_REPLY");
  await refreshOutbox();
 });
 // Re-apply the reviewed edits on the current revision under a new operation ID; the old one stays for audit.
 const reapplyConflict=(operation:string)=>execute(async()=>{
  if(!canEdit||replacementDraft)return;
  const result=await send({kind:"inspect",operation});
  const intent=result.intent as {source?:unknown;edits?:ManagedIntent["edits"]}|undefined;
  if(result.kind!=="intent"||typeof intent?.source!=="string"||!Array.isArray(intent.edits)||!intent.edits.length)throw Error("INVALID_MANAGED_REPLY");
  let target:{layer:string;pins:LayerPins}|null=null;
  for(const layer of layers){
   const p=await send({kind:"layer_pins",layer});
   if(typeof p.source==="string"&&p.source===intent.source&&typeof p.content_revision==="string"&&typeof p.schema_revision==="string"){
    target={layer,pins:{source:p.source,content_revision:p.content_revision,schema_revision:p.schema_revision}};break;
   }
  }
  if(!target)throw Error("MANAGED_DRAFT_NOT_FOUND");
  if(!(await uiConfirm("Dữ liệu trên máy chủ đã thay đổi. Áp dụng lại đúng các sửa đổi này lên bản mới nhất? Các trường được sửa sẽ ghi đè giá trị mới.\n\n"+JSON.stringify(intent.edits).slice(0,600))))return;
  const reply=await send({kind:"replace_conflict",operation,replacement:{operation:crypto.randomUUID(),layer:target.layer,
   base_content_revision:target.pins.content_revision,base_schema_revision:target.pins.schema_revision,edits:intent.edits}});
  if(reply.kind!=="queued")throw Error("INVALID_MANAGED_REPLY");
  await refreshOutbox();setNotice("Đã tạo thao tác thay thế trên dữ liệu mới nhất; chưa gửi lên máy chủ.");
 });
 latest.current={autoRenew,afterSync};
 const selectedId=workspace?.selected_feature??null;
 const raw=workspace?.form??originalForm(selected);
 return <section aria-label="Phiên quản lý bản đồ native thử nghiệm" style={{marginTop:12}}>
  <h3>Kho dữ liệu bảo vệ · Thử nghiệm</h3>
  <p>Truy cập do Windows và tiến trình native kiểm soát. Không đồng nghĩa Studio đã được bật cloud. Chỉ dùng dữ liệu thử nghiệm.</p>
  {!state?<p role="status">Đang kiểm tra host…</p>:!state.candidate_enabled?
   <p>Chưa bật trên bản phát hành; cần EXE được pin hash và phiên đã cấp quyền.</p>:<>
    <p>{state.connected?"Đang mở phiên bảo vệ":state.enrolled?"Đã tìm thấy phiên native":"Chưa cấp quyền trên máy này"}</p>
    {state.authorization_status==="waiting_for_browser"&&<p role="status">Đang chờ mã một lần từ trình duyệt Windows.</p>}
    {state.project_id&&<p>Dự án được ghim: {state.project_id} · {state.request_edit?"Đọc và sửa (máy chủ kiểm tra quyền)":"Chỉ đọc"}</p>}
    {!state.enrollment_available&&!state.recovery_available&&!state.connected&&state.native_login_configured&&<p>Phát hiện kho cũ hoặc trạng thái chưa hoàn tất. Không cấp quyền mới để tránh làm mất bản nháp.</p>}
    {state.authorization_status==="callback_validated"&&<p role="status">Callback PKCE đã xác minh. Chọn cấp quyền dữ liệu để đổi mã và kiểm tra gói có chữ ký.</p>}
    <div style={{display:"flex",gap:8,flexWrap:"wrap"}}>
     {!state.connected?<><button disabled={!state.enrolled||busy} onClick={()=>void reopen()}>Mở lại phiên native</button>
      {state.native_login_configured&&(state.enrollment_available||state.recovery_available)&&<button disabled={busy||state.authorization_status==="waiting_for_browser"} onClick={()=>void execute(async()=>{
        await managedCandidate.beginLogin();await refreshStatus();
        setNotice("Đã mở trình duyệt hệ thống. Xác minh callback trước khi tạo phiên bảo vệ.");
      })}>{state.recovery_available?"Đăng nhập lại để khôi phục kho cũ":"Thử cấp quyền qua trình duyệt Windows"}</button>}
      {state.authorization_status==="callback_validated"&&(state.enrollment_available||state.recovery_available)&&<button disabled={busy} onClick={()=>void enroll()}>{state.recovery_available?"Xác thực và phục hồi":"Cấp quyền và mở kho offline"}</button>}
      {state.authorization_status!=="not_authorized"&&<button disabled={busy} onClick={()=>void execute(async()=>{
        await managedCandidate.cancelLogin();await refreshStatus();
      })}>Hủy xác thực</button>}
     </>:<>
      <button disabled={busy||saveStatus==="failed"} onClick={()=>void renew()}>Gia hạn phiên trực tuyến</button>
      <button disabled={busy} onClick={()=>void execute(refreshOutbox)}>Làm mới hàng chờ</button>
      <button disabled={busy||saveStatus==="failed"||!!replacementDraft} onClick={()=>void pullNow()}>Đồng bộ dữ liệu mới</button>
      <button disabled={busy} onClick={()=>void disconnect(false)}>Đóng phiên</button>
      <button disabled={busy} onClick={()=>void disconnect(true)}>Khóa phiên</button>
      <label><input type="checkbox" checked={autoSync} disabled={busy} onChange={e=>void toggleAutoSync(e.target.checked)}/> Tự động đồng bộ{canEdit?" (nhận và gửi thao tác đã lưu)":" (chỉ nhận)"}</label>
     </>}
    </div>
    {state.connected&&leaseRemaining!==null&&<p aria-label="Thời hạn quyền offline">Quyền offline còn khoảng {Math.ceil(leaseRemaining/1000)} giây (native xác nhận).</p>}
    {state.connected&&workspace&&<p aria-label="Trạng thái lưu Workbench" role="status">{saveStatus==="saving"?"Đang lưu trạng thái trên thiết bị…":saveStatus==="saved"?"Đã lưu trạng thái Workbench trên thiết bị":saveStatus==="failed"?"Chưa xác nhận lưu trạng thái. Giữ ứng dụng mở để bảo toàn phần đang nhập.":"Chưa có trạng thái"}</p>}
    {state.connected&&stale&&<p role="alert">Phiên dữ liệu đã thay đổi. Giữ nguyên bản nhập dở, không tự đổi revision hoặc gửi lên máy chủ. Hãy kiểm tra rồi bỏ bản nhập dở nếu muốn bắt đầu lại.</p>}
    {state.connected&&!!layers.length&&<div style={{display:"flex",gap:8,flexWrap:"wrap",marginTop:8}}>{layers.map((layer,i)=>
      <button key={layer} disabled={busy} aria-pressed={workspace?.layer===layer} onClick={()=>void loadLayer(layer)}>Lớp {i+1}</button>)}</div>}
    {state.connected&&workspace&&<div style={{display:"grid",gridTemplateColumns:"minmax(180px,1fr) minmax(220px,1fr)",gap:10,marginTop:12}}>
     <div><MapPreview features={features} viewport={workspace.viewport} onViewport={onViewport} disabled={busy} onSelect={id=>{const f=features.find(f=>f.feature_id===id);if(f)choose(f)}}/>
      <p>{features.length} đối tượng (trang đầu và đối tượng đã chọn)</p>
      <div style={{maxHeight:170,overflowY:"auto"}}>{features.map(f=><button key={f.feature_id} style={{display:"block",width:"100%",textAlign:"left"}} aria-pressed={selectedId===f.feature_id} disabled={busy} onClick={()=>choose(f)}>{f.feature_id}</button>)}</div>
     </div>
     <div><strong>Thuộc tính đối tượng</strong>
      {selectedId?<><p>{selectedId}</p><textarea value={raw.attributes} disabled={busy||!canEdit} onChange={e=>editRaw("attributes",e.target.value)} rows={6} style={{width:"100%"}} aria-label="Thuộc tính JSON"/>
       {(selected?.geometry.type==="Point"||!!raw.longitude||!!raw.latitude)&&<div style={{display:"flex",gap:6}}><label>Kinh độ <input inputMode="decimal" value={raw.longitude} disabled={busy||!canEdit} onChange={e=>editRaw("longitude",e.target.value)}/></label><label>Vĩ độ <input inputMode="decimal" value={raw.latitude} disabled={busy||!canEdit} onChange={e=>editRaw("latitude",e.target.value)}/></label></div>}
       <button disabled={busy||!canEdit||!workspace.form||stale||saveStatus==="failed"} onClick={()=>void queue()}>Lưu nháp mã hóa</button>
       {workspace.form&&<button disabled={busy||saveStatus==="failed"} onClick={()=>void discardRaw()}>Bỏ phần nhập dở</button>}</>:<p>Chọn một đối tượng để sửa thuộc tính.</p>}
     </div>
    </div>}
    {state.connected&&recovered.length>0&&<section aria-label="Phục hồi thao tác phiên trước" style={{marginTop:12}}>
     <strong>Thao tác phiên trước · đối soát và phục hồi có xác nhận</strong>
     <p>Không tự chuyển mã phiên hoặc gửi lại. Các nguồn có thao tác chưa xác định kết quả vẫn bị chặn gửi cho đến khi đối soát an toàn với máy chủ.</p>
     {recovered.map(item=><div key={item.operation_id} style={{display:"flex",gap:6,alignItems:"center",marginTop:4}}>
       <button disabled={busy} onClick={()=>void inspectRecovery(item.operation_id)}>{item.operation_id.slice(-12)} · {item.state}</button>
       {["unknown","queued","conflict"].includes(item.state)&&<button disabled={busy||saveStatus==="failed"} onClick={()=>void reconcileRecovery(item.operation_id)}>Đối soát biên nhận</button>}
       {["unknown","queued","conflict"].includes(item.state)&&<button disabled={busy||!canEdit||saveStatus==="failed"} onClick={()=>void prepareRecovery(item.operation_id)}>Khóa phiên cũ và xác minh</button>}
       {item.state==="not_applied"&&<button disabled={busy||!canEdit||saveStatus==="failed"} onClick={()=>void beginReplacement(item.operation_id)}>Soạn bản thay thế</button>}
     </div>)}
     {recoveryMore&&<button disabled={busy} onClick={()=>void execute(()=>refreshRecovery(true))}>Xem thêm</button>}
     {recoveryReview&&<textarea aria-label="Nội dung thao tác phiên trước" rows={8} readOnly value={recoveryReview} style={{width:"100%"}}/>}
     {replacementDraft&&<section aria-label="Đối chiếu bản thay thế" style={{marginTop:8,border:"1px solid var(--studio-border, #b4bbc3)",padding:8,borderRadius:5}}>
      <p>Phiên cũ đã khóa. Nội dung đang soạn tự lưu trong kho mã hóa, nhưng chưa tạo thao tác. Phải xác nhận lại sau khi mở lại hoặc cập nhật đối chiếu.</p>
      <p role="status" aria-label="Trạng thái lưu bản thay thế">{replacementSaveStatus==="saving"?"Đang lưu bản thay thế…":replacementSaveStatus==="saved"?"Đã lưu bản thay thế trên thiết bị":replacementSaveStatus==="failed"?"Chưa xác nhận lưu bản thay thế. Giữ ứng dụng mở.":"Chưa có bản thay thế"}</p>
      {replacementDraft.stale&&<p role="alert">Revision đã thay đổi. Nội dung đang soạn vẫn được giữ; cập nhật đối chiếu trước khi lưu vào hàng chờ.</p>}
      <button disabled={busy||!canEdit||replacementSaveStatus==="failed"} onClick={()=>void recheckReplacement()}>Cập nhật đối chiếu</button>
      <div style={{display:"grid",gridTemplateColumns:"repeat(2,minmax(0,1fr))",gap:8}}>
       <label>Thao tác gốc<textarea readOnly value={replacementDraft.original} rows={8} style={{width:"100%"}}/></label>
       <label>Dữ liệu hiện tại<textarea readOnly value={replacementDraft.current} rows={8} style={{width:"100%"}}/></label>
      </div>
      <label>Nội dung thay thế<textarea aria-label="Nội dung thay thế" disabled={busy} rows={8} style={{width:"100%"}} value={replacementDraft.edits} onChange={e=>updateReplacement(e.target.value)}/></label>
      <label style={{display:"block"}}><input type="checkbox" checked={replacementDraft.reviewed} disabled={busy||replacementDraft.stale||replacementSaveStatus==="failed"} onChange={e=>setReplacementDraft(d=>d?{...d,reviewed:e.target.checked}:d)}/> Tôi đã đối chiếu dữ liệu hiện tại và đồng ý tạo thao tác mới.</label>
      <button disabled={busy||!replacementDraft.reviewed||replacementDraft.stale||!canEdit||saveStatus==="failed"||replacementSaveStatus==="failed"} onClick={()=>void saveReplacement()}>Lưu bản thay thế vào hàng chờ</button>
      <button disabled={busy||replacementSaveStatus==="failed"} onClick={()=>void discardReplacement()}>Hủy soạn</button>
     </section>}
    </section>}
    {state.connected&&outbox.length>0&&<section aria-label="Thao tác chờ đồng bộ" style={{marginTop:8}}><strong>Thao tác chờ đồng bộ</strong>{outbox.map(item=><div key={item.operation} style={{display:"flex",gap:6,marginTop:4,alignItems:"center"}}>
     <button onClick={()=>void review(item.operation)} disabled={busy}>{item.operation.slice(0,8)} · {item.state}</button>
     {item.state==="queued"&&<button disabled={busy||!canEdit||saveStatus==="failed"||!!replacementDraft} onClick={()=>void submitOperation(item.operation,false)}>Gửi thao tác</button>}
     {item.state==="unknown"&&<button disabled={busy||saveStatus==="failed"||!!replacementDraft} onClick={()=>void submitOperation(item.operation,true)}>Kiểm tra biên nhận</button>}
     {item.state==="unknown"&&<button disabled={busy||!canEdit||saveStatus==="failed"||!!replacementDraft} onClick={()=>void resend(item.operation)}>Gửi lại đúng thao tác</button>}
     {item.state==="conflict"&&<button disabled={busy||!canEdit||!!replacementDraft} onClick={()=>void reapplyConflict(item.operation)}>Áp dụng lại trên dữ liệu mới</button>}
     {item.state==="conflict"&&<button disabled={busy} onClick={()=>void discardConflict(item.operation)}>Bỏ thao tác</button>}
    </div>)}</section>}
   </>}
  {notice&&<p role="status">{notice}</p>}{error&&<p role="alert">{error}</p>}
 </section>;
}
