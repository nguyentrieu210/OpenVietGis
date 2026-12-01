import {useState,type ReactNode} from "react";
import {Button} from "../ui/primitives";
import type {PhotoAlignmentReceipt,PhotoSparseReceipt} from "./transport";

function exportQualityReport(model:PhotoSparseReceipt,alignment:PhotoAlignmentReceipt) {
 const {job_id,sparse_id,model_sha256,epsg,vertical_datum,control_count,check_count,
  xy_rmse,z_rmse,max_3d,rejected_controls}=alignment;
 const report={schema:"openvietgis.photo.accuracy.v1",unit:"metre",
  sparse:{job_id:model.job_id,input_sha256:model.input_sha256,model_sha256:model.model_sha256,registered:model.registered,total:model.total},
  alignment:{job_id,sparse_id,model_sha256,epsg,vertical_datum,control_count,check_count,xy_rmse,z_rmse,max_3d,rejected_controls}};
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
 reviewControl:(id:string)=>string;
};

export default function PhotoAccuracyReport({model,current,alignments,busy,reviewControl}:Props){
 const [otherId,setOtherId]=useState(""),[notice,setNotice]=useState("");
 const other=alignments.find(run=>run.job_id===otherId&&run.job_id!==current.job_id);
 const runs=other?[current,other]:[current];
 const label=(run:PhotoAlignmentReceipt)=>"Căn chỉnh "+(alignments.indexOf(run)+1)+" · "+run.job_id.slice(0,8);
 const row=(title:string,value:(run:PhotoAlignmentReceipt)=>ReactNode)=><tr>
  <th scope="row">{title}</th>{runs.map(run=><td key={run.job_id}>{value(run)}</td>)}</tr>;
 return <details className="studio-flight-report"><summary>Báo cáo kiểm tra độ chính xác</summary>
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
      onClick={()=>setNotice(reviewControl(id))}>{id}</Button>):"Không có")}
   </tbody>
  </table></div>
  {notice&&<p role="status">{notice}</p>}
  <Button onClick={()=>exportQualityReport(model,current)}>{other?"Tải báo cáo lần đang chọn":"Tải báo cáo JSON"}</Button>
 </details>;
}
