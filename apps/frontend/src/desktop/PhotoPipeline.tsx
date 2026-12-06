import {useEffect,useRef,useState,useId} from "react";
import {Button} from "@openvietgis/ui-react/compat";
import PhotoGcpEditor,{type PhotoMarkReview} from "./PhotoGcpEditor";
import PhotoCloudPanel from "./PhotoCloudPanel";
import PhotoAccuracyReport from "./PhotoAccuracyReport";
import PhotoProcessingReport from "./PhotoProcessingReport";
import PhotoTerrainPanel from "./PhotoTerrainPanel";
import PhotoModelPanel from "./PhotoModelPanel";
import PhotoProductsPanel,{PRODUCT_STAGE,PRODUCT_PHASES,PRODUCT_REASONS} from "./PhotoProductsPanel";
import PhotoGeorefPanel from "./photo/PhotoGeorefPanel";
import {productSource,runLabel} from "./photo/georef-source";
import {desktop,photoGeoref,type GeorefReceipt,type Capabilities,type PhotoSparseReceipt,type PhotoAlignmentReceipt,type PhotoProduct,type PhotoSparseProgress,type PhotoRenderReceipt} from "../platform/desktop";
import type {StudioDocumentLifecycle} from "./StudioShell";
const defaultGrid={origin_x:"",origin_y:"",gsd:"0.05",width:"1000",height:"1000",min_coverage:"0.5"};
type PhotoCapabilities=Capabilities&{photo_sparse_reason?:string|null;photo_dense_reason?:string|null};
// Native codes stay visible next to the explanation for support.
const REASONS:Record<string,string>={
 PHOTO_SPARSE_UNSUPPORTED_PLATFORM:"Căn chỉnh ảnh bằng COLMAP chỉ chạy trên Linux",
 PHOTO_DENSE_UNSUPPORTED_PLATFORM:"Dựng dense CUDA chỉ chạy trên Linux",
 PHOTO_SANDBOX_MISSING:"Thiếu bubblewrap, prlimit hoặc df trên máy",
 PHOTO_PROVIDER_NOT_CONFIGURED:"Chưa cấu hình gói COLMAP CPU được phê duyệt",
 PHOTO_CUDA_PROVIDER_NOT_CONFIGURED:"Đã chọn CUDA nhưng provider CUDA chưa được cấu hình",
 PHOTO_DENSE_PROVIDER_NOT_QUALIFIED:"Provider CUDA chưa được cấu hình hoặc xác nhận",
 PHOTO_CUDA_NOT_QUALIFIED:"Người vận hành chưa xác nhận provider CUDA",
 PHOTO_PODMAN_MISSING:"Thiếu Podman để chạy COLMAP CUDA",
 PHOTO_CUDA_DEVICE_NOT_CONFIGURED:"Chưa cấu hình đúng digest image COLMAP hoặc UUID GPU",
 PHOTO_PROVIDER_UNSUPPORTED:"Máy không chạy được engine (sandbox, image, GPU hoặc CDI)",
 PHOTO_PROVIDER_HASH_MISMATCH:"Tệp COLMAP hoặc dữ liệu không khớp mã băm đã phê duyệt",
 PHOTO_ORDERED_FLIGHT_REQUIRED:"Trên 250 ảnh cần chọn ảnh theo thứ tự chuyến bay",
 PHOTO_INSUFFICIENT_MEMORY:"Không đủ RAM trống",
 PHOTO_INSUFFICIENT_DISK:"Không đủ dung lượng đĩa trống",
 RESOURCE_LIMIT:"Vượt giới hạn tài nguyên",
 PHOTO_TIMEOUT:"Quá thời gian xử lý cho phép",
 PHOTO_REGISTRATION_FAILED:"Không đăng ký đủ ảnh (cần ít nhất 95%), kiểm tra độ chồng phủ",
 PHOTO_AMBIGUOUS_MODEL:"Ảnh tách thành nhiều mô hình rời, kiểm tra độ chồng phủ",
 PHOTO_DSM_COVERAGE:"Đám mây điểm không đủ độ phủ cho lưới đã nhập",
 PHOTO_SPARSE_FAILED:"Căn chỉnh ảnh thất bại",
 PHOTO_DENSE_FAILED:"Tạo sản phẩm dense thất bại",
 PHOTO_RECONSTRUCTION_LIMIT:"Đã đạt giới hạn kết quả được lưu trong dự án",
 PHOTO_JOB_BUSY:"Đang có tác vụ ảnh khác chạy",
 PHOTO_REPORT_FAILED:"Không lập được báo cáo xử lý",
 PHOTO_DENSE_SOURCE_CONFLICT:"Chọn đúng một nguồn tham chiếu: căn chỉnh GCP hoặc kết quả tối ưu camera",
 PHOTO_DENSE_REQUIRES_UTM:"Kết quả tối ưu camera phải xuất ra WGS 84 / UTM mới dựng dense được",
 PHOTO_OPTIMIZED_DISTORTION_UNSUPPORTED:"Kết quả tối ưu camera có giải méo ống kính (k/p) chưa dựng dense được; tối ưu lại không giải méo",
 GEOREF_GEOID_MISSING:"Thiếu hoặc sai lưới geoid mà kết quả tối ưu camera đã ghi",
 PHOTO_CLOUD_EXTENT_LIMIT:"Đám mây điểm trải rộng quá 8 km, vượt giới hạn lưu tọa độ",
 PHOTO_MODEL_MISMATCH:"Dữ liệu không còn khớp biên nhận xử lý (bộ ảnh, mô hình, nguồn tham chiếu hoặc sản phẩm)",
 DESTINATION_UNAVAILABLE:"Tệp đích đã tồn tại hoặc không ghi được, hãy chọn tên tệp khác",
 CANCELLED:"Đã hủy xử lý",
 ...PRODUCT_REASONS,
};
const explain=(code:string)=>REASONS[code]?`${REASONS[code]} (${code})`:code;
const SPARSE_PHASES=["Đang kiểm tra dữ liệu","Sao chép dữ liệu","COLMAP: đặc trưng, ghép ảnh, dựng mô hình","COLMAP: khử méo ảnh","Hoàn tất mô hình"];
const DENSE_PHASES=["Đang kiểm tra dữ liệu","COLMAP: bản đồ độ sâu, hợp nhất điểm","Dựng DSM","Render bình đồ ảnh","Hoàn tất"];
const DENSE_STAGE="Dense cloud / DSM / Ortho";
export function parseGrid(grid:typeof defaultGrid){
 const g={origin_x:Number(grid.origin_x),origin_y:Number(grid.origin_y),gsd:Number(grid.gsd),width:Number(grid.width),height:Number(grid.height),min_coverage:Number(grid.min_coverage)};
 if(Object.values(grid).some(v=>!v.trim())||!Object.values(g).every(Number.isFinite)||!Number.isInteger(g.width)||!Number.isInteger(g.height)||g.width<=0||g.height<=0||g.width*g.height>16000000||g.gsd<=0||g.min_coverage<=0||g.min_coverage>1)throw Error("Lưới xử lý không hợp lệ");
 return g;
}
export default function PhotoPipeline({handle,hasDataset,blocked,onBusy,onPreview,onDraftDirty,onDraftLifecycle}:{handle:string;onDraftDirty?:(value:boolean)=>void;onDraftLifecycle?:(api:StudioDocumentLifecycle|null)=>void;hasDataset:boolean;blocked:boolean;onBusy:(v:boolean)=>void;onPreview:(r:PhotoRenderReceipt)=>void}){
 const [cancelling,setCancelling]=useState(false);
 const [caps,setCaps]=useState<PhotoCapabilities>(),[sparse,setSparse]=useState<PhotoSparseReceipt[]>([]),[alignments,setAlignments]=useState<PhotoAlignmentReceipt[]>([]),[products,setProducts]=useState<PhotoProduct[]>([]);
 const [sparseId,setSparseId]=useState(""),[alignmentId,setAlignmentId]=useState(""),[productId,setProductId]=useState("");
 // SPEC 100: the dense source is the selected GCP alignment ("") or a "Tối ưu camera" run.
 const [runs,setRuns]=useState<GeorefReceipt[]>([]),[denseSource,setDenseSource]=useState("");
 const [ordered,setOrdered]=useState(true),[stage,setStage]=useState(""),[progress,setProgress]=useState<PhotoSparseProgress|null>(null),[grid,setGrid]=useState(defaultGrid);
 const [view,setView]=useState<"none"|"cloud"|"terrain">("none"),[dtm,setDtm]=useState(false),[tiles,setTiles]=useState(false),[notice,setNotice]=useState(""),[error,setError]=useState("");
 const request=useRef<string|null>(null),alive=useRef(true);
 // The model and camera-optimization panels run their own jobs; any source keeps this pipeline and the workspace blocked.
 const [modelBusy,setModelBusy]=useState(false),[georefBusy,setGeorefBusy]=useState(false);
 useEffect(()=>onBusy(!!stage||modelBusy||georefBusy),[stage,modelBusy,georefBusy,onBusy]);
 // Runs are made by the camera-optimization panel; reread them whenever it goes idle.
 useEffect(()=>{if(georefBusy)return;let live=true;void photoGeoref.list(handle).then(r=>{if(live)setRuns(r)},()=>{if(live){setRuns([]);setNotice("Không đọc được danh sách kết quả tối ưu camera.")}});return()=>{live=false}},[handle,georefBusy]);
 const viewer=useRef<HTMLDialogElement>(null);
 const markReview=useRef<PhotoMarkReview>(null);

 const stagePrefix=useId();
 const [draftDirty,setDraftDirty]=useState(false);
 useEffect(()=>{onDraftDirty?.(draftDirty);return()=>onDraftDirty?.(false)},[draftDirty,onDraftDirty]);
 const reload=async()=>{const [s,a,p]=await Promise.all([desktop.photoSparseList(handle),desktop.photoAlignments(handle),desktop.photoProducts(handle)]);if(alive.current){setSparse(s);setAlignments(a);setProducts(p);setSparseId(v=>s.some(x=>x.job_id===v)?v:s[0]?.job_id??"");setAlignmentId(v=>a.some(x=>x.job_id===v)?v:a[0]?.job_id??"");setProductId(v=>p.some(x=>x.job_id===v)?v:p[0]?.job_id??"")}};
 useEffect(()=>{alive.current=true;void desktop.capabilities().then(c=>{if(alive.current)setCaps(c)}).catch(e=>{if(alive.current)setError(String(e))});void reload().catch(e=>{if(alive.current)setError(String(e))});return()=>{alive.current=false;if(request.current)void desktop.photoCancel(handle,request.current).catch(()=>{})}},[handle]);
 const run=async(name:string,fn:(id:string)=>Promise<void>,poll?:(id:string)=>Promise<PhotoSparseProgress|null>)=>{
  if(blocked||modelBusy||georefBusy||request.current)return;const id=crypto.randomUUID();request.current=id;setStage(name);setError("");setNotice("");setProgress(null);setCancelling(false);
  const timer=poll?setInterval(()=>{void poll(id).then(p=>{if(alive.current&&request.current===id&&p)setProgress(p)}).catch(()=>{})},500):undefined;
  try{await fn(id);await reload()}catch(e){if(alive.current)setError(explain(String(e)))}finally{clearInterval(timer);request.current=null;if(alive.current){setStage("");setProgress(null)}}
 };
 const busy=blocked||!!stage||modelBusy||georefBusy;
 const phases=stage===DENSE_STAGE?DENSE_PHASES:stage===PRODUCT_STAGE?PRODUCT_PHASES:SPARSE_PHASES;
 const currentSparse=sparse.find(r=>r.job_id===sparseId);
 const matchingAlignments=alignments.filter(r=>r.sparse_id===currentSparse?.job_id&&r.model_sha256===currentSparse.model_sha256);
 const currentAlignment=matchingAlignments.find(r=>r.job_id===alignmentId)??matchingAlignments[0];
 const matchingRuns=runs.filter(r=>r.sparse_id===currentSparse?.job_id&&r.model_sha256===currentSparse.model_sha256);
 const denseRun=matchingRuns.find(r=>r.job_id===denseSource);
 const currentProduct=products.find(r=>r.job_id===productId);
 return <div className="studio-photo-steps">
 <nav className="studio-photo-ribbon" aria-label="Các bước xử lý"><button onClick={()=>document.getElementById(stagePrefix+"-align")?.scrollIntoView({block:"nearest"})}>Căn chỉnh ảnh</button><button onClick={()=>document.getElementById(stagePrefix+"-gcp")?.scrollIntoView({block:"nearest"})}>Điểm khống chế</button><button onClick={()=>document.getElementById(stagePrefix+"-dense")?.scrollIntoView({block:"nearest"})}>Tạo bề mặt</button><button onClick={()=>document.getElementById(stagePrefix+"-products")?.scrollIntoView({block:"nearest"})}>Sản phẩm</button></nav>
 <section id={stagePrefix+"-align"}><h3>Căn chỉnh ảnh</h3><p>Ghép các ảnh chồng phủ để xác định vị trí camera và dựng mô hình điểm thưa.</p>
 {!caps?.photo_sparse&&<p>{caps?.photo_sparse_reason?"Chưa khả dụng: "+explain(caps.photo_sparse_reason):"Chưa khả dụng trên host này (Windows/macOS hoặc chưa cấu hình COLMAP)."}</p>}
 <label><input type="checkbox" checked={ordered} disabled={busy} onChange={e=>setOrdered(e.target.checked)}/> Ảnh theo thứ tự chuyến bay</label>
 <Button disabled={busy||draftDirty||!hasDataset||!caps?.photo_sparse} onClick={()=>void run("Align Photos",async id=>{const r=await desktop.photoSparse(handle,id,ordered);setSparseId(r.job_id)},id=>desktop.photoSparseStatus(handle,id))}>Căn chỉnh ảnh</Button>
 {caps?.photo_sparse_import&&<div className="studio-photo-import-prepared">
 <p>Windows: nhập thư mục mô hình đã khử méo có biên nhận và đúng bộ ảnh đã lưu trong dự án. Không chạy COLMAP, chưa xác nhận độ chính xác hoặc nguồn gốc xử lý.</p>
 <Button disabled={busy||draftDirty||!hasDataset} onClick={()=>void run("Nhập mô hình đã xử lý",async id=>{const r=await desktop.photoImportSparse(handle,id);if(r&&alive.current){setSparseId(r.job_id);setNotice("Đã nhập mô hình "+r.registered+"/"+r.total+" camera. Tiếp tục kiểm tra điểm khống chế.");}},id=>desktop.photoSparseStatus(handle,id))}>Nhập mô hình camera đã xử lý</Button>
 </div>}
 {sparse.length>0&&<label>Mô hình thưa <select value={sparseId} disabled={busy||draftDirty} onChange={e=>setSparseId(e.target.value)}>{sparse.map((r,i)=><option key={r.job_id} value={r.job_id}>Mô hình {i+1} · {r.registered}/{r.total} ảnh</option>)}</select></label>}
 </section>
 <section id={stagePrefix+"-gcp"}><h3>Điểm khống chế và kiểm tra</h3><p>GCP và checkpoint độc lập; engine hiện hỗ trợ UTM. VN-2000/RTK/PPK chưa được xác nhận trong luồng này.</p>
 {currentSparse&&<PhotoGcpEditor key={sparseId} handle={handle} sparse={currentSparse} onDirty={setDraftDirty} onLifecycle={onDraftLifecycle} reviewRef={markReview}/>}
 <Button disabled={busy||!currentSparse} onClick={()=>void run("Kiểm tra GCP",async id=>{const r=await desktop.photoAlign(handle,id,sparseId);if(r)setAlignmentId(r.job_id)})}>Nhập GCP JSON và căn chỉnh</Button>
 {matchingAlignments.length>0&&<label>Kết quả căn chỉnh <select value={currentAlignment?.job_id??""} disabled={busy} onChange={e=>setAlignmentId(e.target.value)}>{matchingAlignments.map((r,i)=><option key={r.job_id} value={r.job_id}>Căn chỉnh {i+1} · EPSG:{r.epsg}</option>)}</select></label>}
 {currentAlignment&&currentSparse&&<PhotoAccuracyReport key={currentSparse.job_id+":"+currentAlignment.job_id} model={currentSparse}
  current={currentAlignment} alignments={matchingAlignments} busy={busy}
  reviewMark={(id,role)=>markReview.current?.openMark(id,role)??"Trình xem ảnh đang tải."}/>}
 {currentSparse&&<PhotoGeorefPanel key={sparseId} handle={handle} sparse={currentSparse} blocked={busy||draftDirty} onBusy={setGeorefBusy}/>}
 {currentSparse&&<PhotoProcessingReport key={currentSparse.job_id} handle={handle} sparse={currentSparse} alignment={currentAlignment} busy={busy} run={run}
  product={currentProduct}/>}
 </section>
 <section id={stagePrefix+"-dense"}><h3>Đám mây điểm, DSM và bình đồ ảnh</h3><p>Linux với CUDA provider được cấu hình và xác nhận. Nhập lưới theo CRS của nguồn tham chiếu đã chọn.</p>{!caps?.photo_dense&&<p>{caps?.photo_dense_reason?"GPU dense chưa khả dụng: "+explain(caps.photo_dense_reason):"GPU dense chưa khả dụng trên host này."}</p>}
 <div className="studio-photo-grid">{(["origin_x","origin_y","gsd","width","height","min_coverage"] as const).map(k=><label key={k}>{{origin_x:"Gốc X",origin_y:"Gốc Y",gsd:"GSD (m)",width:"Rộng (px)",height:"Cao (px)",min_coverage:"Độ phủ tối thiểu"}[k]}<input type="number" step="any" value={grid[k]} disabled={busy} onChange={e=>setGrid(v=>({...v,[k]:e.target.value}))}/></label>)}</div>
 {matchingRuns.length>0&&<label>Nguồn tham chiếu <select value={denseRun?.job_id??""} disabled={busy} onChange={e=>setDenseSource(e.target.value)}>
  <option value="" disabled={!currentAlignment}>{currentAlignment?"Căn chỉnh GCP đang chọn · EPSG:"+currentAlignment.epsg:"Căn chỉnh GCP (chưa có)"}</option>
  {matchingRuns.map(r=><option key={r.job_id} value={r.job_id}>{runLabel(r)}</option>)}
 </select></label>}
 <Button disabled={busy||!(denseRun||currentAlignment)||!caps?.photo_dense} onClick={()=>void run(DENSE_STAGE,async id=>{const r=await desktop.photoDense(handle,id,denseRun?null:currentAlignment!.job_id,denseRun?.job_id??null,parseGrid(grid));if(alive.current){setProductId(r.job_id);onPreview(r)}},id=>desktop.photoDenseStatus(handle,id))}>Tạo sản phẩm</Button>
 </section>
 <section id={stagePrefix+"-products"}><h3>Xem và xuất sản phẩm</h3><label>Sản phẩm <select value={productId} onChange={e=>{setProductId(e.target.value);setView("none")}} disabled={busy}>{products.map((r,i)=><option key={r.job_id} value={r.job_id}>Sản phẩm {i+1} · EPSG:{r.epsg} · {r.points.toLocaleString("vi-VN")} điểm{r.optimized_id?" · Tối ưu camera":""}</option>)}</select></label>
 {currentProduct&&<p>Tham chiếu: {productSource(currentProduct)}</p>}
 <Button disabled={!productId} aria-pressed={view==="cloud"} onClick={()=>{setView("cloud");viewer.current?.showModal()}}>Đám mây điểm</Button><Button disabled={!productId} aria-pressed={view==="terrain"} onClick={()=>{setView("terrain");viewer.current?.showModal()}}>Địa hình 3D</Button>
 <dialog ref={viewer} className="studio-survey-dialog studio-product-dialog" aria-label="Xem sản phẩm Flycam" onClose={()=>setView("none")}>
 <header className="studio-survey-header"><strong>{view==="cloud"?"Đám mây điểm":"Địa hình 3D"}</strong><span>EPSG:{products.find(r=>r.job_id===productId)?.epsg??"—"}</span><button onClick={()=>viewer.current?.close()}>Đóng</button></header>
 <div className="studio-product-viewport">{productId&&view==="cloud"&&<PhotoCloudPanel handle={handle} productId={productId}/>}{productId&&view==="terrain"&&<PhotoTerrainPanel handle={handle} productId={productId}/>}</div>
 </dialog>
 <label><input type="checkbox" checked={dtm} onChange={e=>setDtm(e.target.checked)}/> Thêm DTM ứng viên</label><label><input type="checkbox" checked={tiles} onChange={e=>setTiles(e.target.checked)}/> Thêm 3D Tiles ứng viên</label>
 <Button disabled={busy||!productId} onClick={()=>void run("Xuất DSM/DTM",async id=>{const r=await desktop.photoExportProducts(handle,id,productId,dtm,tiles);if(r)setNotice("Đã xuất "+r)})}>Xuất GeoTIFF / sản phẩm</Button><p>Xuất nhanh DSM/DTM GeoTIFF như trước; sản phẩm đo đạc COG, LAS/LAZ và đường đồng mức ở phần dưới. Mesh có texture chưa có export.</p>
 <PhotoProductsPanel handle={handle} productId={productId} busy={busy} run={run}/>
 </section>
 {productId&&(currentProduct?.optimized_id?<p>Mô hình 3D có texture hiện chỉ dựng từ sản phẩm của căn chỉnh GCP.</p>
  :<PhotoModelPanel handle={handle} productId={productId} blocked={busy} onBusy={setModelBusy}/>)}
 {stage&&<div role="status">{stage} · {progress?<>{phases[progress.phase]??"Đang xử lý"}{progress.total>0&&<> <progress aria-label="Tiến độ xử lý" max={progress.total} value={progress.completed}/> {phases===SPARSE_PHASES&&progress.phase===1?`${(progress.completed/1024**2).toFixed(1)}/${(progress.total/1024**2).toFixed(1)} MiB`:`${progress.completed}/${progress.total}`}</>}</>:"Đang xử lý…"}<Button disabled={cancelling} onClick={()=>{if(request.current){setCancelling(true);void desktop.photoCancel(handle,request.current).catch(e=>{setCancelling(false);setError(explain(String(e)))})}}}>{cancelling?"Đang hủy…":"Hủy xử lý"}</Button></div>}
 {notice&&<p role="status">{notice}</p>}{error&&<p role="alert">{error}</p>}
 </div>;
}