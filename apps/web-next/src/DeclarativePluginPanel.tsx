import {PluginEtlImport} from "./PluginEtlImport";
import {parseLineImportReview,parseEtlReview,type EtlReview} from "./plugin-etl-import";
import {sketchReview,sketchHistoryRequest,type SketchReview} from "./plugin-precision-sketch";
import {parseWarpGrid,encodeWarpTiff,type WarpGrid} from "./plugin-warp-raster";
import {parseKrigingGrid,encodeKrigingTiff,type KrigingGrid} from "./plugin-kriging-raster";
import {repairDraft,repairRuntimeIdentity,type RepairDraft} from "./plugin-repair-review";
import {verifyEditReceipt} from "./edit-transaction";
import React,{useEffect,useRef,useState} from "react";
import {commitChangeset,getPluginV2Runtime,invokePluginV2,confirmPluginProcessing,setPluginV2Grant,loadCsrfToken,type ApiClient,type PluginV2Runtime,type PluginV2Widget,type PluginProcessingProposal} from "@openvietgis/client-sdk";

export function DeclarativePluginPanel({client,org,project,manifest,canManage,onClose,onOpenGeoreference}:{client:ApiClient;org:string;project:string;manifest:string;canManage:boolean;onClose:()=>void;onOpenGeoreference?:()=>boolean}){
 const [runtime,setRuntime]=useState<PluginV2Runtime|null>(null),[values,setValues]=useState<Record<string,string>>({}),[output,setOutput]=useState(""),[error,setError]=useState(""),[busy,setBusy]=useState(false);
 const [etl,setEtl]=useState<{review:EtlReview;identity:string;receipt:string;raw:string}|null>(null);
 const [sketch,setSketch]=useState<SketchReview|null>(null);
 const [warp,setWarp]=useState<WarpGrid|null>(null);
 const [raster,setRaster]=useState<KrigingGrid|null>(null);
 const [routeExport,setRouteExport]=useState<string|null>(null);
 const [proposal,setProposal]=useState<PluginProcessingProposal|null>(null);
 const [repair,setRepair]=useState<RepairDraft|null>(null),[repairAck,setRepairAck]=useState(false);
 const active=useRef<AbortController|null>(null),flight=useRef(false),generation=useRef(0),runtimeIdentity=useRef("");
 useEffect(()=>{
  const ctrl=new AbortController();active.current=ctrl;setRuntime(null);setProposal(null);setRepair(null);setRepairAck(false);setValues({});setOutput("");setRouteExport(null);setRaster(null);setWarp(null);setSketch(null);setEtl(null);setError("");setBusy(false);flight.current=false;runtimeIdentity.current="";
  const refresh=()=>{if(flight.current)return;const revision=++generation.current;void getPluginV2Runtime(client,org,project,manifest,ctrl.signal).then(r=>{if(!ctrl.signal.aborted&&!flight.current&&revision===generation.current){const identity=repairRuntimeIdentity(r);if(runtimeIdentity.current!==identity||!r.granted){setOutput("");setRouteExport(null);setRaster(null);setWarp(null);setSketch(null);setEtl(null);setProposal(null);setRepair(null);setRepairAck(false)}runtimeIdentity.current=identity;setRuntime(r);setError("")}}).catch(()=>{if(!ctrl.signal.aborted&&!flight.current&&revision===generation.current){setRuntime(null);setProposal(null);setRepair(null);setRepairAck(false);setOutput("");setRouteExport(null);setRaster(null);setWarp(null);setSketch(null);setEtl(null);setError("Plugin khai báo chưa được bật hoặc không còn đủ quyền.")}})};
  refresh();const timer=window.setInterval(refresh,15000);
  return()=>{window.clearInterval(timer);ctrl.abort();active.current=null};
 },[client,org,project,manifest]);
 const execute=async(actionId:string,requestOverride?:string)=>{
  const ctrl=active.current;if(!runtime||!runtime.granted||!ctrl||ctrl.signal.aborted||flight.current)return;
  const action=runtime.document.actions.find(a=>a.id===actionId);
  if(!action||action.consent!=="read")return;
  const input:Record<string,unknown>=Object.create(null) as Record<string,unknown>;
  for(const [key,field] of Object.entries(action.input)){
   const value=key==="request"&&requestOverride!==undefined?requestOverride:Object.hasOwn(values,key)?values[key]:undefined;
   if(value===undefined||value===""){if(field.required){setError("Vui lòng nhập "+key);return}continue}
   if(field.kind==="text")input[key]=value;
   else if(field.kind==="boolean"){if(value!=="true"&&value!=="false"){setError("Giá trị boolean không hợp lệ");return}input[key]=value==="true"}
   else {const n=Number(value);if(!Number.isFinite(n)||(field.kind==="integer"&&!Number.isSafeInteger(n))){setError("Giá trị số không hợp lệ");return}input[key]=n}
  }
  ++generation.current;flight.current=true;setBusy(true);setError("");setOutput("");setRouteExport(null);setRaster(null);setWarp(null);setSketch(null);setEtl(null);setProposal(null);setRepair(null);setRepairAck(false);
  try{
   await loadCsrfToken(client);if(ctrl.signal.aborted)return;
   const result=await invokePluginV2(client,org,project,runtime,actionId,input,crypto.randomUUID(),ctrl.signal);
   if(!ctrl.signal.aborted){
    setOutput(JSON.stringify(result.output,null,2));
    if(requestOverride!==undefined)setValues(old=>({...old,request:requestOverride}));
    if(action.command_id==="gis_professional_preview"&&result.command_id===action.command_id){setRaster(parseKrigingGrid(result.output));setWarp(parseWarpGrid(result.output));if(typeof input.request==="string")setSketch(sketchReview(result.output,input.request,actionId));if(typeof input.request==="string"){const review=parseEtlReview(result.output)??parseLineImportReview((result.output as {import_review?:unknown})?.import_review,"precision_sketch");if(review)setEtl({review,identity:repairRuntimeIdentity(runtime),receipt:result.receipt_id,raw:input.request});}}
    if(action.command_id==="gis_network_preview"&&result.command_id===action.command_id){
     if(typeof input.request==="string"){
      const r=result.output as {import_review?:unknown;source_id?:string;content_revision?:string;schema_revision?:string};
      const review=parseLineImportReview(r?.import_review,"network_route");
      if(review){
       const p=JSON.parse(review.geojson).features[0].properties,request=JSON.parse(input.request);
       if(p.source_id==="pin:"+r.source_id&&p.source_revision==="pin:"+r.content_revision&&p.source_schema_revision==="pin:"+r.schema_revision&&request.operation==="network_layer"&&request.primary?.content_revision===r.content_revision&&request.primary?.schema_revision===r.schema_revision)
        setEtl({review,identity:repairRuntimeIdentity(runtime),receipt:result.receipt_id,raw:input.request});
      }
     }
     const v=result.output as {result?:{reachable?:boolean;export_geojson?:{type?:string;features?:unknown[]}}};
     const g=v?.result?.export_geojson;
     if(v?.result?.reachable===true&&g?.type==="FeatureCollection"&&Array.isArray(g.features)&&g.features.length===1)setRouteExport(JSON.stringify(g,null,2));
    }

    if(action.command_id==="gis_repair_preview"&&result.command_id===action.command_id&&typeof input.request==="string"){
     setRepair(repairDraft(result.output,input.request,result.receipt_id,crypto.randomUUID(),runtime));
    }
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
  ++generation.current;flight.current=true;setBusy(true);setError("");setOutput("");setRouteExport(null);setRaster(null);setWarp(null);setSketch(null);setEtl(null);setProposal(null);setRepair(null);setRepairAck(false);
  try{await loadCsrfToken(client);if(ctrl.signal.aborted)return;
   const result=await setPluginV2Grant(client,org,project,runtime,enabled,ctrl.signal);
   if(!ctrl.signal.aborted){runtimeIdentity.current=repairRuntimeIdentity({...runtime,grant_revision:result.grant_revision});setRuntime({...runtime,granted:result.granted,grant_revision:result.grant_revision})}
  }catch{if(!ctrl.signal.aborted)setError("Không thể cập nhật quyền. Hãy mở lại plugin.")}
  finally{if(!ctrl.signal.aborted){flight.current=false;setBusy(false)}}
 };
 const confirm=async()=>{
  const ctrl=active.current;if(!canManage||!runtime?.granted||!proposal||!ctrl||ctrl.signal.aborted||flight.current)return;
  ++generation.current;flight.current=true;setBusy(true);setError("");
  try{await loadCsrfToken(client);if(ctrl.signal.aborted)return;
   const result=await confirmPluginProcessing(client,org,project,runtime,proposal,ctrl.signal);
   if(!ctrl.signal.aborted){setProposal(null);setRepair(null);setRepairAck(false);setOutput("Job "+result.job.id+" · "+result.job.status+". Mở công cụ Processing của Core để chạy hoặc hủy.")}
  }catch{if(!ctrl.signal.aborted)setError("Không thể xác nhận. Đề xuất có thể hết hạn hoặc dữ liệu đã đổi.")}
  finally{if(!ctrl.signal.aborted){flight.current=false;setBusy(false)}}
 };
 // A user-owned Core edit, not a plugin mutation command. No property edits
 // or arbitrary operation types are accepted from the plugin result.
 const confirmRepair=async()=>{
  const ctrl=active.current,d=repair;
  if(!canManage||!runtime?.granted||!d||!repairAck||!ctrl||ctrl.signal.aborted||flight.current)return;
  ++generation.current;flight.current=true;setBusy(true);setError("");
  try{
   const current=await getPluginV2Runtime(client,org,project,manifest,ctrl.signal);
   if(ctrl.signal.aborted)return;
   if(!current.granted||repairRuntimeIdentity(current)!==d.runtimeIdentity)throw Error("stale repair");
   const csrf=await loadCsrfToken(client);if(ctrl.signal.aborted)return;
   const receipt=verifyEditReceipt(await commitChangeset(client,org,project,d.sourceId,d.body,csrf),d.sourceId,d.body);
   if(!ctrl.signal.aborted){setRepair(null);setRepairAck(false);setOutput("Đã lưu changeset "+receipt.id+". Bản gốc được ghi trong lịch sử. Core không cho khôi phục trực tiếp hình học gốc không hợp lệ.");}
  }catch{if(!ctrl.signal.aborted)setError("Chưa xác nhận kết quả lưu. Kiểm tra lịch sử changeset; nếu thử lại, giữ nguyên yêu cầu này. Dữ liệu hoặc quyền có thể đã thay đổi.")}
  finally{if(!ctrl.signal.aborted){flight.current=false;setBusy(false)}}
 };
 const historySketch=(kind:"undo"|"redo")=>{
  if(!sketch||busy||!runtime?.granted)return;
  const raw=sketchHistoryRequest(sketch,values.request??"",kind);if(raw!==null)void execute(sketch.actionId,raw);
 };
 const exportSketch=()=>{
  if(!sketch?.exportGeojson||!runtime?.granted||busy||values.request!==sketch.raw)return;
  const url=URL.createObjectURL(new Blob([sketch.exportGeojson],{type:"application/geo+json"}));
  const a=document.createElement("a");a.href=url;a.download="precision-sketch.geojson";a.click();setTimeout(()=>URL.revokeObjectURL(url),1000);
 };
 const openCoreGeoreference=async()=>{
  const ctrl=active.current,r=runtime;
  if(!onOpenGeoreference||!r?.granted||!ctrl||ctrl.signal.aborted||flight.current||!r.document.actions.some(a=>a.command_id==="gis_professional_preview"))return;
  flight.current=true;++generation.current;setBusy(true);setError("");
  try{
   const latest=await getPluginV2Runtime(client,org,project,manifest,ctrl.signal);
   if(ctrl.signal.aborted)return;
   if(!latest.granted||repairRuntimeIdentity(latest)!==repairRuntimeIdentity(r))throw Error("Quyền hoặc phiên bản plugin đã thay đổi.");
   if(!onOpenGeoreference())throw Error("Không thể mở Georeferencer khi GIS đang xử lý hoặc chỉnh sửa.");
  }catch(e){if(!ctrl.signal.aborted)setError(e instanceof Error?e.message:"Không mở được Core Georeferencer.")}
  finally{flight.current=false;if(!ctrl.signal.aborted)setBusy(false)}
 };
 const exportWarp=()=>{
  if(!runtime?.granted||!warp||busy)return;
  try{
   const url=URL.createObjectURL(new Blob([encodeWarpTiff(warp)],{type:"image/tiff"}));
   const a=document.createElement("a");a.href=url;a.download="affine-warp.tif";a.click();setTimeout(()=>URL.revokeObjectURL(url),1000);
  }catch{setError("Không thể tạo GeoTIFF warp.")}
 };
 const exportRaster=(band:"prediction"|"variance")=>{
  if(!runtime?.granted||!raster||busy)return;
  try{
   const url=URL.createObjectURL(new Blob([encodeKrigingTiff(raster,band)],{type:"image/tiff"}));
   const a=document.createElement("a");a.href=url;a.download="kriging-"+band+".tif";a.click();setTimeout(()=>URL.revokeObjectURL(url),1000);
  }catch{setError("Không thể tạo GeoTIFF. Hãy xuất JSON để kiểm tra.")}
 };
 const exportRoute=()=>{
  if(!runtime?.granted||!routeExport)return;
  const url=URL.createObjectURL(new Blob([routeExport],{type:"application/geo+json"}));
  const a=document.createElement("a");a.href=url;a.download="network-route.geojson";a.click();setTimeout(()=>URL.revokeObjectURL(url),1000);
 };
 const exportResult=()=>{
  if(!runtime?.granted||!output)return;
  const url=URL.createObjectURL(new Blob([output],{type:"application/json"}));
  const a=document.createElement("a");a.href=url;a.download="gis-plugin-preview.json";a.click();setTimeout(()=>URL.revokeObjectURL(url),1000);
 };
 const render=(nodes:PluginV2Widget[],depth=1):React.ReactNode=>depth>16?null:nodes.map(node=>{
  switch(node.kind){
   case "text":return <p key={node.id}>{node.text}</p>;
   case "group":return <div key={node.id}>{render(node.children,depth+1)}</div>;
   case "input":return <label key={node.id}>{node.label}{node.field==="request"?<textarea rows={7} maxLength={4096} value={Object.hasOwn(values,node.field)?values[node.field]:""} onChange={e=>setValues(old=>({...old,[node.field]:e.target.value}))}/>:<input maxLength={4096} value={Object.hasOwn(values,node.field)?values[node.field]:""} onChange={e=>setValues(old=>({...old,[node.field]:e.target.value}))}/>}</label>;
   case "button":return <button key={node.id} disabled={busy} onClick={()=>void execute(node.action)}>{node.label}</button>;
   default:return null;
  }
 });
 return <section className="partner-form" aria-label="Plugin khai báo v2"><button onClick={onClose}>Đóng plugin v2</button><p className="live-note">Runtime thử nghiệm · đọc và đề xuất xử lý · không chạy mã tải về.</p>{!runtime&&!error&&<p>Đang xác minh plugin…</p>}{runtime&&<div><p>Quyền thực thi: {runtime.granted?"Đã cấp":"Chưa cấp"}</p><ul>{runtime.permissions.map(p=><li key={p}>{p.endsWith(".map_view")?"Đọc tên lớp, loại hình học, số đối tượng và mã lớp trong dự án":p.endsWith(".repair_preview")?"Đọc một polygon lỗi theo revision và xem trước sửa; lưu qua quyền chỉnh sửa Core riêng":p.endsWith(".network_preview")?"Đọc tuyến đường được phép, tìm đường theo đỉnh chung; không ghi lớp":p.endsWith(".topology_preview")?"Đọc hình học và kiểm tra topology trên lớp được phép trong dự án":p.endsWith(".professional_preview")?"Tính toán xem trước trên dữ liệu nhập; không ghi vào dự án":p.endsWith(".processing_plan")?"Đề xuất job GIS, chỉ quản lý dự án xác nhận mới được xếp hàng":p}</li>)}</ul>{runtime.dependency_lock.length>0&&<details><summary>Phiên bản đã khóa ({runtime.dependency_lock.length})</summary><ul>{runtime.dependency_lock.map(p=><li key={p.key}>{p.key} · {p.version}</li>)}</ul></details>}{canManage&&<button disabled={busy} onClick={()=>void changeGrant(!runtime.granted)}>{runtime.granted?"Thu hồi quyền":"Cấp quyền cho phiên bản này"}</button>}{runtime.granted&&render(runtime.document.widgets)}{onOpenGeoreference&&runtime.granted&&<div><p>Ảnh TIFF thực tế: sử dụng Georeferencer của Core (tối đa 32 MiB, 2 triệu pixel, 16 band; có giới hạn warp). Không tự tải hoặc ghi ảnh.</p><button disabled={busy} onClick={()=>void openCoreGeoreference()}>Mở định vị ảnh TIFF trên bản đồ</button></div>}</div>}{error&&<p role="alert">{error}</p>}{output&&<pre aria-live="polite">{output}</pre>}{etl&&runtime?.granted&&canManage&&<PluginEtlImport key={org+":"+project+":"+etl.receipt} client={client} org={org} project={project} review={etl.review} disabled={busy||values.request!==etl.raw} authorize={async()=>{const ctrl=active.current;if(!ctrl||ctrl.signal.aborted)return false;const r=await getPluginV2Runtime(client,org,project,manifest,ctrl.signal);return !ctrl.signal.aborted&&r.granted&&repairRuntimeIdentity(r)===etl.identity}}/>}{sketch&&runtime?.granted&&<div><p>Bản nháp {sketch.pointCount} đỉnh · chiều dài {sketch.length.toFixed(3)} đơn vị bản đồ. Góc phương vị lưới, không phải khoảng cách thực địa.</p><button disabled={busy||sketchHistoryRequest(sketch,values.request??"","undo")===null} onClick={()=>historySketch("undo")}>Hoàn tác bản nháp</button><button disabled={busy||sketchHistoryRequest(sketch,values.request??"","redo")===null} onClick={()=>historySketch("redo")}>Làm lại bản nháp</button>{sketch.exportGeojson&&<button disabled={busy||values.request!==sketch.raw} onClick={exportSketch}>Xuất đường GeoJSON</button>}<p>Tạo lớp mới qua Core Import sau khi kiểm tra và xác nhận; bản nháp này chưa ghi dữ liệu.</p></div>}{warp&&runtime?.granted&&<div><p>Raster {warp.width} × {warp.height} · EPSG:{warp.crs} · {warp.resampling} · RMSE GCP {warp.rmse.toPrecision(4)} đơn vị bản đồ · {warp.validCells}/{warp.width*warp.height} ô hợp lệ.</p><p>Xuất raster xem trước; không ghi vào lớp nguồn. RMSE GCP không phải sai số kiểm định độc lập.</p><button disabled={busy} onClick={exportWarp}>Xuất GeoTIFF đã định vị</button></div>}{raster&&runtime?.granted&&<div><p>Lưới {raster.width} × {raster.height}, EPSG:{raster.crs}. Phương sai phụ thuộc mô hình; không phải khoảng tin cậy đã hiệu chuẩn. Ô ngoài bao lồi mẫu là ngoại suy.</p><button disabled={busy} onClick={()=>exportRaster("prediction")}>Xuất GeoTIFF dự đoán</button><button disabled={busy} onClick={()=>exportRaster("variance")}>Xuất GeoTIFF phương sai</button></div>}{routeExport&&runtime?.granted&&<div><p>Tuyến WGS84 có thể nhập bằng Core Import thành lớp mới sau khi xác nhận. Chi phí là đơn vị bản đồ, không phải khoảng cách thực địa.</p><button type="button" disabled={busy} onClick={exportRoute}>Xuất tuyến GeoJSON</button></div>}{output.startsWith("{")&&runtime?.granted&&<button type="button" disabled={busy} onClick={exportResult}>Xuất kết quả JSON / Export JSON</button>}{repair&&canManage&&<div className="partner-form"><strong>Xác nhận sửa đối tượng {repair.featureId}</strong><p>Chỉ cập nhật hình học Polygon đơn qua changeset của Core, giữ thuộc tính. Core lưu hình học trước/sau, nhưng không cho revert về polygon vốn không hợp lệ. Hãy xuất bản xem trước nếu cần lưu bản gốc.</p><label><input type="checkbox" checked={repairAck} disabled={busy} onChange={e=>setRepairAck(e.target.checked)}/>Tôi đã kiểm tra hình học và chấp nhận giới hạn khôi phục.</label><button disabled={busy||!repairAck||!runtime?.granted} onClick={()=>void confirmRepair()}>Xác nhận lưu sửa hình học</button></div>}{proposal&&canManage&&<div><p>Đề xuất hết hạn sau 5 phút. Xác nhận sẽ tạo job có thể xuất lớp dữ liệu mới qua Core; chưa chạy thuật toán.</p><button disabled={busy} onClick={()=>void confirm()}>Xác nhận đưa job vào hàng đợi</button><button disabled={busy} onClick={()=>{setProposal(null);setRepair(null);setRepairAck(false);setOutput("")}}>Bỏ đề xuất</button></div>}</section>
}
