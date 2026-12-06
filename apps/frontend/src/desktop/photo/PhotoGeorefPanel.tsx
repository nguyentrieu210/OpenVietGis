import {useEffect,useRef,useState} from "react";
import {Button} from "@openvietgis/ui-react/compat";
import {desktop,photoGeoref,type GeorefAccuracy,type GeorefCameraRef,type GeorefGeoid,type GeorefHeight,type GeorefPpk,type GeorefPriorSource,type GeorefReceipt,type PhotoSparseReceipt} from "../../platform/desktop";
import {INTRINSICS,SURVEY_CRS,defaultForm,draftGcps,explainWarning,georefRequest,isGeographic,metres,type GeorefForm} from "./georef";
import {validSurveyFrame} from "../photoSurveyBook";

const ERRORS:Record<string,string>={
 GEOREF_UNANCHORED:"Chưa đủ ràng buộc: cần ít nhất 3 điểm khống chế đã đánh dấu hoặc 3 camera có vị trí",
 GEOREF_CRS_UNSUPPORTED:"Không chuyển được hệ tọa độ hoặc loại độ cao (cần lưới geoid khi đổi loại độ cao)",
 GEOREF_INVALID_INPUT:"Dữ liệu mốc hoặc thông số không hợp lệ",
 GEOREF_NOT_CONVERGED:"Bình sai không hội tụ",
 GEOREF_PPK_MISSING:"Chưa nhập PPK cho mô hình này",
 GEOREF_GEOID_MISSING:"Không tìm thấy lưới geoid đã chọn trong dự án",
 PPK_EVENT_COUNT:"Số sự kiện MRK khác số ảnh đã lưu",
 PPK_EVENT_ORDER:"Thời gian chụp không khớp thứ tự sự kiện MRK",
 PPK_INVALID_POS:"Tệp .pos không đúng định dạng RTKLIB (GPST; XYZ hoặc kinh vĩ độ thập phân)",
 PPK_INVALID_INPUT:"Tệp MRK hoặc thông số PPK không hợp lệ",
 PHOTO_MODEL_MISMATCH:"Mô hình không khớp bộ ảnh đã lưu",
 PHOTO_JOB_BUSY:"Đang có tác vụ tối ưu khác",
 PHOTO_OPTIMIZE_LIMIT:"Đã đạt giới hạn 32 lần tối ưu trong dự án: xóa bớt các thư mục kết quả cũ trong photogrammetry-optimized/ của thư mục dự án rồi chạy lại",
 RESOURCE_LIMIT:"Vượt giới hạn tài nguyên",
 CANCELLED:"Đã hủy",
};
const explain=(e:unknown)=>{const c=e instanceof Error?e.message:String(e);return ERRORS[c]?ERRORS[c]+" ("+c+")":c};
const CLASS={rtk_fixed:"RTK fixed",rtk_float:"RTK float",gnss:"GNSS",ppk_fixed:"PPK fixed",ppk_float:"PPK float"} as const;
const METADATA:Record<string,string>={EXIF_INVALID:"EXIF lỗi",EXIF_TIME_INVALID:"Giờ chụp EXIF lỗi",XMP_INVALID:"XMP lỗi"};

