import {useEffect,useRef,useState} from "react";
import PhotoGcpEditor from "./PhotoGcpEditor";
import PhotoCloudPanel from "./PhotoCloudPanel";
import PhotoTerrainPanel from "./PhotoTerrainPanel";
import {desktop,type PhotoInventory,type PhotoDataset,type PhotoProgress,type PhotoRenderProgress,type PhotoRenderReceipt,type PhotoSparseProgress,type PhotoSparseReceipt,type PhotoAlignmentReceipt,type PhotoDenseGrid,type PhotoProduct} from "./transport";

export default function PhotoWorkspacePanel({handle,selected,onSelect}:{handle:string;selected?:string;onSelect:(id:string|undefined)=>void}){
 const [inventory,setInventory]=useState<PhotoInventory|null>(null);
 const [busy,setBusy]=useState(false),[error,setError]=useState("");
 const alive=useRef(true),locked=useRef(false);
 const [dataset,setDataset]=useState<PhotoDataset|null>(null),[progress,setProgress]=useState<PhotoProgress|null>(null);
 const request=useRef<string|null>(null);
 const [renders,setRenders]=useState<PhotoRenderReceipt[]>([]),[renderProgress,setRenderProgress]=useState<PhotoRenderProgress|null>(null);
 const [rendering,setRendering]=useState(false);
 const [ordered,setOrdered]=useState(false),[sparse,setSparse]=useState<PhotoSparseReceipt|null>(null),[sparseProgress,setSparseProgress]=useState<PhotoSparseProgress|null>(null),[reconstructing,setReconstructing]=useState(false);
 const [saved,setSaved]=useState<PhotoSparseReceipt[]>([]),[alignment,setAlignment]=useState<PhotoAlignmentReceipt|null>(null),[aligning,setAligning]=useState(false);
 const [products,setProducts]=useState<PhotoProduct[]>([]),[cloudId,setCloudId]=useState(""),[terrainId,setTerrainId]=useState(""),[exportStatus,setExportStatus]=useState("");
 const exportProduct=async(p:PhotoProduct,dtm:boolean,tiles=false)=>{
  if(locked.current)return;locked.current=true;setBusy(true);setError("");setExportStatus("");
  const id=crypto.randomUUID();request.current=id;
  try{const name=await desktop.photoExportProducts(handle,id,p.job_id,dtm,tiles);if(alive.current&&name)setExportStatus("Đã xuất "+name);}
  catch(e){if(alive.current)setError(String(e));}finally{request.current=null;locked.current=false;if(alive.current)setBusy(false);}
 };
 const [alignments,setAlignments]=useState<PhotoAlignmentReceipt[]>([]);
 const [denseRunning,setDenseRunning]=useState(false),[denseProgress,setDenseProgress]=useState<PhotoSparseProgress|null>(null);
 const [grid,setGrid]=useState<Record<keyof PhotoDenseGrid,string>>({origin_x:"",origin_y:"",gsd:"0.05",width:"",height:"",min_coverage:"0.5"});
 const dense=async()=>{
  if(locked.current||!alignment||renders.length>=4)return;
  const g=Object.fromEntries(Object.entries(grid).map(([k,v])=>[k,v.trim()===""?NaN:Number(v)])) as PhotoDenseGrid;
  if(!Object.values(g).every(Number.isFinite)||g.gsd<=0||!Number.isSafeInteger(g.width)||!Number.isSafeInteger(g.height)||g.width<1||g.height<1||g.width*g.height>16_000_000||g.min_coverage<=0||g.min_coverage>1){setError("Lưới đầu ra không hợp lệ (tối đa 16 triệu pixel).");return;}
  locked.current=true;setBusy(true);setDenseRunning(true);setDenseProgress(null);setError("");
  const id=crypto.randomUUID();request.current=id;
  const timer=setInterval(()=>{void desktop.photoDenseStatus(handle,id).then(p=>{if(alive.current&&request.current===id&&p)setDenseProgress(p)}).catch(()=>{})},400);
  try{const q=await desktop.photoDense(handle,id,alignment.job_id,g);if(alive.current&&request.current===id){setRenders(v=>[...v,q]);onSelect(q.job_id);void desktop.photoProducts(handle).then(v=>{if(alive.current)setProducts(v)}).catch(e=>{if(alive.current)setError(String(e))});}}
  catch(e){if(alive.current)setError(String(e));}
  finally{clearInterval(timer);request.current=null;locked.current=false;if(alive.current){setBusy(false);setDenseRunning(false);setDenseProgress(null);}}
 };
 const align=async()=>{
  if(locked.current||!sparse)return;
  locked.current=true;setBusy(true);setAligning(true);setError("");setAlignment(null);
  const id=crypto.randomUUID();request.current=id;
  try{const q=await desktop.photoAlign(handle,id,sparse.job_id);if(alive.current&&q){setAlignment(q);setAlignments(v=>[...v,q]);}}
  catch(e){if(alive.current)setError(String(e));}
  finally{request.current=null;locked.current=false;if(alive.current){setBusy(false);setAligning(false);}}
 };
 const reconstruct=async()=>{
  if(locked.current||!dataset)return;
  locked.current=true;setBusy(true);setReconstructing(true);setError("");setSparseProgress(null);
  const id=crypto.randomUUID();request.current=id;
  const timer=setInterval(()=>{void desktop.photoSparseStatus(handle,id).then(p=>{if(alive.current&&request.current===id&&p)setSparseProgress(p)}).catch(()=>{})},400);
  try{const result=await desktop.photoSparse(handle,id,ordered);if(alive.current){setSparse(result);setSaved(v=>[...v,result]);setAlignment(null);}}
  catch(e){if(alive.current)setError(String(e));}
  finally{clearInterval(timer);request.current=null;locked.current=false;if(alive.current){setBusy(false);setReconstructing(false);setSparseProgress(null);}}
 };
 useEffect(()=>{alive.current=true;setProducts([]);setCloudId("");setTerrainId("");void desktop.photoProducts(handle).then(v=>{if(alive.current)setProducts(v)}).catch(e=>{if(alive.current)setError(String(e))});setAlignments([]);void desktop.photoAlignments(handle).then(v=>{if(alive.current)setAlignments(v)}).catch(e=>{if(alive.current)setError(String(e))});setSaved([]);setSparse(null);setAlignment(null);void desktop.photoSparseList(handle).then(v=>{if(alive.current)setSaved(v)}).catch(e=>{if(alive.current)setError(String(e))});void desktop.photoPreviews(handle).then(v=>{if(alive.current)setRenders(v)}).catch(e=>{if(alive.current)setError(String(e))});void desktop.photoDataset(handle).then(d=>{if(alive.current)setDataset(d)}).catch(e=>{if(alive.current)setError(String(e))});return()=>{alive.current=false;if(request.current)void desktop.photoCancel(handle,request.current).catch(()=>{})}},[handle]);
 const stage=async()=>{
  if(locked.current||dataset)return;
  locked.current=true;setBusy(true);setError("");setProgress(null);
  const id=crypto.randomUUID();request.current=id;
  const timer=setInterval(()=>{void desktop.photoStatus(handle,id).then(p=>{if(alive.current&&request.current===id&&p)setProgress(p)}).catch(()=>{})},250);
  try{const d=await desktop.photoStage(handle,id);if(alive.current&&d)setDataset(d);}
  catch(e){if(alive.current)setError(String(e));}
  finally{clearInterval(timer);request.current=null;locked.current=false;if(alive.current){setBusy(false);setProgress(null);}}
 };
 const render=async()=>{
  if(locked.current)return;
  locked.current=true;setBusy(true);setRendering(true);setError("");setRenderProgress(null);
  const id=crypto.randomUUID();request.current=id;
  const timer=setInterval(()=>{void desktop.photoRenderStatus(handle,id).then(p=>{if(alive.current&&request.current===id&&p)setRenderProgress(p)}).catch(()=>{})},400);
  try{const r=await desktop.photoRenderPrepared(handle,id);if(alive.current&&r)setRenders(v=>[...v,r]);}
  catch(e){if(alive.current)setError(String(e));}
  finally{clearInterval(timer);request.current=null;locked.current=false;if(alive.current){setBusy(false);setRendering(false);setRenderProgress(null);}}
 };
 const inspect=async()=>{
  if(locked.current)return;locked.current=true;setBusy(true);setError("");
  try{const result=await desktop.photoInspect(handle);if(alive.current&&result)setInventory(result);}
  catch(e){if(alive.current)setError(String(e));}
  finally{locked.current=false;if(alive.current)setBusy(false);}
 };
 return <details>
  <summary>Ghép ảnh flycam · Photogrammetry</summary>
  <p>Kiểm tra ảnh JPEG cục bộ trước khi xử lý. Không tải ảnh lên mạng, không sửa ảnh gốc.</p>
  <button disabled={busy} onClick={()=>void inspect()}>{busy?"Đang kiểm tra…":"Chọn ảnh flycam"}</button>
  <button disabled={busy||!!dataset} onClick={()=>void stage()}>Lưu bộ ảnh vào dự án (tối đa 8 GiB)</button>
  {busy&&request.current&&<button onClick={()=>{if(request.current)void desktop.photoCancel(handle,request.current).catch(e=>setError(String(e)) )}}>{denseRunning?"Hủy tái dựng dense":aligning?"Hủy căn chỉnh":reconstructing?"Hủy tái tạo":rendering?"Hủy render":"Hủy nhập ảnh"}</button>}
  {progress&&<div role="status"><progress max={Math.max(1,progress.total_bytes)} value={progress.copied}/><span>{progress.completed}/{progress.total_files} ảnh · {(progress.copied/1024**2).toFixed(1)} MiB</span></div>}
  {dataset&&<p>Đã lưu {dataset.count} ảnh · {(dataset.bytes/1024**2).toFixed(1)} MiB · SHA-256 {dataset.manifest_sha256.slice(0,12)}…</p>}
  {inventory&&<dl>
   <dt>Số ảnh</dt><dd>{inventory.count.toLocaleString("vi-VN")}</dd>
   <dt>Dung lượng</dt><dd>{(inventory.bytes/1024**2).toFixed(1)} MiB</dd>
   <dt>Tổng pixel</dt><dd>{(inventory.pixels/1e6).toFixed(1)} MP</dd>
   <dt>Kích thước</dt><dd>{inventory.min_width}–{inventory.max_width} × {inventory.min_height}–{inventory.max_height} px</dd>
   <dt>Ảnh có GPS</dt><dd>{inventory.gps_count}/{inventory.count}</dd>
   <dt>EXIF cần kiểm tra</dt><dd>{inventory.metadata_errors}</dd>
   <dt>Hướng ảnh khác mặc định</dt><dd>{inventory.non_default_orientation}</dd>
  </dl>}
  <section>
   <h3>Tái tạo camera từ ảnh gốc</h3>
   <p>Thử nghiệm Linux với COLMAP do quản trị viên cấu hình. Chưa phải ghép ảnh hoàn chỉnh; bước này tạo mô hình camera và ảnh đã khử méo.</p>
   <label><input type="checkbox" checked={ordered} disabled={busy} onChange={e=>setOrdered(e.target.checked)}/> Ảnh đã nhập theo thứ tự bay (bắt buộc nếu trên 250 ảnh)</label>
   <button disabled={busy||!dataset} onClick={()=>void reconstruct()}>Tái tạo camera</button>
   {reconstructing&&<p role="status">{["Đang kiểm tra","Sao chép ảnh","Tái tạo sparse","Khử méo","Chờ căn chỉnh tọa độ"][sparseProgress?.phase??0]??"Đang xử lý"} {sparseProgress?.total?<progress max={sparseProgress.total} value={sparseProgress.completed}/>:null}</p>}
   {saved.length>0&&<label>Mô hình đã lưu <select disabled={busy} value={sparse?.job_id??""} onChange={e=>{setSparse(saved.find(v=>v.job_id===e.target.value)??null);setAlignment(null);}}><option value="">Chọn mô hình</option>{saved.map(v=><option key={v.job_id} value={v.job_id}>{v.job_id.slice(0,8)} · {v.registered}/{v.total} ảnh</option>)}</select></label>}
   {sparse&&<p>Đã đăng ký {sparse.registered}/{sparse.total} ảnh · Model {sparse.model_sha256.slice(0,12)}… · Cần căn chỉnh tọa độ và tạo bề mặt trước khi ghép ảnh.</p>}
  </section>
  <section>
   <h3>Căn chỉnh GCP và kiểm tra độc lập</h3>
   {sparse&&!busy&&<PhotoGcpEditor key={sparse.job_id} handle={handle} sparse={sparse}/>}
   <p>Chọn JSON GCP đã chuẩn bị cho đúng model SHA-256, tọa độ WGS84 UTM (E, N, Z) và điểm ảnh trên ảnh đã khử méo. Cần ít nhất 3 điểm khống chế, 3 điểm kiểm tra độc lập và 3 ảnh/điểm.</p>
   <button disabled={busy||!sparse} onClick={()=>void align()}>Nhập GCP và kiểm tra</button>
   {aligning&&<p role="status">Đang xác minh model và tính sai số…</p>}
   {sparse&&alignments.some(a=>a.sparse_id===sparse.job_id)&&<label>Kết quả GCP đã lưu <select disabled={busy} value={alignment?.job_id??""} onChange={e=>setAlignment(alignments.find(v=>v.job_id===e.target.value)??null)}><option value="">Chọn kết quả</option>{alignments.filter(v=>v.sparse_id===sparse.job_id).map(v=><option key={v.job_id} value={v.job_id}>{v.job_id.slice(0,8)} · EPSG:{v.epsg}</option>)}</select></label>}
   {alignment&&<p role="status">Đạt ngưỡng trong tệp nhập · EPSG:{alignment.epsg} · {alignment.control_count} điểm khống chế · {alignment.check_count} checkpoint · RMSE XY {alignment.xy_rmse.toFixed(3)} m · RMSE Z {alignment.z_rmse.toFixed(3)} m · Max 3D {alignment.max_3d.toFixed(3)} m · {alignment.rejected_controls.length} điểm khống chế bị loại. Kết quả đã lưu; sẽ kiểm tra lại từ dữ liệu GCP trước khi chạy dense.</p>}
  </section>
  <section>
   <h3>Tái dựng dense và ghép ảnh từ mô hình đã căn chỉnh</h3>
   <p>Linux, CUDA provider được quản trị viên xác nhận. Khai báo lưới đầu ra theo EPSG của GCP; góc trên trái là Easting/Northing, kích thước tính theo pixel.</p>
   {([["origin_x","Easting góc trái (m)"],["origin_y","Northing góc trên (m)"],["gsd","GSD (m/pixel)"],["width","Rộng (pixel)"],["height","Cao (pixel)"],["min_coverage","Độ phủ DSM tối thiểu (0–1)"]] as const).map(([key,label])=><label key={key} style={{display:"block"}}>{label} <input type="number" step="any" disabled={busy} value={grid[key]} onChange={e=>setGrid(v=>({...v,[key]:e.target.value}))}/></label>)}
   <button disabled={busy||!alignment||renders.length>=4} onClick={()=>void dense()}>Tái dựng dense → DSM → orthomosaic</button>
   {denseRunning&&<p role="status">{["Kiểm tra model và GCP","Tái dựng cloud","Tạo DSM","Render tile","Hoàn tất"][denseProgress?.phase??0]??"Đang xử lý"} {denseProgress?.total?<progress max={denseProgress.total} value={denseProgress.completed}/>:null}</p>}
   <p>Cloud PLY và DSM raw được lưu trong dự án. Bản xem trước không thay thế nghiệm thu khảo sát hoặc bộ sản phẩm DTM/mesh/COG.</p>
  </section>
  <section>
   <h3>Render CPU thử nghiệm</h3>
   <p>Chọn thư mục bộ dữ liệu đã chuẩn bị (manifest.json, camera pinhole, DEM và ảnh đã khử méo). Không nhận trực tiếp ảnh flycam thô.</p>
   <button disabled={busy||renders.length>=4} onClick={()=>void render()}>Render bộ ảnh đã chuẩn bị</button>
   {rendering&&<p role="status">{renderProgress?.total_tiles?<><progress max={renderProgress.total_tiles} value={renderProgress.completed_tiles}/> {renderProgress.completed_tiles}/{renderProgress.total_tiles} tile đã ghi</>:"Đang chọn hoặc kiểm tra bộ dữ liệu…"}</p>}
   {renders.map(r=><p key={r.job_id}><button aria-pressed={selected===r.job_id} onClick={()=>onSelect(selected===r.job_id?undefined:r.job_id)}>{selected===r.job_id?"Ẩn trên bản đồ":"Xem trên bản đồ"}</button> Preview {r.job_id.slice(0,8)} · EPSG:{r.result.epsg} · {r.result.tiles} tile · Độ phủ {(100*r.result.covered/r.result.pixels).toFixed(1)}% · {(r.result.written_bytes/1024**2).toFixed(1)} MiB</p>)}
   <p>Bản xem trước kỹ thuật cục bộ, raster XYZ lấy mẫu theo mức zoom. Chưa nghiệm thu độ chính xác tọa độ, chưa dùng đo đạc. GPU chưa bật.</p>
  </section>
  <section><h3>Sản phẩm đã tái dựng</h3>
  {products.map(p=><div key={p.job_id}><p>{p.job_id.slice(0,8)} · EPSG:{p.epsg} · {p.points.toLocaleString("vi-VN")} điểm</p><button disabled={busy} onClick={()=>void exportProduct(p,false)}>Xuất DSM GeoTIFF</button><button disabled={busy} onClick={()=>void exportProduct(p,true)}>Xuất DSM + DTM</button><button disabled={busy||p.vertical_datum!=="WGS84 ellipsoidal"||p.grid.width*p.grid.height>1_000_000} onClick={()=>void exportProduct(p,false,true)}>Xuất DSM + 3D Tiles địa hình</button><button disabled={busy} onClick={()=>setCloudId(cloudId===p.job_id?"":p.job_id)}>Xem cloud 3D</button><button disabled={busy||p.vertical_datum!=="WGS84 ellipsoidal"||p.grid.width*p.grid.height>50000} onClick={()=>setTerrainId(terrainId===p.job_id?"":p.job_id)}>Xem DSM trên Cesium</button></div>)}
  {cloudId&&!busy&&<PhotoCloudPanel key={cloudId} handle={handle} productId={cloudId}/>}
  {terrainId&&!busy&&<PhotoTerrainPanel key={terrainId} handle={handle} productId={terrainId}/>}
  {exportStatus&&<p role="status">{exportStatus}</p>}</section>
  {error&&<p role="alert">{error}</p>}
 </details>;
}