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
import {desktop,photoGeoref,type GeorefReceipt,type Capabilities,type PhotoSparseReceipt,type PhotoAlignmentReceipt,type PhotoProduct,type PhotoSparseProgress,type PhotoRenderReceipt,type PhotoReadiness,type PhotoQuality} from "../platform/desktop";
import type {StudioDocumentLifecycle} from "./StudioShell";
const defaultGrid={origin_x:"",origin_y:"",gsd:"0.05",width:"1000",height:"1000",min_coverage:"0.5"};
type PhotoCapabilities=Capabilities&{photo_sparse_reason?:string|null;photo_dense_reason?:string|null};
// Native codes stay visible next to the explanation for support.
const REASONS:Record<string,string>={
 PHOTO_SPARSE_UNSUPPORTED_PLATFORM:"Bản này chưa hỗ trợ căn chỉnh ảnh trên hệ điều hành hiện tại",
 PHOTO_DATASET_REQUIRED:"Chưa thêm ảnh vào dự án. Hãy thực hiện bước 1.",
 PHOTO_QUICK_GPS_REQUIRED:"Không đủ GPS và cao độ EXIF để tự định vị mô hình. Cần GCP hoặc bộ ảnh có đầy đủ tọa độ.",
 PHOTO_QUICK_GPS_FIT_FAILED:"Định vị từ GPS không đạt kiểm tra nhất quán. Hãy kiểm tra GPS hoặc sử dụng GCP.",
 PHOTO_QUICK_SURFACE_FAILED:"Không đủ điểm thưa đáng tin cậy để tạo bề mặt xem trước.",
 PHOTO_QUICK_COVERAGE:"Bề mặt hoặc bình đồ không đủ độ phủ. Không xuất kết quả thiếu dữ liệu.",
 PHOTO_QUICK_FAILED:"Tạo bình đồ ảnh thất bại.",
 PREVIEW_LIMIT:"Đã đạt giới hạn 256 kết quả bình đồ. Không tự động xóa kết quả cũ.",
 PREVIEW_CATALOG_LIMIT:"Danh mục kết quả vượt giới hạn an toàn.",
 PHOTO_ORIGINAL_LENS_UNSUPPORTED:"Mô hình ống kính gốc chưa được hỗ trợ hoặc kích thước ảnh không khớp. Không tự thay bằng ảnh độ phân giải thấp.",
 PHOTO_MODEL_REOPEN_FAILED:"Không thể xác minh mô hình căn chỉnh đã lưu.",
 PHOTO_INVALID_QUALITY:"Chế độ chất lượng không hợp lệ.",
 PHOTO_SOURCE_UNAVAILABLE:"Không tìm thấy ảnh gốc, ảnh đã thay đổi hoặc danh mục không hợp lệ. Khôi phục vị trí và nội dung ảnh ban đầu.",
 PHOTO_SOURCE_BUSY:"Ảnh nguồn đang được chương trình khác mở để sửa. Đóng chương trình đó rồi thử lại.",
 PHOTO_NOCOPY_UNSUPPORTED:"Không tạo được liên kết chỉ đọc trên NTFS. Bộ ảnh và dự án phải ở cùng ổ NTFS; phần mềm không tự sao chép ảnh.",
 PHOTO_WINDOWS_PREVIEW_LIMIT:"Bản thử CPU chỉ xử lý tối đa 250 ảnh",
 PHOTO_WINDOWS_SANDBOX_FAILED:"Không khởi tạo được môi trường cách ly COLMAP trên Windows",
 PHOTO_TELEMETRY_FAILED:"Không kiểm tra được tài nguyên máy",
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
 PHOTO_INSUFFICIENT_MEMORY:"Không đủ RAM trống; đóng ứng dụng khác rồi thử lại",
 PHOTO_INSUFFICIENT_DISK:"Không đủ đĩa trống; giải phóng dung lượng hoặc thử dự án mới với ít ảnh hơn",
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
const SPARSE_PHASES=["Đang kiểm tra dữ liệu","Xác minh ảnh gốc (không sao chép)","COLMAP: đặc trưng, ghép ảnh, dựng mô hình","COLMAP: khử méo ảnh","Hoàn tất mô hình","COLMAP: trích xuất đặc trưng","COLMAP: ghép các cặp ảnh","COLMAP: tối ưu vị trí camera / dựng điểm thưa","Kiểm tra mô hình thưa"];
const QUALITY_OPTIONS:{id:PhotoQuality;label:string;side:number;points:number;ram:number;description:string}[]=[
 {id:"quick",label:"Siêu nhanh",side:684,points:1024,ram:1.5,description:"Dựng thử nhanh, phù hợp máy RAM 8 GB."},
 {id:"fast",label:"Nhanh",side:1368,points:2048,ram:2,description:"Xem trước với nhiều đặc trưng hơn."},
 {id:"balanced",label:"Cân bằng",side:2736,points:4096,ram:3,description:"Tăng chất lượng khi đủ bộ nhớ."},
 {id:"high",label:"Chính xác",side:5472,points:8192,ram:4,description:"Ảnh lớn, chi phí tính toán cao."},
 {id:"highest",label:"Rất cao",side:5472,points:16384,ram:6,description:"Nhiều đặc trưng, cần máy mạnh."},
];
const DENSE_PHASES=["Đang kiểm tra dữ liệu","COLMAP: bản đồ độ sâu, hợp nhất điểm","Dựng DSM","Render bình đồ ảnh","Hoàn tất"];
const DENSE_STAGE="Dense cloud / DSM / Ortho";
const QUICK_STAGE="Tạo bình đồ ảnh";
const QUICK_PHASES=["Xác minh mô hình căn chỉnh","Đọc GPS từ ảnh nguồn (không sao chép)","Định vị mô hình bằng GPS","Nội suy DEM thưa","Chiếu ảnh lên DEM / ghép bình đồ","Ghi GeoTIFF và kiểm tra kết quả","Hoàn tất"];
export function parseGrid(grid:typeof defaultGrid){
 const g={origin_x:Number(grid.origin_x),origin_y:Number(grid.origin_y),gsd:Number(grid.gsd),width:Number(grid.width),height:Number(grid.height),min_coverage:Number(grid.min_coverage)};
 if(Object.values(grid).some(v=>!v.trim())||!Object.values(g).every(Number.isFinite)||!Number.isInteger(g.width)||!Number.isInteger(g.height)||g.width<=0||g.height<=0||g.width*g.height>16000000||g.gsd<=0||g.min_coverage<=0||g.min_coverage>1)throw Error("Lưới xử lý không hợp lệ");
 return g;
}
/** What the Flycam step bar shows, from the pipeline's real receipts and host capabilities. */
export type PhotoStepState={sparse:boolean|null;dense:boolean|null;denseReason?:string|null;aligned:number;located:number;products:number;stage:string};
export default function PhotoPipeline({handle,hasDataset,blocked,onBusy,onPreview,onDraftDirty,onDraftLifecycle,onSteps}:{onSteps?:(s:PhotoStepState)=>void;handle:string;onDraftDirty?:(value:boolean)=>void;onDraftLifecycle?:(api:StudioDocumentLifecycle|null)=>void;hasDataset:boolean;blocked:boolean;onBusy:(v:boolean)=>void;onPreview:(r:PhotoRenderReceipt)=>void}){
 const [cancelling,setCancelling]=useState(false);
 const [quality,setQuality]=useState<PhotoQuality>("quick");
 const [quickGsd,setQuickGsd]=useState("0.05");
 const selectedQuality=QUALITY_OPTIONS.find(p=>p.id===quality)!;
 const [readiness,setReadiness]=useState<PhotoReadiness|null>(null),[resourceError,setResourceError]=useState(""),[elapsed,setElapsed]=useState(0);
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
 useEffect(()=>{
  if(!caps?.photo_readiness||blocked||stage)return;
  let active=true;let polling=false;
  const check=async()=>{
   if(polling)return;
   polling=true;
   try{const result=await desktop.photoReadiness(handle,caps.photo_quality_presets?quality:undefined);if(active){setReadiness(result);setResourceError(result?"":"Không nhận được kết quả kiểm tra tài nguyên.");}}
   catch(e){if(active){setReadiness(null);setResourceError(explain(String(e)));}}
   finally{polling=false}
  };
  setReadiness(null);setResourceError("");void check();
  const timer=setInterval(()=>void check(),2500);
  return()=>{active=false;clearInterval(timer);};
 },[handle,hasDataset,blocked,stage,caps?.photo_readiness,caps?.photo_quality_presets,quality]);
 const run=async(name:string,fn:(id:string)=>Promise<void>,poll?:(id:string)=>Promise<PhotoSparseProgress|null>)=>{
 if(blocked||modelBusy||georefBusy||request.current)return;const id=crypto.randomUUID();request.current=id;setStage(name);setError("");setNotice("");setProgress(null);setCancelling(false);setElapsed(0);
  const start=Date.now();
  const timer=setInterval(()=>{
   if(!alive.current||request.current!==id)return;
   setElapsed(Math.floor((Date.now()-start)/1000));
   if(poll)void poll(id).then(p=>{if(alive.current&&request.current===id&&p)setProgress(p)}).catch(()=>{});
  },700);
  try{await fn(id);await reload()}catch(e){if(alive.current)setError(explain(String(e)))}finally{clearInterval(timer);request.current=null;if(alive.current){setStage("");setProgress(null)}}
 };
 const busy=blocked||!!stage||modelBusy||georefBusy;
 const phases=stage===QUICK_STAGE?QUICK_PHASES:stage===DENSE_STAGE?DENSE_PHASES:stage===PRODUCT_STAGE?PRODUCT_PHASES:SPARSE_PHASES;
 const currentReadiness=readiness&&(!caps?.photo_quality_presets||readiness.quality===quality)?readiness:null;
 const canAlign=hasDataset&&!!caps?.photo_sparse&&(!caps.photo_readiness||currentReadiness?.can_align===true);
 const gib=(bytes:number)=>(bytes/1024**3).toFixed(2)+" GiB";
 const alignReason=!hasDataset?REASONS.PHOTO_DATASET_REQUIRED:!caps?"Đang kiểm tra khả năng xử lý":!caps.photo_sparse?explain(caps.photo_sparse_reason||"PHOTO_PROVIDER_UNSUPPORTED"):caps.photo_readiness&&!currentReadiness?resourceError||"Đang kiểm tra RAM và ổ đĩa":currentReadiness?.reason?explain(currentReadiness.reason):draftDirty?"Lưu hoặc hủy bản chỉnh sửa GCP trước khi chạy":"";
 const currentSparse=sparse.find(r=>r.job_id===sparseId);
 const matchingAlignments=alignments.filter(r=>r.sparse_id===currentSparse?.job_id&&r.model_sha256===currentSparse.model_sha256);
 const currentAlignment=matchingAlignments.find(r=>r.job_id===alignmentId)??matchingAlignments[0];
 const matchingRuns=runs.filter(r=>r.sparse_id===currentSparse?.job_id&&r.model_sha256===currentSparse.model_sha256);
 const denseRun=matchingRuns.find(r=>r.job_id===denseSource);
 const currentProduct=products.find(r=>r.job_id===productId);
 useEffect(()=>{onSteps?.({sparse:caps?!!caps.photo_sparse:null,dense:caps?!!caps.photo_dense:null,denseReason:caps?.photo_dense_reason,aligned:sparse.length,located:alignments.length,products:products.length,stage})},[onSteps,caps,sparse.length,alignments.length,products.length,stage]);
 return <div className="studio-photo-steps">
 <section id={stagePrefix+"-align"} data-photo-step="align" className="studio-photo-align">
 <h3>2. Căn chỉnh ảnh (Align Photos)</h3>
 {caps?.photo_sparse&&caps.photo_sparse_import&&<p className="studio-photo-muted">Windows · COLMAP CPU · Đọc ảnh chỉ đọc, không nhân bản JPEG · Không yêu cầu NVIDIA CUDA.</p>}
 {caps?.photo_quality_presets&&<section className="studio-photo-quality"><label>Chất lượng căn chỉnh<select aria-label="Chất lượng căn chỉnh" value={quality} disabled={busy} onChange={e=>{setReadiness(null);setQuality(e.target.value as PhotoQuality);}}>{QUALITY_OPTIONS.map(p=><option key={p.id} value={p.id}>{p.label} — {p.side.toLocaleString("vi-VN")} px · {p.points.toLocaleString("vi-VN")} điểm/ảnh</option>)}</select></label><p className="studio-photo-muted">{selectedQuality.description}</p><p>Cạnh tối đa {selectedQuality.side.toLocaleString("vi-VN")} px · {selectedQuality.points.toLocaleString("vi-VN")} điểm/ảnh · RAM trống tối thiểu {selectedQuality.ram} GiB{currentReadiness?.threads?" · "+currentReadiness.threads+" luồng CPU":""}.</p><p className="studio-photo-muted">Tự chọn cặp ảnh lân cận theo GPS khi có đủ tọa độ; nếu thiếu GPS, dùng cách ghép đã chọn bên dưới. Tốc độ thực tế phụ thuộc bộ ảnh và phần cứng.</p></section>}
 {caps?.photo_readiness&&<div className="studio-photo-resources" aria-label="Tài nguyên xử lý">
  {currentReadiness?<><div><span>RAM còn trống</span><strong>{gib(currentReadiness.available_memory_bytes)} / {gib(currentReadiness.required_memory_bytes)}</strong></div>
   <progress aria-label="RAM so với mức tối thiểu" max={currentReadiness.required_memory_bytes} value={Math.min(currentReadiness.available_memory_bytes,currentReadiness.required_memory_bytes)}/>
   <div><span>Ổ đĩa còn trống</span><strong>{gib(currentReadiness.free_disk_bytes)}{currentReadiness.required_disk_bytes!==null?" / "+gib(currentReadiness.required_disk_bytes):""}</strong></div>
   {currentReadiness.required_disk_bytes!==null&&<progress aria-label="Ổ đĩa so với mức tối thiểu" max={currentReadiness.required_disk_bytes} value={Math.min(currentReadiness.free_disk_bytes,currentReadiness.required_disk_bytes)}/>}
   <p className="studio-photo-muted">{busy?"Tác vụ đang thực hiện; kiểm tra lại sau khi kết thúc.":"Tự cập nhật tài nguyên mỗi 2,5 giây."}</p>
  </>:<p role="status">{resourceError||"Đang đọc tài nguyên máy…"}</p>}
 </div>}
 <label><input type="checkbox" checked={ordered} disabled={busy} onChange={e=>setOrdered(e.target.checked)}/> Ảnh theo thứ tự chuyến bay</label>
 <div className="studio-photo-primary"><Button variant={sparse.length?"default":"primary"} disabled={busy||draftDirty||!canAlign} onClick={()=>void run("Căn chỉnh ảnh",async id=>{const r=await desktop.photoSparse(handle,id,ordered,caps?.photo_quality_presets?quality:undefined);if(alive.current){setSparseId(r.job_id);setNotice("Đã căn chỉnh "+r.registered+"/"+r.total+" ảnh. Tiếp tục kiểm tra GCP.");}},id=>desktop.photoSparseStatus(handle,id))}>Bắt đầu căn chỉnh ảnh</Button></div>
 {!busy&&alignReason&&<p role="status" className="studio-photo-blocker">{alignReason}</p>}
 {!busy&&!alignReason&&canAlign&&<p role="status" className="studio-photo-success">Đủ điều kiện khởi chạy. Bấm bắt đầu căn chỉnh ảnh.</p>}
 {stage&&<div role="status" className="studio-photo-progress">
  <strong>{stage} · {progress?phases[progress.phase]??"Đang xử lý":"Đang khởi tạo tác vụ"}</strong>
  <span>Đã trôi qua {Math.floor(elapsed/60)} phút {elapsed%60} giây</span>
  {progress&&progress.total>0?<><progress aria-label="Tiến độ xử lý" max={progress.total} value={progress.completed}/><span>{(phases===SPARSE_PHASES||phases===QUICK_PHASES)&&progress.phase===1?`${(progress.completed/1024**2).toFixed(1)}/${(progress.total/1024**2).toFixed(1)} MiB`:`${progress.completed}/${progress.total}`}</span></>:<progress aria-label="Tác vụ đang xử lý"/>}
  <Button disabled={cancelling} onClick={()=>{if(request.current){setCancelling(true);void desktop.photoCancel(handle,request.current).catch(e=>{setCancelling(false);setError(explain(String(e)))})}}}>{cancelling?"Đang hủy…":"Hủy xử lý"}</Button>
 </div>}
 {notice&&<p role="status" className="studio-photo-success">{notice}</p>}{error&&<p role="alert">{error}</p>}
 {caps?.photo_sparse_import&&<div className="studio-photo-import-prepared">
 <p>Nhập kết quả đã xử lý bên ngoài: chọn thư mục mô hình đã khử méo có biên nhận và đúng bộ ảnh đã lưu. Bước nhập không chạy COLMAP và không xác nhận độ chính xác trắc địa.</p>
 <Button disabled={busy||draftDirty||!hasDataset} onClick={()=>void run("Nhập mô hình đã xử lý",async id=>{const r=await desktop.photoImportSparse(handle,id);if(r&&alive.current){setSparseId(r.job_id);setNotice("Đã nhập mô hình "+r.registered+"/"+r.total+" camera. Tiếp tục kiểm tra điểm khống chế.");}},id=>desktop.photoSparseStatus(handle,id))}>Nhập mô hình camera đã xử lý</Button>
 </div>}
 {sparse.length>0&&<label>Mô hình thưa <select value={sparseId} disabled={busy||draftDirty} onChange={e=>setSparseId(e.target.value)}>{sparse.map((r,i)=><option key={r.job_id} value={r.job_id}>Mô hình {i+1} · {r.registered}/{r.total} ảnh</option>)}</select></label>}
 </section>
 <section id={stagePrefix+"-gcp"} data-photo-step="locate"><h3>3. Định vị và tạo bình đồ nhanh</h3>
 {caps?.photo_quick_ortho&&<div className="studio-photo-quick"><strong>Orthomosaic (CPU)</strong><p>Chất lượng xuất độc lập với chất lượng căn chỉnh. Dùng lại camera đã căn chỉnh, định vị GPS/UTM và DEM thưa. Ảnh gốc được đọc từng ảnh, chiếu theo thông số ống kính; không chạy lại COLMAP và không phóng to TIFF xem nhanh.</p><label>Chất lượng bình đồ<select aria-label="Chất lượng bình đồ" value={quickGsd} disabled={busy} onChange={e=>setQuickGsd(e.target.value)}><option value="0">Xem nhanh — từ ảnh căn chỉnh, ≥25 cm/px</option><option value="0.10">Trung bình — từ ảnh gốc, ≥10 cm/px</option><option value="0.05">Cao — từ ảnh gốc, ≥5 cm/px (khuyên dùng)</option><option value="0.03">Rất cao — từ ảnh gốc, ≥3 cm/px</option></select></label>
 <p className="studio-photo-muted">{quickGsd==="0"?"Dùng ảnh đã khử méo độ phân giải thấp.":"Đọc ảnh gốc với mô hình ống kính; giải mã ở độ phân giải đủ cho GSD. Tối đa 16 triệu pixel, GSD tự tăng nếu vùng rộng hoặc ảnh không đủ chi tiết. Cần RAM trống "+(quickGsd==="0.03"?"1,5":"1")+" GiB."} Đây vẫn là bình đồ từ DEM thưa, chưa được kiểm tra độc lập bằng GCP.</p>
 <div className="studio-photo-primary"><Button disabled={busy||!currentSparse||draftDirty} onClick={()=>void run(QUICK_STAGE,async id=>{const r=await desktop.photoQuickOrtho(handle,id,currentSparse!.job_id,Number(quickGsd),quickGsd!=="0");if(alive.current){onPreview(r);setNotice("Đã tạo bình đồ "+(r.quick?.source_mode==="original_calibrated"?"từ ảnh gốc":"xem nhanh")+" · "+(r.quick?.gsd??0).toFixed(3)+" m/px · EPSG:"+r.result.epsg+". Xem trên bản đồ hoặc xuất GeoTIFF ở mục kết quả.");}},id=>desktop.photoQuickStatus(handle,id))}>Tạo bình đồ từ GPS</Button></div>
 {!currentSparse&&<p className="studio-photo-muted">Cần mô hình căn chỉnh ảnh trước.</p>}</div>}
 <details><summary>Điểm khống chế GCP và kiểm tra độc lập</summary><p>GCP và checkpoint độc lập; engine hiện hỗ trợ UTM. VN-2000/RTK/PPK chưa được xác nhận trong luồng này.</p>
 {currentSparse&&<PhotoGcpEditor key={sparseId} handle={handle} sparse={currentSparse} onDirty={setDraftDirty} onLifecycle={onDraftLifecycle} reviewRef={markReview}/>}
 <Button disabled={busy||!currentSparse} onClick={()=>void run("Kiểm tra GCP",async id=>{const r=await desktop.photoAlign(handle,id,sparseId);if(r)setAlignmentId(r.job_id)})}>Nhập GCP JSON và căn chỉnh</Button>
 {matchingAlignments.length>0&&<label>Kết quả căn chỉnh <select value={currentAlignment?.job_id??""} disabled={busy} onChange={e=>setAlignmentId(e.target.value)}>{matchingAlignments.map((r,i)=><option key={r.job_id} value={r.job_id}>Căn chỉnh {i+1} · EPSG:{r.epsg}</option>)}</select></label>}
 {currentAlignment&&currentSparse&&<PhotoAccuracyReport key={currentSparse.job_id+":"+currentAlignment.job_id} model={currentSparse}
  current={currentAlignment} alignments={matchingAlignments} busy={busy}
  reviewMark={(id,role)=>markReview.current?.openMark(id,role)??"Trình xem ảnh đang tải."}/>}
 {currentSparse&&<PhotoGeorefPanel key={sparseId} handle={handle} sparse={currentSparse} blocked={busy||draftDirty} onBusy={setGeorefBusy}/>}
 {currentSparse&&<PhotoProcessingReport key={currentSparse.job_id} handle={handle} sparse={currentSparse} alignment={currentAlignment} busy={busy} run={run}
  product={currentProduct}/>}
 </details></section>
 <section id={stagePrefix+"-dense"} data-photo-step="surface"><h3>4. Đám mây điểm, DSM và bình đồ ảnh</h3><p>Linux với CUDA provider được cấu hình và xác nhận. Nhập lưới theo CRS của nguồn tham chiếu đã chọn.</p>{!caps?.photo_dense&&<p>{caps?.photo_dense_reason?"GPU dense chưa khả dụng: "+explain(caps.photo_dense_reason):"GPU dense chưa khả dụng trên host này."}</p>}
 <div className="studio-photo-grid">{(["origin_x","origin_y","gsd","width","height","min_coverage"] as const).map(k=><label key={k}>{{origin_x:"Gốc X",origin_y:"Gốc Y",gsd:"GSD (m)",width:"Rộng (px)",height:"Cao (px)",min_coverage:"Độ phủ tối thiểu"}[k]}<input type="number" step="any" value={grid[k]} disabled={busy} onChange={e=>setGrid(v=>({...v,[k]:e.target.value}))}/></label>)}</div>
 {matchingRuns.length>0&&<label>Nguồn tham chiếu <select value={denseRun?.job_id??""} disabled={busy} onChange={e=>setDenseSource(e.target.value)}>
  <option value="" disabled={!currentAlignment}>{currentAlignment?"Căn chỉnh GCP đang chọn · EPSG:"+currentAlignment.epsg:"Căn chỉnh GCP (chưa có)"}</option>
  {matchingRuns.map(r=><option key={r.job_id} value={r.job_id}>{runLabel(r)}</option>)}
 </select></label>}
 <Button disabled={busy||!(denseRun||currentAlignment)||!caps?.photo_dense} onClick={()=>void run(DENSE_STAGE,async id=>{const r=await desktop.photoDense(handle,id,denseRun?null:currentAlignment!.job_id,denseRun?.job_id??null,parseGrid(grid));if(alive.current){setProductId(r.job_id);onPreview(r)}},id=>desktop.photoDenseStatus(handle,id))}>Tạo sản phẩm</Button>
 </section>
 <section id={stagePrefix+"-products"} data-photo-step="products"><h3>5. Xem và xuất sản phẩm</h3><label>Sản phẩm <select value={productId} onChange={e=>{setProductId(e.target.value);setView("none")}} disabled={busy}>{products.map((r,i)=><option key={r.job_id} value={r.job_id}>Sản phẩm {i+1} · EPSG:{r.epsg} · {r.points.toLocaleString("vi-VN")} điểm{r.optimized_id?" · Tối ưu camera":""}</option>)}</select></label>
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
 </div>;
}
