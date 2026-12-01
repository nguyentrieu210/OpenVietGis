import {useState} from "react";
import type {PhotoGcpDraft} from "./transport";

type Reference = {
 id:string; role:"control"|"checkpoint"; target:[number,number,number]; sigma_m:number;
};

const columns=["id","role","E","N","Z","sigma_m"];
const example=[columns.join("\t"),"G01\tcontrol\t500000\t1200000\t12.45\t0.03","K01\tcheckpoint\t500120\t1200080\t13.10\t0.03"].join("\n");

function parseReferences(text:string, existing:PhotoGcpDraft["marks"]):Reference[] {
 if(text.length>262144)throw Error("Bảng quá lớn. Chia bảng thành các đợt nhập nhỏ hơn.");
 const lines=text.replace(/^\uFEFF/,"").split(/\r?\n/);
 if(lines.shift()?.split("\t").map(v=>v.trim()).join("\t")!==columns.join("\t"))
  throw Error("Dòng 1 cần sáu tên cột như mẫu, phân cách bằng tab.");
 const known=new Set(existing.map(m=>m.id));
 if(known.size!==existing.length)throw Error("Sửa các mã điểm trùng trong bản nháp trước khi nhập.");
 const seen=new Set<string>();
 const rows:Reference[]=[];
 for(const [index,line] of lines.entries()){
  if(!line.trim())continue;
  const fail=(reason:string)=>new Error("Dòng "+(index+2)+" · "+reason);
  const cells=line.split("\t").map(v=>v.trim());
  const [id,role]=cells;
  if(cells.length!==columns.length)throw fail("Cần đủ sáu cột.");
  if(!id||new TextEncoder().encode(id).length>128)throw fail("Mã điểm trống hoặc vượt 128 byte.");
  if(seen.has(id))throw fail("Mã điểm trùng: "+id);
  if(role!=="control"&&role!=="checkpoint")throw fail("Vai trò phải là control hoặc checkpoint.");
  const numbers=cells.slice(2);
  const [east,north,z,sigma]=numbers.map(Number);
  if(numbers.some(v=>!/^[-+]?(?:\d+(?:\.\d*)?|\.\d+)(?:e[-+]?\d+)?$/i.test(v)||!Number.isFinite(Number(v)))||sigma<=0)
   throw fail("Kiểm tra E, N, Z và sigma_m. Dùng dấu chấm thập phân và sigma_m lớn hơn 0.");
  seen.add(id);
  known.add(id);
  if(known.size>512)throw fail("Dự án hỗ trợ tối đa 512 mốc trong một mô hình.");
  rows.push({id,role,target:[east,north,z],sigma_m:sigma});
 }
 if(!rows.length)throw Error("Cần ít nhất một dòng điểm sau tiêu đề.");
 return rows;
}

export default function PhotoReferenceTable({marks,epsg,datum,apply}:{marks:PhotoGcpDraft["marks"];epsg:string;datum:string;apply:(rows:Reference[])=>void}){
 const [text,setText]=useState(""),[notice,setNotice]=useState("");
 const validFrame=/^(326|327)(0[1-9]|[1-5]\d|60)$/.test(epsg)&&!!datum.trim();
 let rows:Reference[]=[],error="";
 if(text){try{rows=parseReferences(text,marks)}catch(e){error=(e as Error).message}}
 const ids=new Set(marks.map(m=>m.id));
 const updates=rows.filter(r=>ids.has(r.id)).length;
 return <details className="studio-reference-table"><summary>Nhập bảng mốc từ sổ đo</summary>
  <p>Dán cả dòng tiêu đề. Dùng mét cho E, N, Z và độ lệch chuẩn. Với mã đã có, bảng cập nhật thông tin mốc và giữ các dấu trên ảnh.</p>
  <a download="mau-moc-khao-sat.tsv" href={"data:text/tab-separated-values;charset=utf-8,"+encodeURIComponent("\uFEFF"+example)}>Tải bảng mẫu (.tsv)</a>
  <label>Bảng mốc (tab)<textarea rows={5} wrap="off" spellCheck={false} value={text} placeholder={example} onChange={e=>{setText(e.target.value);setNotice("")}}/></label>
  <small>control = khống chế · checkpoint = kiểm tra độc lập</small>
  {error&&<p role="alert">{error}</p>}
  {rows.length>0&&<p>{rows.length-updates} mốc mới · {updates} mốc cập nhật</p>}
  <p>{validFrame?"Tọa độ nguồn phải thuộc EPSG:"+epsg+" · "+datum:"Điền EPSG UTM và mốc cao độ trong mục Hệ tọa độ trước khi nhập."}</p>
  <button type="button" disabled={!validFrame||!rows.length} onClick={()=>{apply(rows);setNotice("Đã thêm bảng vào bản nháp. Chọn Lưu bản nháp để ghi vào dự án.");setText("")}}>Áp dụng bảng vào bản nháp</button>
  {notice&&<p role="status">{notice}</p>}
 </details>;
}