// zCount: rows whose Z was compared (camera priors without a height are not).
function AccuracyRow({label,a,zCount=a.count}:{label:string;a:GeorefAccuracy;zCount?:number}){
 return <tr><th scope="row">{label}</th><td>{a.count}</td><td>{metres(a.rmse_m[0])}</td><td>{metres(a.rmse_m[1])}</td><td>{zCount?metres(a.rmse_m[2]):"—"}</td><td>{metres(a.rmse_xy_m)}</td><td>{zCount===a.count?metres(a.rmse_3d_m):"—"}</td><td>{metres(a.max_3d_m)}</td></tr>;
}
function GeorefReportView({receipt}:{receipt:GeorefReceipt}){
 const r=receipt.report;
 const axes=isGeographic(r.gcp_crs.epsg)?["ΔĐông","ΔBắc","ΔCao"]:["ΔX (E)","ΔY (N)","ΔZ"];
 return <section aria-label="Báo cáo tối ưu camera">
  <p>{r.cameras} camera · {r.tie_points.toLocaleString("vi-VN")} điểm liên kết · {r.iterations} vòng lặp · sai số chiếu lại {r.reprojection_rmse_px.toFixed(3)} px · GCP EPSG:{r.gcp_crs.epsg} → đầu ra EPSG:{r.output_crs.epsg}, {r.output_crs.height==="orthometric"?"độ cao chuẩn":"độ cao elipxoit"}{r.geoid_sha256?" · geoid "+r.geoid_sha256.slice(0,8):""}</p>
  {r.cameras_dropped.length>0&&<p>{r.cameras_dropped.length} camera bị loại vì có dưới 6 quan sát.</p>}
  {r.warnings.map(w=><p key={w} role="note">{explainWarning(w)}</p>)}
  <table className="studio-georef-table"><caption>Độ chính xác (m)</caption>
   <thead><tr><th/><th>Số điểm</th><th>RMSE {axes[0]}</th><th>RMSE {axes[1]}</th><th>RMSE {axes[2]}</th><th>RMSE XY</th><th>RMSE 3D</th><th>Lớn nhất 3D</th></tr></thead>
   <tbody><AccuracyRow label="Khống chế" a={r.control}/><AccuracyRow label="Kiểm tra độc lập" a={r.check}/>{r.camera_prior.count>0&&<AccuracyRow label="Vị trí camera" a={r.camera_prior} zCount={r.camera_prior_z??0}/>}</tbody>
  </table>
  <table className="studio-georef-table"><caption>Sai số từng mốc: ước tính − đo (m)</caption>
   <thead><tr><th>Mốc</th><th>Vai trò</th><th>Ảnh</th><th>{axes[0]}</th><th>{axes[1]}</th><th>{axes[2]}</th><th>3D</th><th>Chiếu lại (px)</th></tr></thead>
   <tbody>{r.gcps.map(g=><tr key={g.id}><td>{g.id}</td><td>{g.role==="control"?"Khống chế":"Kiểm tra"}</td><td>{g.images}</td><td>{metres(g.delta_m?.[0])}</td><td>{metres(g.delta_m?.[1])}</td><td>{metres(g.delta_m?.[2])}</td><td>{metres(g.distance_m)}</td><td>{metres(g.reprojection_rmse_px,2)}</td></tr>)}</tbody>
  </table>
  {r.intrinsics.map((c,i)=><p key={i}>Camera {c.width}×{c.height} ({c.images} ảnh): f {c.intrinsics.f.toFixed(2)} px · cx {c.intrinsics.cx.toFixed(2)} · cy {c.intrinsics.cy.toFixed(2)} · k {c.intrinsics.k.map(v=>v.toExponential(3)).join(", ")} · p {c.intrinsics.p.map(v=>v.toExponential(3)).join(", ")}</p>)}
  <small>Báo cáo và mô hình: photogrammetry-optimized/{receipt.job_id}/ (report.json, georef.json, model-text)</small>
 </section>;
}
function CameraTable({cameras}:{cameras:GeorefCameraRef[]}){
 return <>
  <p>{cameras.length} ảnh · {cameras.filter(c=>c.view_id!==null).length} đã tái dựng · {cameras.filter(c=>c.prior).length} có vị trí</p>
  <div className="studio-georef-scroll"><table className="studio-georef-table">
   <thead><tr><th>Ảnh</th><th>Tái dựng</th><th>Giờ máy ảnh</th><th>Vĩ độ</th><th>Kinh độ</th><th>Độ cao (m)</th><th>Nguồn</th><th>σ Đông/Bắc/Cao (m)</th><th>Gimbal Y/P/R (°)</th><th>Lỗi metadata</th></tr></thead>
   <tbody>{cameras.map(c=><tr key={c.name}>
    <td>{c.name}</td><td>{c.view_id===null?"—":"✓"}</td>
    <td>{c.captured_ns===null?"—":new Date(c.captured_ns/1e6).toISOString().replace("T"," ").slice(0,23)}</td>
    <td>{c.prior?c.prior.lat.toFixed(8):"—"}</td><td>{c.prior?c.prior.lon.toFixed(8):"—"}</td><td>{metres(c.prior?.altitude_m)}</td>
    <td>{c.prior?CLASS[c.prior.class]:"—"}{c.drone&&typeof c.drone.rtk_flag==="number"?" · cờ "+c.drone.rtk_flag:""}</td>
    <td>{c.prior?c.prior.sigma_m.map(v=>v.toFixed(3)).join(" / "):"—"}</td>
    <td>{c.drone?.gimbal_ypr_deg?c.drone.gimbal_ypr_deg.map(v=>v.toFixed(1)).join(" / "):"—"}</td>
    <td>{c.warnings.map(w=>METADATA[w]??w).join(", ")||"—"}</td>
   </tr>)}</tbody>
  </table></div>
 </>;
}

