import {useEffect,useId,useRef,useState,type ReactNode} from "react";
import {Button} from "@openvietgis/ui-react/compat";
import {desktop,photoGeoref,type GeorefReceipt,type PhotoAlignmentReceipt,type PhotoProduct,type PhotoReportModel,type PhotoRmse,type PhotoSparseReceipt} from "../platform/desktop";

// SPEC 099: same wording as the PDF; a missing value is never shown as a number.
export const NOT_RUN="Chưa chạy",NOT_RECORDED="Chưa ghi nhận";
const num=(v:number|null|undefined,d:number,unit="",missing=NOT_RECORDED)=>v==null||!Number.isFinite(v)?missing:
 v.toLocaleString("vi-VN",{minimumFractionDigits:d,maximumFractionDigits:d})+(unit?" "+unit:"");
const int=(v:number)=>v.toLocaleString("vi-VN");
// Overlap colour bins of the PDF figure (viridis).
const BINS:[number,string,string][]=[[1,"1","#440154"],[2,"2","#443983"],[3,"3","#31688e"],[4,"4","#21918c"],[5,"5","#35b779"],[6,"6–9","#90d743"],[10,"> 9","#fde725"]];
const PRODUCTS:Record<string,string>={dense_cloud:"Đám mây điểm dày đặc",dsm:"Mô hình số bề mặt (DSM)",ortho_preview:"Bình đồ ảnh xem trước",dtm:"Mô hình số địa hình (DTM)",ortho:"Bình đồ ảnh trực giao",las:"Đám mây điểm LAS"};

function Table({label,head,rows}:{label:string;head:string[];rows:ReactNode[][]}){
 return <div className="studio-report-scroll"><table aria-label={label}>
  <thead><tr>{head.map(h=><th key={h} scope="col">{h}</th>)}</tr></thead>
  <tbody>{rows.map((r,i)=><tr key={i}>{r.map((c,j)=>j===0?<th key={j} scope="row">{c}</th>:<td key={j}>{c}</td>)}</tr>)}</tbody>
 </table></div>;
}
const kv=(label:string,rows:[string,ReactNode][])=><Table label={label} head={["Chỉ tiêu","Giá trị"]} rows={rows}/>;
const rmseRows=(sets:[string,number,PhotoRmse|null,string][])=><Table label="RMSE" head={["", ...sets.map(s=>s[0])]} rows={[
 ["Số điểm",...sets.map(s=>int(s[1]))],
 ...(["x","y","z","xy","total"] as const).map(k=>[{x:"X (m)",y:"Y (m)",z:"Z (m)",xy:"XY (m)",total:"Tổng (m)"}[k],...sets.map(s=>num(s[2]?.[k],3,"",s[2]?s[3]:NOT_RECORDED))])]}/>;

function Overlap({o}:{o:PhotoReportModel["overlap"]}){
 if(!o.width||!o.height||o.counts.length!==o.width*o.height)return <p>{NOT_RUN}: mô hình không có lưới chồng phủ hợp lệ</p>;
 const r=Math.max(o.width,o.height)/120;
 return <figure>
  <svg viewBox={`0 0 ${o.width} ${o.height}`} role="img" aria-label="Số ảnh chồng phủ trên mỗi ô và vị trí chụp" style={{width:"100%",maxWidth:480,background:"#fff"}}>
   {o.counts.map((n,i)=>n?<rect key={i} x={i%o.width} y={Math.floor(i/o.width)} width={1.02} height={1.02} fill={[...BINS].reverse().find(b=>n>=b[0])![2]}/>:null)}
   {o.cameras.map(([x,y],i)=><circle key={"c"+i} cx={(x-o.origin[0])/o.cell} cy={(o.origin[1]-y)/o.cell} r={r} fill="#000"/>)}
  </svg>
  <figcaption>Ảnh / ô: {BINS.map(([,label,color])=><span key={label}><span aria-hidden="true" style={{display:"inline-block",width:"0.8em",height:"0.8em",background:color,marginInline:"0.4em 0.2em"}}/>{label}</span>)}
   {" · "}{o.frame==="local"?"Hệ dựng hình cục bộ, chưa định hướng bắc.":o.frame+" · ô "+num(o.cell,1,"m")+"."} Chấm đen: tâm chụp.</figcaption>
 </figure>;
}

