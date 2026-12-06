import "./photo-ui.css";
import {useEffect,useRef,useState,useId} from "react";
import PhotoPipeline,{type PhotoStepState} from "./PhotoPipeline";
import {Button} from "@openvietgis/ui-react/compat";
import {desktop,type PhotoDataset,type PhotoProgress,type PhotoRenderProgress,type PhotoRenderReceipt} from "../platform/desktop";
import type {StudioDocumentActivity,StudioDocumentLifecycle} from "./StudioShell";

export default function PhotoWorkspacePanel({handle,selected,onSelect,onActivity,onLifecycle}:{handle:string;onActivity?:(state:StudioDocumentActivity)=>void;onLifecycle?:(api:StudioDocumentLifecycle|null)=>void;selected?:string;onSelect:(id:string|undefined)=>void;expanded?:boolean}){
 const progressId=useId();
 const [loading,setLoading]=useState(true);
 const [referenceMode,setReferenceMode]=useState<boolean|null>(null);
 const [notice,setNotice]=useState("");
 const [elapsed,setElapsed]=useState(0);
 const [busy,setBusy]=useState(false),[error,setError]=useState("");
 const alive=useRef(true),locked=useRef(false);
 const [dataset,setDataset]=useState<PhotoDataset|null>(null),[progress,setProgress]=useState<PhotoProgress|null>(null);
 const request=useRef<string|null>(null);
 const [renders,setRenders]=useState<PhotoRenderReceipt[]>([]),[renderProgress,setRenderProgress]=useState<PhotoRenderProgress|null>(null);
 const [rendering,setRendering]=useState(false);
 const [resultLimit,setResultLimit]=useState(12);
 const [steps,setSteps]=useState<PhotoStepState|null>(null),root=useRef<HTMLElement>(null);
 const [selectedStep,setSelectedStep]=useState<string|null>(null);
 const [pipelineBusy,setPipelineBusy]=useState(false);
 const [draftDirty,setDraftDirty]=useState(false);
 useEffect(()=>{onActivity?.({busy:busy||pipelineBusy,dirty:draftDirty});return()=>onActivity?.({busy:false,dirty:false})},[busy,pipelineBusy,draftDirty,onActivity]);
 useEffect(()=>{
  alive.current=true;let active=true;setLoading(true);setDataset(null);setReferenceMode(null);setNotice("");setError("");setResultLimit(12);setSelectedStep(null);
  void desktop.capabilities().then(c=>{if(active)setReferenceMode(!!c.photo_reference)}).catch(()=>{if(active)setReferenceMode(false)});
  void desktop.photoPreviews(handle).then(v=>{if(active)setRenders(v)}).catch(e=>{if(active)setError(String(e))});
  void desktop.photoDataset(handle).then(d=>{if(active)setDataset(d)}).catch(e=>{if(active)setError(String(e))}).finally(()=>{if(active)setLoading(false)});
  return()=>{active=false;alive.current=false;if(request.current)void desktop.photoCancel(handle,request.current).catch(()=>{})};
 },[handle]);
 const inventory=dataset?.inventory;
 const importError=(code:string)=>({
  PHOTO_INSUFFICIENT_DISK:"Không đủ dung lượng ổ đĩa để lưu bộ ảnh. Hãy giải phóng thêm dung lượng hoặc chọn ít ảnh hơn.",
  PHOTO_DATASET_LIMIT:"Bộ ảnh vượt giới hạn 8 GiB.",
  PHOTO_WINDOWS_PREVIEW_LIMIT:"Bản CPU Preview chỉ hỗ trợ tối đa 250 ảnh.",
  PREVIEW_LIMIT:"Đã đạt giới hạn 256 kết quả bình đồ của dự án. Không tự động xóa kết quả cũ.",
  PREVIEW_CATALOG_LIMIT:"Danh mục kết quả vượt giới hạn an toàn.",
  PHOTO_COUNT_LIMIT:"Cần chọn ít nhất 2 ảnh JPEG hợp lệ.",
  INVALID_PHOTO_HEADER:"Có ảnh JPEG không đọc được.",
  DUPLICATE_PHOTO:"Bộ ảnh có tệp bị trùng.",
  PHOTO_STAGE_FAILED:"Không thể đăng ký bộ ảnh; hãy kiểm tra quyền truy cập và tính toàn vẹn của ảnh gốc.",
  PHOTO_VERIFY_FAILED:"Dữ liệu ảnh đã thay đổi hoặc không thể xác minh. Chưa lưu bộ ảnh.",
  CANCELLED:"Đã hủy nhập ảnh."
 } as Record<string,string>)[code]||code;
 const stage=async()=>{
  if(locked.current||dataset||pipelineBusy||loading)return;
  locked.current=true;setBusy(true);setError("");setNotice("");setElapsed(0);setProgress(null);
  const id=crypto.randomUUID();request.current=id;
  const start=Date.now();
  const timer=setInterval(()=>{setElapsed(Math.floor((Date.now()-start)/1000));void desktop.photoStatus(handle,id).then(p=>{if(alive.current&&request.current===id&&p)setProgress(p)}).catch(()=>{})},500);
  try{const d=await desktop.photoStage(handle,id);if(alive.current&&d){setDataset(d);setNotice(d.referenced?"Đã liên kết ảnh gốc, không sao chép JPEG. Tiếp tục bước 2: Căn chỉnh ảnh.":"Đã kiểm tra và lưu bộ ảnh. Tiếp tục bước 2: Căn chỉnh ảnh.");}else if(alive.current)setNotice("Chưa chọn bộ ảnh.");}
  catch(e){if(alive.current)setError(importError(String(e))+" ("+String(e)+")");}
  finally{clearInterval(timer);request.current=null;locked.current=false;if(alive.current){setBusy(false);setProgress(null);}}
 };
 const exportQuick=async(previewId:string)=>{
  if(locked.current||pipelineBusy)return;
  locked.current=true;setBusy(true);setRendering(true);setError("");setNotice("");
  const id=crypto.randomUUID();request.current=id;
  try{const name=await desktop.photoExportQuick(handle,id,previewId);if(alive.current&&name)setNotice("Đã xuất GeoTIFF và DEM: "+name);}
  catch(e){if(alive.current)setError(String(e));}
  finally{request.current=null;locked.current=false;if(alive.current){setBusy(false);setRendering(false);}}
 };
 const render=async()=>{
  if(locked.current||pipelineBusy)return;
  locked.current=true;setBusy(true);setRendering(true);setError("");setRenderProgress(null);
  const id=crypto.randomUUID();request.current=id;
  const timer=setInterval(()=>{void desktop.photoRenderStatus(handle,id).then(p=>{if(alive.current&&request.current===id&&p)setRenderProgress(p)}).catch(()=>{})},400);
  try{const r=await desktop.photoRenderPrepared(handle,id);if(alive.current&&r)setRenders(v=>[...v,r]);}
  catch(e){if(alive.current)setError(String(e));}
  finally{clearInterval(timer);request.current=null;locked.current=false;if(alive.current){setBusy(false);setRendering(false);setRenderProgress(null);}}
 };
 // Step bar: one row per stage of the Flycam workflow, state from the dataset, receipts and host capabilities.
 const reason=(ok:boolean|null|undefined,unsupported:string)=>ok===false?unsupported:"";
 const bar:{id:string;label:string;done:boolean;blocked:string}[]=[
  {id:"source",label:"Ảnh nguồn",done:!!dataset,blocked:""},
  {id:"align",label:"Căn chỉnh",done:!!steps?.aligned,blocked:!dataset?"Cần ảnh nguồn":reason(steps?.sparse,"Máy này chưa hỗ trợ căn chỉnh")},
  {id:"locate",label:"Định vị · GCP",done:!!steps?.located||renders.some(r=>!!r.quick),blocked:!steps?.aligned?"Cần căn chỉnh ảnh":""},
  {id:"surface",label:"Bề mặt · DSM",done:!!steps?.products,blocked:!steps?.aligned?"Cần căn chỉnh ảnh":reason(steps?.dense,"Máy này chưa hỗ trợ dựng bề mặt")},
  {id:"products",label:"Sản phẩm",done:!!steps?.products||renders.length>0,blocked:steps?.products||renders.length?"":"Chưa có sản phẩm"},
 ];
 const next=bar.find(x=>!x.done&&!x.blocked)?.id;
 const activeStep=selectedStep??next??"products";
 const go=(id:string)=>{setSelectedStep(id);const target=id==="products"&&!steps?.products&&renders.length?"quick-results":id;root.current?.querySelector<HTMLElement>("[data-photo-step="+target+"]")?.scrollIntoView({block:"start",behavior:window.matchMedia("(prefers-reduced-motion: reduce)").matches?"auto":"smooth"})};
 return <section ref={root} className="ovg-photo-workspace" aria-label="Quy trình xử lý ảnh Flycam" aria-busy={busy||pipelineBusy}>
  <nav className="studio-photo-stepbar" aria-label="Các bước xử lý ảnh">
   <div className="studio-photo-workflow-summary"><strong>Quy trình Flycam</strong><small>{bar.filter(x=>x.done).length}/{bar.length} mốc có kết quả</small></div>
   <ol>{bar.map((x,i)=><li key={x.id} data-state={x.done?"done":x.id===next?"current":x.blocked?"blocked":"ready"} data-selected={x.id===activeStep||undefined}><button type="button" aria-current={x.id===activeStep?"step":undefined} title={x.blocked||undefined} onClick={()=>go(x.id)}><span className="studio-photo-step-number" aria-hidden>{x.done?"✓":i+1}</span><span className="studio-photo-step-label">{x.label}<small>{x.done?"Có kết quả":x.blocked||(x.id===next?"Bước tiếp theo":"Sẵn sàng")}</small></span></button></li>)}</ol>
   {(busy||pipelineBusy)&&<p role="status">{steps?.stage?"Đang chạy: "+steps.stage:busy?"Đang xử lý ảnh nguồn…":"Đang xử lý…"}</p>}
  </nav>
  <section className="studio-photo-import" data-photo-step="source">
   <h3>1. Thêm ảnh vào dự án</h3>
   <details className="studio-photo-note"><summary>Cách ảnh gốc được xử lý</summary><p>{referenceMode===true?"Chọn JPEG một lần. Chỉ lưu tham chiếu và thông tin ảnh trong dự án. Không sao chép ảnh lúc thêm ảnh, không tải lên mạng, không sửa nội dung ảnh gốc; khi căn chỉnh, ảnh gốc được tạm cấp quyền đọc cho COLMAP chạy cách ly.":referenceMode===false?"Chọn JPEG một lần. Ảnh được kiểm tra, sao chép và lưu tự động. Không tải lên mạng, không sửa ảnh gốc.":"Đang xác định chế độ lưu trữ ảnh."}</p></details>
   {loading?<p role="status">Đang mở dữ liệu ảnh dự án…</p>:dataset?<p role="status" className="studio-photo-success"><strong>{dataset.referenced?"Đã liên kết ":"Đã lưu "}{dataset.count.toLocaleString("vi-VN")} ảnh</strong> · {(dataset.bytes/1024**2).toFixed(1)} MiB ảnh gốc. {dataset.referenced?"Giữ nguyên vị trí ảnh gốc để xử lý.":"Bộ ảnh sẵn sàng cho bước 2."}</p>:<Button variant="primary" disabled={busy||pipelineBusy||referenceMode===null} onClick={()=>void stage()}>{busy&&!rendering?"Đang nhập ảnh…":"Thêm ảnh flycam"}</Button>}
   {!dataset&&!busy&&!loading&&<p className="studio-photo-muted">Chọn 20–30 ảnh liền nhau để thử nhanh; có thể nhập nhiều hơn nếu đủ tài nguyên.</p>}
   {busy&&!rendering&&<div className="studio-photo-progress" role="status">
    <strong>{progress?.phase===2?"Đang xác minh danh mục ảnh":progress?.phase===1?(referenceMode?"Đang đọc và kiểm tra ảnh gốc (không sao chép)":"Đang lưu ảnh vào dự án"):progress?.total_files?"Đang kiểm tra ảnh JPEG / GPS":"Đang chọn ảnh"}</strong>
    <span>Đã trôi qua {Math.floor(elapsed/60)} phút {elapsed%60} giây</span>
    {progress?.phase===1&&progress.total_bytes>0?<><progress aria-label={referenceMode?"Tiến độ kiểm tra ảnh gốc":"Tiến độ lưu ảnh"} max={progress.total_bytes} value={progress.copied}/><span id={progressId}>{progress.completed}/{progress.total_files} ảnh · {(progress.copied/1024**2).toFixed(1)}/{(progress.total_bytes/1024**2).toFixed(1)} MiB</span></>:progress?.phase===0&&progress.total_files>0?<><progress aria-label="Tiến độ kiểm tra ảnh" max={progress.total_files} value={progress.completed}/><span>{progress.completed}/{progress.total_files} ảnh</span></>:<progress aria-label="Đang xử lý ảnh"/>}
    <Button onClick={()=>{if(request.current)void desktop.photoCancel(handle,request.current).catch(e=>setError(String(e)))}}>Hủy nhập ảnh</Button>
   </div>}
   {dataset?.referenced&&<p className="studio-photo-muted">Dự án dùng tham chiếu ảnh gốc. COLMAP đọc ảnh gốc qua liên kết NTFS chỉ đọc, không tạo bản sao JPEG. Cần đủ RAM và dung lượng cho database, mô hình và ảnh đã khử méo.</p>}
   {notice&&<p role="status">{notice}</p>}
   {error&&<p role="alert">{error}</p>}
   {inventory&&<details className="studio-photo-inventory"><summary>Thông tin bộ ảnh</summary><dl>
    <dt>Số ảnh</dt><dd>{inventory.count.toLocaleString("vi-VN")}</dd>
    <dt>Dung lượng</dt><dd>{(inventory.bytes/1024**2).toFixed(1)} MiB</dd>
    <dt>Tổng pixel</dt><dd>{(inventory.pixels/1e6).toFixed(1)} MP</dd>
    <dt>Kích thước</dt><dd>{inventory.min_width}–{inventory.max_width} × {inventory.min_height}–{inventory.max_height} px</dd>
    <dt>Ảnh có GPS</dt><dd>{inventory.gps_count}/{inventory.count}</dd>
    <dt>EXIF cần kiểm tra</dt><dd>{inventory.metadata_errors}</dd>
    <dt>Hướng ảnh khác mặc định</dt><dd>{inventory.non_default_orientation}</dd>
   </dl></details>}
  </section>
  <PhotoPipeline onSteps={setSteps} handle={handle} hasDataset={!!dataset} blocked={busy} onBusy={setPipelineBusy} onDraftDirty={setDraftDirty} onDraftLifecycle={onLifecycle} onPreview={r=>{setRenders(v=>[...v.filter(x=>x.job_id!==r.job_id),r]);onSelect(r.job_id);}}/>
  <section className="studio-photo-results" data-photo-step="quick-results">
   <h3>Kết quả bình đồ ảnh (CPU)</h3>
   <details className="studio-photo-note"><summary>Nâng cao: render bộ dữ liệu đã chuẩn bị</summary>
    <p>Chọn thư mục bộ dữ liệu đã chuẩn bị (manifest.json, camera pinhole, DEM và ảnh đã khử méo). Không nhận trực tiếp ảnh flycam thô.</p>
    <Button disabled={busy||pipelineBusy} onClick={()=>void render()}>Render bộ ảnh đã chuẩn bị</Button>
   </details>
   {rendering&&<Button onClick={()=>{if(request.current)void desktop.photoCancel(handle,request.current).catch(e=>setError(String(e)))}}>Hủy render</Button>}
   {rendering&&<p role="status">{renderProgress?.total_tiles?<><progress aria-label="Tiến độ render tile" max={renderProgress.total_tiles} value={renderProgress.completed_tiles}/> {renderProgress.completed_tiles}/{renderProgress.total_tiles} tile đã ghi</>:"Đang chọn hoặc kiểm tra bộ dữ liệu…"}</p>}
   {renders.length>0&&<p className="studio-photo-muted">{renders.length} kết quả đã lưu · giữ nguyên các phiên bản cũ.</p>}
   {[...renders].reverse().slice(0,resultLimit).map(r=><div key={r.job_id} className="studio-photo-result"><strong>{r.quick?.source_mode==="original_calibrated"?"Bình đồ GPS từ ảnh gốc":r.quick?"Bình đồ nhanh GPS":"Preview"} {r.job_id.slice(0,8)}</strong><p>EPSG:{r.result.epsg} · {r.result.tiles} tile · Độ phủ {(100*r.result.covered/r.result.pixels).toFixed(1)}% · {(r.result.written_bytes/1024**2).toFixed(1)} MiB</p>{r.quick&&<p>{r.quick.width} × {r.quick.height} px · {r.quick.gsd.toFixed(3)} m/px · {r.quick.sparse_points.toLocaleString("vi-VN")} điểm thưa · Sai số fit GPS XY {r.quick.gps_xy_fit_rmse_m.toFixed(2)} m (không phải sai số đo độc lập).</p>}{r.quick?.source_mode==="original_calibrated"&&<p>Nguồn gốc {r.quick.original_width} × {r.quick.original_height} px · giải mã đến {r.quick.decoded_width} × {r.quick.decoded_height} px · {r.quick.images_used} ảnh sử dụng.</p>}<Button aria-pressed={selected===r.job_id} onClick={()=>onSelect(selected===r.job_id?undefined:r.job_id)}>{selected===r.job_id?"Ẩn trên bản đồ":"Xem trên bản đồ"}</Button>{r.quick&&<Button disabled={busy||pipelineBusy} onClick={()=>void exportQuick(r.job_id)}>Xuất GeoTIFF + DEM</Button>}</div>)}
   {renders.length>resultLimit&&<Button onClick={()=>setResultLimit(v=>v+12)}>Hiển thị thêm {Math.min(12,renders.length-resultLimit)} kết quả</Button>}
   <p className="studio-photo-muted">Bản xem trước kỹ thuật cục bộ, raster XYZ lấy mẫu theo mức zoom. Chưa nghiệm thu độ chính xác tọa độ, chưa dùng đo đạc. GPU chưa bật.</p>
  </section>
 </section>;
}
