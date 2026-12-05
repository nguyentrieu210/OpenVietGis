import {useEffect,useMemo,useRef,useState} from "react";
import type {PhotoGcpDraft} from "../platform/desktop";
import {exampleReferenceTable as example,geographicFrame,readMobileSurveyBook,readReferenceTable,validSurveyFrame,type PhotoReference} from "./photoSurveyBook";

export default function PhotoReferenceTable({marks,epsg,datum,apply}:{marks:PhotoGcpDraft["marks"];epsg:string;datum:string;apply:(rows:PhotoReference[])=>void}){
 const [text,setText]=useState(""),[notice,setNotice]=useState("");
 const [file,setFile]=useState<File|null>(null);
 const picker=useRef<HTMLInputElement>(null);
 const [contents,setContents]=useState<{file:File;text?:string;error?:string}>();
 useEffect(()=>{
  if(!file)return;
  let active=true;
  if(file.size>16*1024*1024){setContents({file,error:"Tệp vượt 16 MiB."});return;}
  file.text().then(text=>{if(active)setContents({file,text})},()=>{if(active)setContents({file,error:"Không đọc được tệp GeoJSON."})});
  return ()=>{active=false};
 },[file]);
 const validFrame=validSurveyFrame(epsg,datum);
 const result=useMemo<{rows?:PhotoReference[];skipped?:number;pending?:boolean;error?:string}|null>(()=>{
  if(!file)return null;
  if(contents?.file!==file)return {pending:true};
  if(contents.error)return {error:contents.error};
  try{return readMobileSurveyBook(contents.text??"",epsg,datum)}catch(e){return {error:(e as Error).message}}
 },[file,contents,epsg,datum]);
 let rows:PhotoReference[]=[],error="";
 if(result) {rows=result.rows??[];error=result.error??"";}
 else if(text){try{rows=readReferenceTable(text,geographicFrame(epsg))}catch(e){error=(e as Error).message}}
 const existing=new Map(marks.map(m=>[m.id,m]));
 const updates=rows.filter(r=>existing.has(r.id)).length;
 const roleLabel=(role:PhotoReference["role"])=>role==="control"?"Khống chế":"Kiểm tra độc lập";
 if(rows.length&&existing.size!==marks.length)error="Sửa các mã điểm trùng trong bản nháp trước khi nhập.";
 if(existing.size+rows.length-updates>512)error="Một mô hình hỗ trợ tối đa 512 mốc.";
 return <details className="studio-reference-table"><summary>Nhập bảng mốc từ sổ đo</summary>
  <button type="button" onClick={()=>picker.current?.click()}>{file?"Chọn tệp GeoJSON khác…":"Mở GeoJSON từ Mobile…"}</button>
  <input hidden ref={picker} aria-label="Mở GeoJSON từ Mobile" type="file" accept=".geojson,.json,application/geo+json" onChange={e=>{
   const next=e.target.files?.[0];e.target.value="";
   if(next){setFile(next);setText("");setNotice("");}
  }}/>
  {file&&<p>{file.name} <button type="button" onClick={()=>{setFile(null);setContents(undefined);}}>Bỏ tệp</button></p>}
  {result?.pending&&<p role="status">Đang đọc sổ mốc…</p>}
  {result?.skipped!==undefined&&result.skipped>0&&<p>{result.skipped} đối tượng ngoài sổ mốc được bỏ qua.</p>}
  {!file&&<>
  <p>Dán cả dòng tiêu đề. Dùng mét cho E, N, Z và độ lệch chuẩn. Với mã đã có, bảng cập nhật thông tin mốc và giữ các dấu trên ảnh.</p>
  <a download="mau-moc-khao-sat.tsv" href={"data:text/tab-separated-values;charset=utf-8,"+encodeURIComponent("\uFEFF"+example)}>Tải bảng mẫu (.tsv)</a>
  <label>Bảng mốc (tab)<textarea rows={5} wrap="off" spellCheck={false} value={text} placeholder={example} onChange={e=>{setText(e.target.value);setNotice("")}}/></label>
  <small>control = khống chế · checkpoint = kiểm tra độc lập</small>
  </>}
  {error&&<p role="alert">{error}</p>}
  {rows.length>0&&<p>{rows.length-updates} mốc mới · {updates} mốc cập nhật</p>}
  {rows.length>0&&<details><summary>Xem số liệu từng mốc</summary>
   <ul className="studio-reference-preview">{rows.map(r=>{
    const prev=existing.get(r.id);
    return <li key={r.id}><strong>{r.id}</strong> · {prev&&prev.role!==r.role?roleLabel(prev.role)+" → ":""}{roleLabel(r.role)}
     <div>E {r.target[0]} · N {r.target[1]}</div><div>Z {r.target[2]} m · σ {r.sigma_m} m</div>
    </li>;
   })}</ul></details>}
  <p>{validFrame?"Tọa độ nguồn phải thuộc EPSG:"+epsg+" · "+datum:"Điền EPSG (UTM, VN-2000 hoặc WGS 84) và mốc cao độ trong mục Hệ tọa độ trước khi nhập."}</p>
  <button type="button" disabled={!validFrame||!rows.length||!!error} onClick={()=>{apply(rows);setNotice("Đã thêm bảng vào bản nháp. Chọn Lưu bản nháp để ghi vào dự án.");setText("");setFile(null);setContents(undefined)}}>Áp dụng bảng vào bản nháp</button>
  {notice&&<p role="status">{notice}</p>}
 </details>;
}
