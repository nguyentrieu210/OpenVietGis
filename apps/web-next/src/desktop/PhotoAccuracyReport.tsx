import {useRef,useState,type ReactNode} from "react";
import {Button} from "@openvietgis/ui-react/compat";
import type {PhotoAlignmentReceipt,PhotoSparseReceipt} from "../../../frontend/src/platform/desktop";

function exportQualityReport(model:PhotoSparseReceipt,alignment:PhotoAlignmentReceipt) {
 const {job_id,sparse_id,model_sha256,epsg,vertical_datum,control_count,check_count,
  xy_rmse,z_rmse,max_3d,rejected_controls,checkpoint_residuals}=alignment;
 const report={schema:"openvietgis.photo.accuracy.v1",unit:"metre",
  sparse:{job_id:model.job_id,input_sha256:model.input_sha256,model_sha256:model.model_sha256,registered:model.registered,total:model.total},
  alignment:{job_id,sparse_id,model_sha256,epsg,vertical_datum,control_count,check_count,xy_rmse,z_rmse,max_3d,rejected_controls,checkpoint_residuals}};
 const url=URL.createObjectURL(new Blob([JSON.stringify(report,null,2)],{type:"application/json"}));
 const link=document.createElement("a");
 link.href=url;
 link.download="kiem-tra-do-anh-"+alignment.job_id+".json";
 link.click();
 setTimeout(()=>URL.revokeObjectURL(url),1000);
}

type Props={
 model:PhotoSparseReceipt;
 current:PhotoAlignmentReceipt;
 alignments:PhotoAlignmentReceipt[];
 busy:boolean;
 reviewMark:(id:string,role:"control"|"checkpoint")=>string;
};

export default function PhotoAccuracyReport({model,current,alignments,busy,reviewMark}:Props){
 const [otherId,setOtherId]=useState(""),[notice,setNotice]=useState("");
 const dialog=useRef<HTMLDialogElement>(null);
 const other=alignments.find(run=>run.job_id===otherId&&run.job_id!==current.job_id);
 const runs=other?[current,other]:[current];
 const label=(run:PhotoAlignmentReceipt)=>"Căn chỉnh "+(alignments.indexOf(run)+1)+" · "+run.job_id.slice(0,8);
 const row=(title:string,value:(run:PhotoAlignmentReceipt)=>ReactNode)=><tr>
  <th scope="row">{title}</th>{runs.map(run=><td key={run.job_id}>{value(run)}</td>)}</tr>;
 return <><Button onClick={()=>dialog.current?.showModal()}>Báo cáo kiểm tra độ chính xác</Button>
 <dialog ref={dialog} className="studio-flight-report" aria-label="Báo cáo kiểm tra độ chính xác">
  <header className="studio-survey-header"><strong>Báo cáo kiểm tra độ chính xác</strong>
   <button type="button" onClick={()=>dialog.current?.close()}>Đóng báo cáo</button></header>
  <div className="studio-report-body">
  <p>Ảnh đã căn chỉnh · {model.registered} / {model.total}</p>
  {alignments.length>1&&<label>Đối chiếu với <select value={otherId} onChange={e=>{setOtherId(e.target.value);setNotice("")}}>
   <option value="">Chỉ xem lần đang chọn</option>
   {alignments.filter(run=>run.job_id!==current.job_id).map(run=><option key={run.job_id} value={run.job_id}>{label(run)}</option>)}
  </select></label>}
  {other&&<p>Hai lần căn chỉnh dùng cùng mô hình ảnh. Khi so sai số, hãy kiểm tra hệ tọa độ, mốc cao độ và danh sách điểm kiểm tra trong hai sổ mốc.</p>}
  <div className="studio-report-scroll"><table aria-label="Độ chính xác theo lần căn chỉnh">
   <thead><tr><th scope="col">Chỉ tiêu</th>{runs.map(run=><th scope="col" key={run.job_id}>{label(run)}</th>)}</tr></thead>
   <tbody>
    {row("Hệ tọa độ · mốc cao độ",r=>"EPSG:"+r.epsg+" · "+r.vertical_datum)}
    {row("Điểm khống chế dùng để khớp",r=>r.control_count)}
    {row("Điểm kiểm tra độc lập",r=>r.check_count)}
    {row("RMSE mặt bằng (XY)",r=>r.xy_rmse.toFixed(3)+" m")}
    {row("RMSE cao độ (Z)",r=>r.z_rmse.toFixed(3)+" m")}
    {row("Sai số 3D lớn nhất tại điểm kiểm tra",r=>r.max_3d.toFixed(3)+" m")}
    {row("Điểm khống chế bị loại",r=>r.rejected_controls.length?r.rejected_controls.map(id=>
     <Button key={id} disabled={busy} aria-label={"Xem mốc "+id+" trong bản nháp"}
      onClick={()=>setNotice(reviewMark(id,"control"))}>{id}</Button>):"Không có")}
   </tbody>
  </table></div>
  {runs.map(run=>{
   const points=run.checkpoint_residuals;
   if(!points?.length)return <p key={run.job_id}>{label(run)} · Báo cáo này chỉ lưu số liệu tổng hợp.</p>;
   const ranked=[...points].sort((a,b)=>b.distance_m-a.distance_m);
   return <details key={run.job_id}><summary>{label(run)} · Sai số từng điểm · Lớn nhất: {ranked[0].id} ({ranked[0].distance_m.toFixed(3)} m)</summary>
    <p>Chênh lệch tính bằng mét, lấy tọa độ mô hình trừ tọa độ sổ đo. Chọn mã điểm để xem ảnh trong bản nháp hiện tại.</p>
    <div className="studio-report-scroll"><table aria-label={"Sai số điểm kiểm tra · "+label(run)}>
     <thead><tr>{["Mã điểm","ΔE","ΔN","ΔZ","3D"].map(h=><th key={h} scope="col">{h}</th>)}</tr></thead>
     <tbody>{ranked.map(p=><tr key={p.id}><th scope="row"><Button disabled={busy} aria-label={"Xem điểm kiểm tra "+p.id+" trong bản nháp"}
      onClick={()=>setNotice(reviewMark(p.id,"checkpoint"))}>{p.id}</Button></th>
      {p.delta_m.map((v,i)=><td key={i}>{v.toFixed(3)}</td>)}<td>{p.distance_m.toFixed(3)}</td></tr>)}</tbody>
    </table></div>
   </details>;
  })}
  {notice&&<p role="status">{notice}</p>}
  </div><footer><Button onClick={()=>exportQualityReport(model,current)}>{other?"Tải báo cáo lần đang chọn":"Tải báo cáo JSON"}</Button></footer>
 </dialog></>;
}