export default function PhotoGeorefPanel({handle,sparse,blocked,onBusy}:{handle:string;sparse:PhotoSparseReceipt;blocked:boolean;onBusy:(value:boolean)=>void}){
 const [form,setForm]=useState<GeorefForm>(defaultForm());
 const [draftFrame,setDraftFrame]=useState("");
 const [cameras,setCameras]=useState<GeorefCameraRef[]|null>(null);
 const [ppk,setPpk]=useState<GeorefPpk|null>(null);
 const [ppkForm,setPpkForm]=useState({mrk:true,offset_s:"0",allow_float:false,max_gap_s:"1.5"});
 const [geoid,setGeoid]=useState<GeorefGeoid|null>(null);
 const [runs,setRuns]=useState<GeorefReceipt[]>([]),[runId,setRunId]=useState("");
 const [stage,setStage]=useState(""),[job,setJob]=useState(""),[notice,setNotice]=useState(""),[error,setError]=useState("");
 const alive=useRef(true);
 const set=(patch:Partial<GeorefForm>)=>setForm(f=>({...f,...patch}));
 const reload=async()=>{
  const r=(await photoGeoref.list(handle)).filter(v=>v.sparse_id===sparse.job_id&&v.model_sha256===sparse.model_sha256);
  if(alive.current){setRuns(r);setRunId(v=>r.some(x=>x.job_id===v)?v:r[r.length-1]?.job_id??"")}
 };
 useEffect(()=>{
  alive.current=true;
  void desktop.photoGcpDraft(handle,sparse.job_id).then(d=>{
   if(!alive.current||!d||!validSurveyFrame(d.epsg,d.datum))return;
   const epsg=Number(d.epsg);
   setDraftFrame("EPSG:"+d.epsg+" · "+d.datum.trim());setForm(f=>({...f,gcpEpsg:epsg,outEpsg:isGeographic(epsg)?f.outEpsg:epsg}));
  }).catch(()=>{});
  void reload().catch(e=>{if(alive.current)setError(explain(e))});
  return()=>{alive.current=false};
 },[handle,sparse.job_id]);
 const busy=blocked||!!stage;
 const task=async(name:string,fn:()=>Promise<void>)=>{
  if(busy)return;
  setStage(name);setError("");setNotice("");onBusy(true);
  try{await fn()}catch(e){if(alive.current)setError(explain(e))}
  finally{onBusy(false);if(alive.current){setStage("");setJob("")}}
 };
 const optimize=()=>task("Đang tối ưu camera",async()=>{
  const d=await desktop.photoGcpDraft(handle,sparse.job_id);
  const marks=d?.marks??[];
  // An empty draft EPSG would otherwise reach the job as 0.
  if(d&&marks.length&&!validSurveyFrame(d.epsg,d.datum))throw Error("Bản nháp GCP cần mã EPSG được hỗ trợ (UTM, VN-2000 hoặc WGS 84) và tên mốc cao độ: điền trong trình xem GCP rồi lưu bản nháp.");
  const {gcps,incomplete}=draftGcps(marks);
  const gcpEpsg=d&&marks.length?Number(d.epsg):form.gcpEpsg;
  const request=georefRequest({...form,gcpEpsg},gcps);
  const id=crypto.randomUUID();setJob(id);
  const r=await photoGeoref.optimize(handle,id,sparse.job_id,request);
  if(!alive.current)return;
  await reload();setRunId(r.job_id);
  setNotice("Đã tối ưu "+r.report.cameras+" camera."+(incomplete.length?" Bỏ qua mốc thiếu tọa độ: "+incomplete.join(", ")+".":""));
 });
 const importPpk=()=>task("Đang nội suy PPK",async()=>{
  const options={mrk:ppkForm.mrk,offset_s:Number(ppkForm.offset_s),allow_float:ppkForm.allow_float,max_gap_s:Number(ppkForm.max_gap_s)};
  if(!Number.isFinite(options.offset_s)||!(options.max_gap_s>=0.01&&options.max_gap_s<=60))throw Error("Kiểm tra độ lệch thời gian và khoảng hở tối đa (0,01–60 s).");
  const r=await photoGeoref.ppk(handle,sparse.job_id,options);
  if(r&&alive.current){setPpk(r);set({priorSource:"ppk"});setNotice("PPK: "+r.priors.length+" ảnh có vị trí, "+r.missing.length+" ảnh không nội suy được.")}
 });
 const pickGeoid=()=>task("Đang đọc lưới geoid",async()=>{const g=await photoGeoref.geoid(handle);if(g&&alive.current){setGeoid(g);set({geoid:g.sha256})}});
 const loadCameras=()=>{if(!cameras)void task("Đang đọc metadata ảnh",async()=>{const c=await photoGeoref.cameras(handle,sparse.job_id);if(alive.current)setCameras(c)})};
 const height=(label:string,value:GeorefHeight,change:(h:GeorefHeight)=>void)=><label>{label} <select value={value} onChange={e=>change(e.target.value as GeorefHeight)}>
  <option value="orthometric">Độ cao chuẩn (theo geoid/quasigeoid)</option><option value="ellipsoidal">Độ cao elipxoit</option></select></label>;
 const current=runs.find(r=>r.job_id===runId);
 return <details className="studio-georef"><summary>Tối ưu camera (GCP · RTK/PPK · VN-2000)</summary>
  <p>Bình sai đồng thời vị trí, hướng camera, điểm liên kết và tham số trong; dùng điểm khống chế và vị trí camera theo độ chính xác của từng nguồn. Điểm kiểm tra không tham gia bình sai.</p>
  <fieldset disabled={busy} className="studio-georef-form">
   <p>Hệ tọa độ GCP: {draftFrame?draftFrame+" (theo bản nháp GCP)":"chưa có hệ tọa độ hợp lệ trong bản nháp GCP"}</p>
   {height("Độ cao GCP",form.gcpHeight,h=>set({gcpHeight:h}))}
   <label>Hệ tọa độ đầu ra <select value={form.outEpsg} onChange={e=>set({outEpsg:Number(e.target.value)})}>{SURVEY_CRS.filter(c=>!c.geographic).map(c=><option key={c.epsg} value={c.epsg}>{c.label} · EPSG:{c.epsg}</option>)}</select></label>
   {height("Độ cao đầu ra",form.outHeight,h=>set({outHeight:h}))}
   <p>Lưới geoid: {geoid?<>{geoid.sha256.slice(0,12)}… · {geoid.west}–{geoid.east}°E · {geoid.south}–{geoid.north}°N <button type="button" onClick={()=>{setGeoid(null);set({geoid:null})}}>Bỏ lưới</button></>:"chưa chọn; chỉ cần khi đổi giữa độ cao chuẩn và elipxoit. Không đi kèm phần mềm."} <Button onClick={()=>void pickGeoid()}>Chọn tệp GTX…</Button></p>
   <label>Vị trí camera <select value={form.priorSource} onChange={e=>set({priorSource:e.target.value as GeorefPriorSource})}>
    <option value="none">Không dùng</option><option value="metadata">Metadata ảnh (EXIF/XMP, RTK)</option><option value="ppk">PPK đã nhập</option></select></label>
   {form.priorSource==="metadata"&&<label>Độ cao trong metadata <select value={form.metadataHeight} onChange={e=>set({metadataHeight:e.target.value as GeorefForm["metadataHeight"]})}>
    <option value="auto">Tự động (RTK: elipxoit · GNSS: độ cao chuẩn)</option><option value="ellipsoidal">Elipxoit</option><option value="orthometric">Độ cao chuẩn</option></select></label>}
   <details><summary>Nhập PPK (RTKLIB .pos)</summary>
    <label><input type="checkbox" checked={ppkForm.mrk} onChange={e=>setPpkForm(v=>({...v,mrk:e.target.checked}))}/> Khớp sự kiện chụp DJI Timestamp.MRK (có độ lệch ăng-ten)</label>
    {!ppkForm.mrk&&<label>GPST − giờ máy ảnh (giây) <input type="number" step="any" value={ppkForm.offset_s} onChange={e=>setPpkForm(v=>({...v,offset_s:e.target.value}))}/></label>}
    {!ppkForm.mrk&&<small>Ví dụ máy ảnh đặt giờ Việt Nam: −25200 + 18 = −25182 giây.</small>}
    <label><input type="checkbox" checked={ppkForm.allow_float} onChange={e=>setPpkForm(v=>({...v,allow_float:e.target.checked}))}/> Nhận nghiệm float</label>
    <label>Khoảng hở tối đa giữa hai epoch (giây) <input type="number" min="0.01" max="60" step="0.1" value={ppkForm.max_gap_s} onChange={e=>setPpkForm(v=>({...v,max_gap_s:e.target.value}))}/></label>
    <Button onClick={()=>void importPpk()}>{ppkForm.mrk?"Chọn tệp .pos và .MRK…":"Chọn tệp .pos…"}</Button>
    {ppk&&<p>{ppk.priors.length} ảnh có vị trí PPK · {ppk.missing.length} ảnh thiếu{ppk.missing.length?": "+ppk.missing.slice(0,5).join(", ")+(ppk.missing.length>5?"…":""):""}</p>}
   </details>
   <fieldset><legend>Tham số trong ước lượng</legend>
    {INTRINSICS.map((k,i)=><label key={k}><input type="checkbox" checked={form.free[i]} onChange={e=>set({free:form.free.map((v,j)=>j===i?e.target.checked:v)})}/> {k}</label>)}
    <small>Ước lượng k1–k3, p1–p2 làm mô hình xuất ở dạng OPENCV.</small>
   </fieldset>
   <label>Sai số đo ảnh (px) <input type="number" min="0.05" max="20" step="0.05" value={form.tieSigma} onChange={e=>set({tieSigma:Number(e.target.value)})}/></label>
   <label>Số vòng lặp tối đa <input type="number" min="1" max="100" step="1" value={form.iterations} onChange={e=>set({iterations:Number(e.target.value)})}/></label>
   <label>Số điểm liên kết tối đa <input type="number" min="1000" max="2000000" step="1000" value={form.maxPoints} onChange={e=>set({maxPoints:Number(e.target.value)})}/></label>
   <Button onClick={()=>void optimize()}>Tối ưu camera</Button>
  </fieldset>
  {stage&&<div role="status">{stage}… {job&&<Button onClick={()=>void photoGeoref.cancel(handle,job).catch(e=>setError(explain(e)))}>Hủy</Button>}</div>}
  {notice&&<p role="status">{notice}</p>}{error&&<p role="alert">{error}</p>}
  {runs.length>0&&<label>Kết quả <select value={runId} disabled={busy} onChange={e=>setRunId(e.target.value)}>{runs.map((r,i)=><option key={r.job_id} value={r.job_id}>Lần {i+1} · EPSG:{r.report.output_crs.epsg} · kiểm tra XY {metres(r.report.check.rmse_xy_m)} m · Z {metres(r.report.check.rmse_m[2])} m</option>)}</select></label>}
  {current&&<GeorefReportView receipt={current}/>}
  <details onToggle={e=>{if(e.currentTarget.open)loadCameras()}}><summary>Bảng tham chiếu camera</summary>{cameras&&<CameraTable cameras={cameras}/>}</details>
 </details>;
}
