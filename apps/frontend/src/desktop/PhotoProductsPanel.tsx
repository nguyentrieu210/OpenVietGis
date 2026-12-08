import {useEffect,useId,useState,type FormEvent} from "react";
import {Button} from "@openvietgis/ui-react/compat";
import {desktop,type PhotoProductRun,type PhotoSparseProgress} from "../platform/desktop";
import {heightLabel} from "./photo/georef-source";
import {uiConfirm} from "../ui-dialog";

// Survey deliverables (spec 097): built inside the project, then exported or added as a layer.
export const PRODUCT_STAGE="Sản phẩm đo đạc";
export const PRODUCT_PHASES=["Kiểm tra mô hình và điểm khống chế","Dựng DSM","Dựng DTM","Đường đồng mức","Bình đồ ảnh trực giao","Đám mây điểm LAS/PLY","Đọc lại kiểm tra tệp","Nén LAZ"];
export const PRODUCT_REASONS:Record<string,string>={
 INVALID_PRODUCT_OPTIONS:"Tùy chọn sản phẩm không hợp lệ",
 CONTOURS_NOT_AVAILABLE:"Lần chạy này không có đường đồng mức WGS 84 để thêm vào dự án",
 LAZ_FAILED:"Nén LAZ thất bại",
 LAZ_VERIFY:"Tệp LAZ đọc lại không khớp LAS",
 COG_VERIFY:"Tệp GeoTIFF/COG đọc lại không hợp lệ",
 LAS_VERIFY:"Tệp LAS đọc lại không hợp lệ",
 ORTHO_FAILED:"Dựng bình đồ ảnh thất bại",
};
type Run=(name:string,fn:(id:string)=>Promise<void>,poll?:(id:string)=>Promise<PhotoSparseProgress|null>)=>Promise<void>;
const KIND:Record<string,string>={dsm:"DSM",dtm:"DTM",contours:"Đường đồng mức (Shapefile)",orthomosaic:"Bình đồ ảnh",las:"LAS 1.4",laz:"LAZ",ply:"PLY"};
const size=(b:number)=>b>=1024**3?(b/1024**3).toFixed(2)+" GiB":(b/1024**2).toFixed(1)+" MiB";