export function ReportBody({m}:{m:PhotoReportModel}){
 const s=m.summary,c=m.control,checked=(v:number)=>c?.check_count?v:null,cl=m.camera_locations,t=m.tie_points,miss=c?NOT_RECORDED:NOT_RUN;
 const notRun=(why:string)=><p>{NOT_RUN}: {why}</p>;
 return <>
  <p>Mô hình {m.sparse_id.slice(0,8)} · lập lúc {m.created_utc} · {m.schema}</p>
  <h2>1. Tổng quan khảo sát</h2>
  <Overlap o={m.overlap}/>
  {kv("Tổng quan khảo sát",[["Số ảnh",int(s.images_total)],["Ảnh đã căn chỉnh",int(s.images_aligned)],["Ảnh đã căn chỉnh có GPS trong EXIF",int(s.images_with_gps)],
   ["Độ cao bay trung bình",num(s.flying_altitude_m,1,"m",miss)],["Độ phân giải mặt đất (GSD)",num(s.gsd_m==null?null:s.gsd_m*100,2,"cm/px",miss)],
   ["Diện tích phủ",num(s.coverage_area_m2==null?null:s.coverage_area_m2/1e6,4,"km²",miss)],["SHA-256 ảnh đầu vào",<code>{m.input_sha256}</code>],["SHA-256 mô hình",<code>{m.model_sha256}</code>]])}
  <h2>2. Hiệu chỉnh camera</h2>
  {m.cameras.map(k=><Table key={k.id} label={`Camera ${k.id} · ${k.model} · ${k.width}×${k.height} px`} head={[`Camera ${k.id} · ${k.model} · ${k.width}×${k.height} px`,"Giá trị","Độ lệch chuẩn σ"]}
   rows={k.params.map(p=>{const px=["f","fx","fy","cx","cy"].includes(p.name);return [p.name,num(p.value,px?3:6,px?"px":""),num(p.sigma,px?3:6,px?"px":"","Chưa tính")]})}/>)}
  <h2>3. Vị trí camera</h2>
  {cl?<>{rmseRows([[cl.source,cl.compared,cl.rmse_m,"Không so sánh"]])}
   {cl.errors.length?<Table label="Các ảnh có sai số mặt bằng lớn nhất" head={["Ảnh","ΔX (m)","ΔY (m)","ΔXY (m)"]} rows={[...cl.errors].sort((a,b)=>Math.hypot(...b.delta_m)-Math.hypot(...a.delta_m)).slice(0,15)
    .map(e=>[e.image,num(e.delta_m[0],3),num(e.delta_m[1],3),num(Math.hypot(...e.delta_m),3)])}/>:<p>Không có sai số từng camera: lần tối ưu camera chỉ ghi RMSE.</p>}</>
   :notRun("cần kết quả căn chỉnh điểm khống chế theo WGS 84 / UTM và ảnh có GPS trong EXIF")}
  <h2>4. Điểm khống chế và điểm kiểm tra</h2>
  {c?<>{rmseRows([["Điểm khống chế",c.control_residuals?.length??c.marks.filter(k=>k.role==="control").length,c.control_rmse_m,NOT_RECORDED],["Điểm kiểm tra",c.check_count,c.check_rmse_m,NOT_RECORDED]])}
   {kv("Kết quả căn chỉnh",[["RMSE XY điểm kiểm tra (kết quả căn chỉnh)",num(checked(c.check_xy_rmse_m),3,"m")],["RMSE Z điểm kiểm tra (kết quả căn chỉnh)",num(checked(c.check_z_rmse_m),3,"m")],
    ["Sai số 3D lớn nhất",num(checked(c.check_max_3d_m),3,"m")],["Điểm khống chế bị loại",c.rejected_controls.join(", ")||"Không có"]])}
   <Table label="Danh sách điểm" head={["Mã","Vai trò","X","Y","Z","σ (m)","Số ảnh"]} rows={c.marks.map(k=>[k.id,k.role==="control"?"Khống chế":"Kiểm tra",...k.target.map(v=>num(v,3)),num(k.sigma_m,3),int(k.images)])}/>
   {([["Sai số điểm khống chế",c.control_residuals,"quy trình căn chỉnh hiện chưa lưu sai số từng điểm khống chế."],["Sai số điểm kiểm tra",c.check_residuals,"kết quả căn chỉnh chỉ lưu số liệu tổng hợp."]] as const).map(([title,list,why])=>
    list?<Table key={title} label={title} head={[title,"ΔE (m)","ΔN (m)","ΔZ (m)","3D (m)"]} rows={[...list].sort((a,b)=>b.distance_m-a.distance_m).map(r=>[r.id,...r.delta_m.map(v=>num(v,3)),num(r.distance_m,3)])}/>
    :<p key={title}>{title}: {NOT_RECORDED}: {why}</p>)}</>
   :notRun("chưa nhập điểm khống chế và căn chỉnh mô hình")}
  <h2>5. Điểm nối</h2>
  {kv("Điểm nối",[["Số điểm nối",int(t.points)],["Số hình chiếu",int(t.observations)],["Hình chiếu trung bình mỗi điểm",num(t.per_point,2)],["Hình chiếu trung bình mỗi ảnh",num(t.per_image,1)],
   ["Sai số chiếu lại trung bình",num(t.reprojection_mean_px,3,"px")],["Sai số chiếu lại (RMS)",num(t.reprojection_rms_px,3,"px")],["Sai số chiếu lại lớn nhất",num(t.reprojection_max_px,3,"px")],
   ["RMSE bình sai khối",num(t.bundle_rmse_px,3,"px")]])}
  <h2>6. Hệ tọa độ</h2>
  {m.crs?kv("Hệ tọa độ",[["Hệ tọa độ mặt bằng",`${m.crs.name} (EPSG:${m.crs.epsg})`],["Mốc cao độ",m.crs.vertical_datum],["Mô hình geoid",m.crs.geoid??NOT_RECORDED]])
   :notRun("mô hình chưa căn chỉnh theo hệ tọa độ dự án")}
  <h2>7. Thông số xử lý</h2>
  {m.parameters.length?<Table label="Thông số xử lý" head={["Bước","Thông số","Giá trị"]} rows={m.parameters.map(p=>[p.stage,p.name,p.value])}/>:<p>{NOT_RECORDED}</p>}
  {m.timings?<Table label="Thời gian xử lý" head={["Bước","Thời gian"]} rows={m.timings.map(x=>[x.stage,num(x.seconds,1,"s")])}/>
   :<p>Thời gian xử lý: {NOT_RECORDED}: các bước xử lý hiện chưa lưu thời gian chạy.</p>}
  <h2>8. Sản phẩm</h2>
  {m.products?.length?<Table label="Sản phẩm" head={["Sản phẩm","Hệ tọa độ","Độ phân giải","Kích thước (px)","Phạm vi","Số điểm"]} rows={m.products.map(p=>[PRODUCTS[p.kind]??p.kind,
   p.epsg==null?"Hệ dựng hình cục bộ":`EPSG:${p.epsg} · ${p.vertical_datum}`,num(p.gsd_m==null?null:p.gsd_m*100,2,"cm/px","—"),p.size_px?`${int(p.size_px[0])} × ${int(p.size_px[1])}`:"—",
   p.extent?`${num(p.extent[2]-p.extent[0],1)} × ${num(p.extent[3]-p.extent[1],1)} m`:"—",p.points==null?"—":int(p.points)])}/>
   :notRun("chưa tạo đám mây điểm dày đặc, DSM và bình đồ ảnh (hoặc chưa chọn sản phẩm của lần căn chỉnh này)")}
  <h2>9. Lưới tam giác (mesh)</h2>
  {m.mesh?kv("Lưới tam giác",[["Số đỉnh",int(m.mesh.vertices)],["Số mặt",int(m.mesh.faces)],["Kích thước texture",m.mesh.texture_px?`${int(m.mesh.texture_px[0])} × ${int(m.mesh.texture_px[1])} px`:NOT_RECORDED]])
   :notRun("chưa dựng lưới tam giác")}
 </>;
}

