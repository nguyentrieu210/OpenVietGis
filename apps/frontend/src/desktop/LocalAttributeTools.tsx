import {useEffect,useMemo,useState} from "react";
import type {SpatialLayer} from "@openvietgis/client-sdk";
import {desktop,type FeatureRow} from "../platform/desktop";
import {readJoinTable} from "../attributes/ExcelJoin";
import {uiConfirm} from "../ui-dialog";
import {joinTable} from "../attributes/join-contract";
import type {CalculationMode} from "../attributes/field-calculation-plan";
import type {LayerView} from "../LayerProperties";
import {sourceFields} from "./local-symbology";
import {POPULATION_LIMIT,calculationUpdates,joinUpdates,queryRows,statistics,type AttributeUpdate} from "./local-attribute-tools";

type Population={rows:FeatureRow[];fields:SpatialLayer["source"]["schema"]["fields"];complete:boolean};

/** Query, field calculator, statistics and join for one GeoPackage layer; writes go through `write`. */
export default function LocalAttributeTools({handle,disabled,write}:{handle:string;disabled:boolean;write:(updates:AttributeUpdate[])=>Promise<boolean>}){
 const [population,setPopulation]=useState<Population>(),[loading,setLoading]=useState(false),[message,setMessage]=useState("");
 const [queryField,setQueryField]=useState(""),[queryOp,setQueryOp]=useState<LayerView["filterOp"]>("equals"),[queryValue,setQueryValue]=useState("");
 const [target,setTarget]=useState(""),[formula,setFormula]=useState(""),[mode,setMode]=useState<CalculationMode>("exact");
 const [statField,setStatField]=useState(""),[groupField,setGroupField]=useState("");
 const [joinText,setJoinText]=useState(""),[localKey,setLocalKey]=useState(""),[keyColumn,setKeyColumn]=useState(""),[valueColumn,setValueColumn]=useState(""),[joinTarget,setJoinTarget]=useState("");
 const [pending,setPending]=useState<{label:string;updates:AttributeUpdate[]}>();
 useEffect(()=>{setPopulation(undefined);setPending(undefined);setMessage("")},[handle]);
 const load=async()=>{
  setLoading(true);setMessage("");setPending(undefined);
  try{
   const schema=await desktop.attributeSchema(handle);const rows:FeatureRow[]=[];let after="0",complete=false;
   while(!complete&&rows.length<POPULATION_LIMIT){const page=await desktop.attributes(handle,after,200,"");rows.push(...page.rows);complete=!page.next;after=page.next??after}
   setPopulation({rows,fields:sourceFields(schema,rows),complete});
  }catch(e){setMessage(String(e))}finally{setLoading(false)}
 };
 const matched=useMemo(()=>population?queryRows(population.rows,population.fields,queryField,queryOp,queryValue):[],[population,queryField,queryOp,queryValue]);
 const stats=useMemo(()=>{if(!population||!statField)return [];try{return statistics(matched,population.fields,statField,groupField)}catch(e){return String(e)}},[population,matched,statField,groupField]);
 const header=useMemo(()=>{try{return joinTable(joinText).header}catch{return []}},[joinText]);
 const plan=(label:string,make:()=>AttributeUpdate[])=>{setMessage("");try{const updates=make();setPending({label,updates});if(!updates.length)setMessage("Không có giá trị nào thay đổi.")}catch(e){setPending(undefined);setMessage(String(e))}};
 const apply=async()=>{
  if(!pending?.updates.length)return;
  if(!(await uiConfirm(`${pending.label}: ghi ${pending.updates.length} đối tượng? Mỗi nhóm tối đa 32 đối tượng là một bước Hoàn tác.`)))return;
  if(await write(pending.updates)){setPending(undefined);setPopulation(undefined)}
 };
 const names=population?.fields.map(f=>f.field_id)??[];
 const pick=(label:string,value:string,change:(v:string)=>void,empty="Không chọn")=><select aria-label={label} value={value} onChange={e=>{change(e.target.value);setPending(undefined)}}><option value="">{empty}</option>{names.map(n=><option key={n} value={n}>{n}</option>)}</select>;
 const busy=disabled||loading;
 return <details className="ovg-local-attribute-tools"><summary>Truy vấn, tính trường, thống kê, ghép bảng</summary>
  <button type="button" disabled={busy} onClick={()=>void load()}>{population?"Tải lại dữ liệu":"Tải dữ liệu lớp"}</button>
  {population&&<span role="status"> {population.rows.length} đối tượng{population.complete?"":` (giới hạn ${POPULATION_LIMIT} đối tượng đầu)`} · {matched.length} phù hợp truy vấn</span>}
  {population&&<>
   <fieldset><legend>Truy vấn (phạm vi cho tính trường, thống kê, ghép bảng)</legend>
    {pick("Trường truy vấn",queryField,setQueryField,"Tất cả đối tượng")}
    <select aria-label="Phép so sánh" value={queryOp} onChange={e=>{setQueryOp(e.target.value as LayerView["filterOp"]);setPending(undefined)}}><option value="equals">Bằng</option><option value="contains">Chứa</option><option value="not_equals">Khác</option><option value="not_empty">Không rỗng</option></select>
    {queryOp!=="not_empty"&&<input aria-label="Giá trị truy vấn" value={queryValue} onChange={e=>{setQueryValue(e.target.value);setPending(undefined)}}/>}
   </fieldset>
   <fieldset><legend>Tính trường</legend>
    {pick("Trường đích",target,setTarget)}
    <select aria-label="Chế độ tính" value={mode} onChange={e=>{setMode(e.target.value as CalculationMode);setPending(undefined)}}><option value="exact">Số chính xác: [trường] + - * /</option><option value="ast">Biểu thức: "trường", upper(), if()…</option></select>
    <input aria-label="Công thức" value={formula} maxLength={1024} onChange={e=>{setFormula(e.target.value);setPending(undefined)}}/>
    <button type="button" disabled={busy||!target||!formula.trim()||!matched.length} onClick={()=>plan("Tính trường "+target,()=>calculationUpdates(matched,population.fields,target,formula,mode))}>Xem trước</button>
   </fieldset>
   <fieldset><legend>Thống kê</legend>
    {pick("Trường thống kê",statField,setStatField)}{pick("Nhóm theo",groupField,setGroupField,"Không nhóm")}
    {typeof stats==="string"?<p role="alert">{stats}</p>:stats.length>0&&<table><thead><tr><th>Nhóm</th><th>Số lượng</th><th>Có giá trị</th><th>Trống</th><th>Tổng</th><th>Trung bình</th><th>Nhỏ nhất</th><th>Lớn nhất</th></tr></thead>
     <tbody>{stats.slice(0,100).map(g=><tr key={g.key}><td>{g.label}</td><td>{g.count}</td><td>{g.valid}</td><td>{g.missing}</td><td>{g.sum??"—"}</td><td>{g.mean??"—"}</td><td>{g.min??"—"}</td><td>{g.max??"—"}</td></tr>)}</tbody></table>}
   </fieldset>
   <fieldset><legend>Ghép bảng (Excel, CSV hoặc TSV dán vào)</legend>
    <input type="file" aria-label="Mở bảng ghép" accept=".xlsx,.csv,.tsv,.txt" disabled={busy} onChange={e=>{const file=e.target.files?.[0];if(file)void readJoinTable(file).then(setJoinText,err=>setMessage(String(err)));setPending(undefined)}}/>
    <textarea aria-label="Bảng ghép" rows={3} value={joinText} onChange={e=>{setJoinText(e.target.value);setPending(undefined)}}/>
    {pick("Khóa của lớp",localKey,setLocalKey)}
    <select aria-label="Cột khóa của bảng" value={keyColumn} onChange={e=>{setKeyColumn(e.target.value);setPending(undefined)}}><option value="">Cột khóa</option>{header.map(h=><option key={h}>{h}</option>)}</select>
    <select aria-label="Cột giá trị của bảng" value={valueColumn} onChange={e=>{setValueColumn(e.target.value);setPending(undefined)}}><option value="">Cột giá trị</option>{header.map(h=><option key={h}>{h}</option>)}</select>
    {pick("Trường nhận giá trị",joinTarget,setJoinTarget)}
    <button type="button" disabled={busy||!header.length||!matched.length} onClick={()=>plan("Ghép bảng vào "+joinTarget,()=>{const r=joinUpdates(matched,population.fields,localKey,joinTarget,joinText,keyColumn,valueColumn);if(r.unmatched)setMessage(r.unmatched+" đối tượng không khớp khóa được giữ nguyên.");return r.updates})}>Xem trước</button>
   </fieldset>
  </>}
  {pending&&pending.updates.length>0&&<p>{pending.label}: {pending.updates.length} đối tượng sẽ thay đổi. <button type="button" disabled={busy} onClick={()=>void apply()}>Ghi vào lớp</button></p>}
  {message&&<p role="status">{message}</p>}
 </details>;
}
