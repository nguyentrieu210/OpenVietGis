import {useEffect,useRef,useState,useId} from "react";
import {Button} from "../ui/primitives";
import PhotoGcpEditor,{type PhotoMarkReview} from "./PhotoGcpEditor";
import PhotoCloudPanel from "./PhotoCloudPanel";
import PhotoAccuracyReport from "./PhotoAccuracyReport";
import PhotoTerrainPanel from "./PhotoTerrainPanel";
import {desktop,type Capabilities,type PhotoSparseReceipt,type PhotoAlignmentReceipt,type PhotoProduct,type PhotoSparseProgress,type PhotoRenderReceipt} from "./transport";
import type {StudioDocumentLifecycle} from "./StudioShell";
const defaultGrid={origin_x:"",origin_y:"",gsd:"0.05",width:"1000",height:"1000",min_coverage:"0.5"};
export function parseGrid(grid:typeof defaultGrid){
 const g={origin_x:Number(grid.origin_x),origin_y:Number(grid.origin_y),gsd:Number(grid.gsd),width:Number(grid.width),height:Number(grid.height),min_coverage:Number(grid.min_coverage)};
 if(Object.values(grid).some(v=>!v.trim())||!Object.values(g).every(Number.isFinite)||!Number.isInteger(g.width)||!Number.isInteger(g.height)||g.width<=0||g.height<=0||g.width*g.height>16000000||g.gsd<=0||g.min_coverage<=0||g.min_coverage>1)throw Error("Lưới xử lý không hợp lệ");
 return g;
}
export default function PhotoPipeline({handle,hasDataset,blocked,onBusy,onPreview,onDraftDirty,onDraftLifecycle}:{handle:string;onDraftDirty?:(value:boolean)=>void;onDraftLifecycle?:(api:StudioDocumentLifecycle|null)=>void;hasDataset:boolean;blocked:boolean;onBusy:(v:boolean)=>void;onPreview:(r:PhotoRenderReceipt)=>void}){
 const [caps,setCaps]=useState<Capabilities>(),[sparse,setSparse]=useState<PhotoSparseReceipt[]>([]),[alignments,setAlignments]=useState<PhotoAlignmentReceipt[]>([]),[products,setProducts]=useState<PhotoProduct[]>([]);
 const [sparseId,setSparseId]=useState(""),[alignmentId,setAlignmentId]=useState(""),[productId,setProductId]=useState("");
 const [ordered,setOrdered]=useState(true),[stage,setStage]=useState(""),[progress,setProgress]=useState<PhotoSparseProgress|null>(null),[grid,setGrid]=useState(defaultGrid);
 const [view,setView]=useState<"none"|"cloud"|"terrain">("none"),[dtm,setDtm]=useState(false),[tiles,setTiles]=useState(false),[notice,setNotice]=useState(""),[error,setError]=useState("");
 const request=useRef<string|null>(null),alive=useRef(true);
 const viewer=useRef<HTMLDialogElement>(null);
 const markReview=useRef<PhotoMarkReview>(null);

 const stagePrefix=useId();
 const [draftDirty,setDraftDirty]=useState(false);
 useEffect(()=>{onDraftDirty?.(draftDirty);return()=>onDraftDirty?.(false)},[draftDirty,onDraftDirty]);
 const reload=async()=>{const [s,a,p]=await Promise.all([desktop.photoSparseList(handle),desktop.photoAlignments(handle),desktop.photoProducts(handle)]);if(alive.current){setSparse(s);setAlignments(a);setProducts(p);setSparseId(v=>s.some(x=>x.job_id===v)?v:s[0]?.job_id??"");setAlignmentId(v=>a.some(x=>x.job_id===v)?v:a[0]?.job_id??"");setProductId(v=>p.some(x=>x.job_id===v)?v:p[0]?.job_id??"")}};
 useEffect(()=>{alive.current=true;void desktop.capabilities().then(c=>{if(alive.current)setCaps(c)}).catch(e=>{if(alive.current)setError(String(e))});void reload().catch(e=>{if(alive.current)setError(String(e))});return()=>{alive.current=false;if(request.current)void desktop.photoCancel(handle,request.current).catch(()=>{})}},[handle]);
 const run=async(name:string,fn:(id:string)=>Promise<void>,poll?:(id:string)=>Promise<PhotoSparseProgress|null>)=>{
  if(blocked||request.current)return;const id=crypto.randomUUID();request.current=id;onBusy(true);setStage(name);setError("");setNotice("");setProgress(null);
  const timer=poll?setInterval(()=>{void poll(id).then(p=>{if(alive.current&&request.current===id&&p)setProgress(p)}).catch(()=>{})},500):undefined;
  try{await fn(id);await reload()}catch(e){if(alive.current)setError(String(e))}finally{clearInterval(timer);request.current=null;if(alive.current){onBusy(false);setStage("");setProgress(null)}}
 };
 const busy=blocked||!!stage;
 const currentSparse=sparse.find(r=>r.job_id===sparseId);
 const matchingAlignments=alignments.filter(r=>r.sparse_id===currentSparse?.job_id&&r.model_sha256===currentSparse.model_sha256);
 const currentAlignment=matchingAlignments.find(r=>r.job_id===alignmentId)??matchingAlignments[0];
 return <div className="studio-photo-steps">
 <nav className="studio-photo-ribbon" aria-label="Các bước xử lý"><button onClick={()=>document.getElementById(stagePrefix+"-align")?.scrollIntoView({block:"nearest"})}>Căn chỉnh ảnh</button><button onClick={()=>document.getElementById(stagePrefix+"-gcp")?.scrollIntoView({block:"nearest"})}>Điểm khống chế</button><button onClick={()=>document.getElementById(stagePrefix+"-dense")?.scrollIntoView({block:"nearest"})}>Tạo bề mặt</button><button onClick={()=>document.getElementById(stagePrefix+"-products")?.scrollIntoView({block:"nearest"})}>Sản phẩm</button></nav>
 <section id={stagePrefix+"-align"}><h3>Căn chỉnh ảnh</h3><p>Ghép các ảnh chồng phủ để xác định vị trí camera và dựng mô hình điểm thưa.</p>
 {!caps?.photo_sparse&&<p>Chưa khả dụng trên host này (Windows/macOS hoặc chưa cấu hình COLMAP).</p>}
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
 </section>
 <section id={stagePrefix+"-dense"}><h3>Đám mây điểm, DSM và bình đồ ảnh</h3><p>Linux với CUDA provider được cấu hình và xác nhận. Nhập lưới theo CRS của kết quả GCP.</p>{!caps?.photo_dense&&<p>GPU dense chưa khả dụng trên host này.</p>}
 <div className="studio-photo-grid">{(["origin_x","origin_y","gsd","width","height","min_coverage"] as const).map(k=><label key={k}>{{origin_x:"Gốc X",origin_y:"Gốc Y",gsd:"GSD (m)",width:"Rộng (px)",height:"Cao (px)",min_coverage:"Độ phủ tối thiểu"}[k]}<input type="number" step="any" value={grid[k]} disabled={busy} onChange={e=>setGrid(v=>({...v,[k]:e.target.value}))}/></label>)}</div>
 <Button disabled={busy||!currentAlignment||!caps?.photo_dense} onClick={()=>void run("Dense cloud / DSM / Ortho",async id=>{const r=await desktop.photoDense(handle,id,currentAlignment!.job_id,parseGrid(grid));if(alive.current)onPreview(r)},id=>desktop.photoDenseStatus(handle,id))}>Tạo sản phẩm</Button>
 </section>
 <section id={stagePrefix+"-products"}><h3>Xem và xuất sản phẩm</h3><label>Sản phẩm <select value={productId} onChange={e=>{setProductId(e.target.value);setView("none")}} disabled={busy}>{products.map((r,i)=><option key={r.job_id} value={r.job_id}>Sản phẩm {i+1} · EPSG:{r.epsg} · {r.points.toLocaleString("vi-VN")} điểm</option>)}</select></label>
 <Button disabled={!productId} aria-pressed={view==="cloud"} onClick={()=>{setView("cloud");viewer.current?.showModal()}}>Đám mây điểm</Button><Button disabled={!productId} aria-pressed={view==="terrain"} onClick={()=>{setView("terrain");viewer.current?.showModal()}}>Địa hình 3D</Button>
 <dialog ref={viewer} className="studio-survey-dialog studio-product-dialog" aria-label="Xem sản phẩm Flycam" onClose={()=>setView("none")}>
 <header className="studio-survey-header"><strong>{view==="cloud"?"Đám mây điểm":"Địa hình 3D"}</strong><span>EPSG:{products.find(r=>r.job_id===productId)?.epsg??"—"}</span><button onClick={()=>viewer.current?.close()}>Đóng</button></header>
 <div className="studio-product-viewport">{productId&&view==="cloud"&&<PhotoCloudPanel handle={handle} productId={productId}/>}{productId&&view==="terrain"&&<PhotoTerrainPanel handle={handle} productId={productId}/>}</div>
 </dialog>
 <label><input type="checkbox" checked={dtm} onChange={e=>setDtm(e.target.checked)}/> Thêm DTM ứng viên</label><label><input type="checkbox" checked={tiles} onChange={e=>setTiles(e.target.checked)}/> Thêm 3D Tiles ứng viên</label>
 <Button disabled={busy||!productId} onClick={()=>void run("Xuất DSM/DTM",async id=>{const r=await desktop.photoExportProducts(handle,id,productId,dtm,tiles);if(r)setNotice("Đã xuất "+r)})}>Xuất GeoTIFF / sản phẩm</Button><p>Không cam kết LAS/LAZ/COG hay mesh texture khi engine chưa có export.</p>
 </section>
 {stage&&<div role="status">{stage} · {progress?.total?<><progress aria-label="Tiến độ xử lý" max={progress.total} value={progress.completed}/> {progress.completed}/{progress.total} · pha {progress.phase}</>:"Đang xử lý…"}<Button onClick={()=>{if(request.current)void desktop.photoCancel(handle,request.current).catch(e=>setError(String(e)))}}>Hủy xử lý</Button></div>}
 {notice&&<p role="status">{notice}</p>}{error&&<p role="alert">{error}</p>}
 </div>;
}