function download(m:PhotoReportModel){
 const url=URL.createObjectURL(new Blob([JSON.stringify(m,null,2)],{type:"application/json"}));
 const link=document.createElement("a");
 link.href=url;
 link.download="bao-cao-xu-ly-"+m.sparse_id.slice(0,8)+".json";
 link.click();
 setTimeout(()=>URL.revokeObjectURL(url),1000);
}

type Props={handle:string;sparse:PhotoSparseReceipt;alignment?:PhotoAlignmentReceipt;product?:PhotoProduct;busy:boolean;
 run:(name:string,fn:(id:string)=>Promise<void>)=>Promise<void>};

export default function PhotoProcessingReport({handle,sparse,alignment,product,busy,run}:Props){
 const [model,setModel]=useState<PhotoReportModel|null>(null),[notice,setNotice]=useState("");
 // SPEC 100: "Tối ưu camera" runs of this sparse model; one report states one georeference.
 const [runs,setRuns]=useState<GeorefReceipt[]>([]),[optimized,setOptimized]=useState("");
 useEffect(()=>{
  if(busy)return;
  let live=true;
  photoGeoref.list(handle).then(r=>{if(live)setRuns(r.filter(v=>v.sparse_id===sparse.job_id&&v.model_sha256===sparse.model_sha256))},
   ()=>{if(live){setRuns([]);setNotice("Không đọc được danh sách kết quả tối ưu camera.")}});
  return()=>{live=false};
 },[handle,sparse.job_id,sparse.model_sha256,busy]);
 const chosen=runs.some(r=>r.job_id===optimized)?optimized:"";
 const dialog=useRef<HTMLDialogElement>(null),title=useId();
 const build=(pdf:boolean)=>{setNotice("");return run(pdf?"Xuất báo cáo xử lý (PDF)":"Lập báo cáo xử lý",async id=>{
  // A product joins the report only when it was made from the same georeference.
  const same=chosen?product?.optimized_id===chosen:!!alignment&&product?.alignment_id===alignment.job_id;
  const pid=same?product!.job_id:null;
  const note=product&&!same?"Sản phẩm đang chọn không cùng nguồn tham chiếu nên không đưa vào báo cáo.":"";
  const m=chosen?await desktop.photoReport(handle,id,sparse.job_id,null,pid,chosen,pdf)
   :await desktop.photoReport(handle,id,sparse.job_id,alignment?.job_id??null,pid,null,pdf);
  if(!m)return;
  setModel(m);
  if(pdf)setNotice(("Đã lưu báo cáo xử lý PDF. "+note).trim());else{setNotice(note);dialog.current?.showModal()}
 })};
 return <>{runs.length>0&&<label>Nguồn sai số <select value={chosen} disabled={busy} onChange={e=>setOptimized(e.target.value)}>
  <option value="">{alignment?"Căn chỉnh GCP đang chọn":"Không dùng kết quả tối ưu camera"}</option>
  {runs.map(r=><option key={r.job_id} value={r.job_id}>Tối ưu camera {r.job_id.slice(0,8)} · EPSG:{r.report.output_crs.epsg}</option>)}
 </select></label>}
 <Button disabled={busy} onClick={()=>void build(false)}>Báo cáo xử lý</Button>
 <Button disabled={busy} onClick={()=>void build(true)}>Xuất báo cáo xử lý (PDF)</Button>
 {notice&&<p role="status">{notice}</p>}
 <dialog ref={dialog} className="studio-flight-report" aria-labelledby={title}>
  <header className="studio-survey-header"><strong id={title}>Báo cáo xử lý</strong>
   <button type="button" onClick={()=>dialog.current?.close()}>Đóng báo cáo</button></header>
  <div className="studio-report-body">{model&&<ReportBody m={model}/>}</div>
  <footer><Button disabled={!model} onClick={()=>model&&download(model)}>Tải ReportModel JSON</Button></footer>
 </dialog></>;
}