export default function PhotoProductsPanel({handle,productId,busy,run}:{handle:string;productId:string;busy:boolean;run:Run}){
 const id=useId();
 const [runs,setRuns]=useState<PhotoProductRun[]>([]),[runId,setRunId]=useState(""),[notice,setNotice]=useState("");
 const [form,setForm]=useState({dsm:"0.1",ortho:"0.05",contour:"1",orthoOn:true,contourOn:true,dtm:true,las:true,laz:true,ply:false});
 const reload=async()=>{const r=await desktop.photoProductRuns(handle);setRuns(r);setRunId(v=>r.some(x=>x.job_id===v)?v:r[0]?.job_id??"")};
 useEffect(()=>{void reload().catch(()=>{})},[handle]);
 const set=(k:keyof typeof form,v:string|boolean)=>setForm(f=>({...f,[k]:v}));
 const submit=(e:FormEvent)=>{e.preventDefault();if(!productId)return;
  const options={dsm_gsd:Number(form.dsm),ortho_gsd:form.orthoOn?Number(form.ortho):null,dtm:form.dtm,contour_interval_m:form.contourOn?Number(form.contour):null,las:form.las,ply:form.ply};
  void run(PRODUCT_STAGE,async job=>{const r=await desktop.photoBuildProducts(handle,job,productId,options,form.las&&form.laz);await reload();setRunId(r.job_id);setNotice(`Đã tạo ${r.manifest.products.length} tệp · EPSG:${r.manifest.epsg}`)},job=>desktop.photoProductsStatus(handle,job));
 };
 const current=runs.find(r=>r.job_id===runId);
 return <div className="studio-photo-products">
 <form onSubmit={submit} aria-labelledby={id+"-title"}>
  <h4 id={id+"-title"}>Tạo sản phẩm đo đạc</h4>
  <fieldset disabled={busy||!productId}><legend>Sản phẩm và độ phân giải</legend>
   <label>GSD DSM (m) <input type="number" name="dsm_gsd" min="0.01" step="0.01" required value={form.dsm} onChange={e=>set("dsm",e.target.value)}/></label>
   <label><input type="checkbox" checked={form.dtm} onChange={e=>set("dtm",e.target.checked)}/> DTM (lọc nền đất)</label>
   <label><input type="checkbox" checked={form.contourOn} onChange={e=>set("contourOn",e.target.checked)}/> Đường đồng mức, khoảng cao đều (m)</label> <input type="number" name="contour_interval_m" aria-label="Khoảng cao đều (m)" min="0.1" max="1000" step="0.1" required disabled={!form.contourOn} value={form.contour} onChange={e=>set("contour",e.target.value)}/>
   <label><input type="checkbox" checked={form.orthoOn} onChange={e=>set("orthoOn",e.target.checked)}/> Bình đồ ảnh trực giao, GSD (m)</label> <input type="number" name="ortho_gsd" aria-label="GSD bình đồ ảnh (m)" min="0.01" step="0.01" required disabled={!form.orthoOn} value={form.ortho} onChange={e=>set("ortho",e.target.value)}/>
   <label><input type="checkbox" checked={form.las} onChange={e=>set("las",e.target.checked)}/> LAS 1.4</label>
   <label><input type="checkbox" checked={form.laz} disabled={!form.las} onChange={e=>set("laz",e.target.checked)}/> Thêm LAZ</label>
   <label><input type="checkbox" checked={form.ply} onChange={e=>set("ply",e.target.checked)}/> PLY</label>
  </fieldset>
  <p>Tệp GeoTIFF dạng COG, LAS và Shapefile dùng hệ tọa độ của căn chỉnh điểm khống chế; hệ độ cao ghi trong metadata.</p>
  <Button type="submit" variant="primary" disabled={busy||!productId}>Tạo sản phẩm đo đạc</Button>
 </form>
 {runs.length>0&&<fieldset><legend>Kết quả đã tạo ({runs.length}/8{runs.length>=8?", xóa một lần chạy để tạo mới":""})</legend>
  <label>Lần chạy <select value={runId} onChange={e=>setRunId(e.target.value)} disabled={busy}>{runs.map(r=><option key={r.job_id} value={r.job_id}>{r.job_id.slice(0,8)} · EPSG:{r.manifest.epsg} · {r.manifest.products.length} tệp</option>)}</select></label>
  {current&&<><p>{current.manifest.optimized?"Tối ưu camera "+current.manifest.optimized.id.slice(0,8)+" · ":""}EPSG:{current.manifest.epsg} · {heightLabel(current.manifest.vertical_datum)}</p>
   <ul>{current.manifest.products.map(p=><li key={p.file}>{KIND[p.kind]??p.kind} · {p.file} · {size(p.bytes)}{p.gsd?` · GSD ${p.gsd} m`:""}{p.points?` · ${p.points.toLocaleString("vi-VN")} điểm`:""}{p.kind==="contours"&&p.features?` · ${p.features} đường`:""}</li>)}</ul>
   <Button disabled={busy} onClick={()=>void run("Xuất sản phẩm",async job=>{const r=await desktop.photoExportRun(handle,job,current.job_id);if(r)setNotice("Đã xuất "+r+". Kèm biên nhận openvietgis-cloud-receipt.json: chọn nó trong Cloud Drive của dự án trực tuyến để chỉ tải lên đúng tệp đã kiểm tra.")})}>Xuất thư mục sản phẩm</Button>
   <Button disabled={busy||!current.manifest.contours_geojson} onClick={()=>void run("Thêm đường đồng mức",async()=>{const l=await desktop.photoAddContours(handle,current.job_id);window.dispatchEvent(new CustomEvent("ovg:desktop-layers-changed",{detail:handle}));setNotice("Đã thêm lớp "+l.name)})}>Thêm đường đồng mức vào dự án</Button>
   <Button disabled={busy} onClick={async()=>{const short=current.job_id.slice(0,8);if(await uiConfirm(`Xóa lần chạy ${short} và mọi tệp của nó khỏi dự án? Không hoàn tác được; bản đã xuất và lớp đã thêm vẫn giữ.`,{danger:true,okLabel:"Xóa"}))void run("Xóa lần chạy",async job=>{await desktop.photoDeleteRun(handle,job,current.job_id);await reload();setNotice("Đã xóa lần chạy "+short)})}}>Xóa lần chạy</Button></>}
 </fieldset>}
 {notice&&<p role="status">{notice}</p>}
 </div>;
}
