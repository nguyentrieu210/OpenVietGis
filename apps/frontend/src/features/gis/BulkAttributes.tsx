import {useRef,useState} from "react";
import {getSpatialFeature} from "../../../../../packages/client-sdk/src/spatial";
import {attributeValue} from "../../../../web-next/src/attributes/attribute-value";
import {planFieldCalculation} from "../../../../web-next/src/attributes/field-calculation-plan";
import {joinKeyOf,joinLookup,stripTrailingNewlines} from "../../../../web-next/src/attributes/join-contract";
import {readJoinTable} from "../../../../web-next/src/attributes/ExcelJoin";
import type {WorkbenchLayer} from "../../WorkbenchLayerTree";
import {validAttributeRecord,verifyAttributeContext} from "./attribute-page";
import {errorText,pinKey,useGis} from "./context";
import {useEditSet} from "./use-edit-set";
import type {EditOperation} from "./edit-set";

export function BulkAttributes({entry}:{entry:WorkbenchLayer}) {
  const {layer}=entry,{client,project,selection}=useGis();
  const fields=layer.source.schema.fields;
  const [mode,setMode]=useState("exact"),[field,setField]=useState(fields[0]?.field_id??""),[expression,setExpression]=useState("");
  const [join,setJoin]=useState<string[][]>([]),[joinField,setJoinField]=useState(""),[joinKey,setJoinKey]=useState(0),[joinValue,setJoinValue]=useState(1);
  const [fileError,setFileError]=useState(""),[loading,setLoading]=useState(false),fileEpoch=useRef(0);
  const ids=[...selection].filter(k=>k.startsWith(layer.source_id+":")).map(k=>k.slice(layer.source_id.length+1));
  const key=JSON.stringify([pinKey(entry),ids,mode,field,expression,joinField,joinKey,joinValue,fileEpoch.current]);
  const edit=useEditSet(entry,key);
  if(!fields.length)return null;
  async function loadFile(file?:File) {
    const epoch=++fileEpoch.current;
    setLoading(!!file);setJoin([]);setFileError("");
    if(!file)return;
    try{
      const lines=stripTrailingNewlines(await readJoinTable(file)).split(/\r?\n/);
      if(lines.length<2 || lines.length>10001)throw Error("Bảng cần tiêu đề và tối đa 10.000 dòng dữ liệu.");
      const table=lines.map(row=>row.split("\t")),header=table[0]!;
      if(header.length<2 || header.length>100 || new Set(header).size!==header.length || header.some(s=>!s.trim()) ||
        table.some(r=>r.length!==header.length))throw Error("Tiêu đề hoặc số cột không hợp lệ.");
      if(fileEpoch.current===epoch){setJoin(table);setJoinKey(0);setJoinValue(1);}
    }catch(e){if(fileEpoch.current===epoch)setFileError(errorText(e));}
    finally{if(fileEpoch.current===epoch)setLoading(false);}
  }
  async function plan():Promise<EditOperation[]> {
    if(!ids.length || ids.length!==selection.size || ids.length>100)throw Error("Chọn từ 1 đến 100 đối tượng trong cùng lớp.");
    const target=fields.find(f=>f.field_id===field);
    if(!target)throw Error("Chọn trường đích.");
    const {organization_id:org,id:pid}=project, rows=[];
    for(let i=0;i<ids.length;i+=6) {
      const chunk=await Promise.all(ids.slice(i,i+6).map(async id=>{
        const detail=await getSpatialFeature(client,org,pid,layer.id,id,{content_revision:layer.source.content_revision,
          schema_revision:layer.source.schema_revision,include_geometry:false});
        verifyAttributeContext(detail.context,layer);
        if(detail.feature.feature_id!==id || !validAttributeRecord(detail.feature))throw Error("Sai dữ liệu hoặc FID "+id);
        return detail.feature;
      }));
      rows.push(...chunk);
    }
    if(mode==="exact" || mode==="ast")return planFieldCalculation(fields,field,rows,expression,mode)
      .filter(r=>r.old!==r.value).map(r=>({op_type:"update",feature_id:r.feature_id,properties:r.properties}));
    const matches=mode==="join" ? joinLookup(join.slice(1),joinKey,joinValue).map : null;
    if(matches && (!join.length || !fields.some(f=>f.field_id===joinField)))throw Error("Chọn bảng và trường khóa.");
    return rows.flatMap(r=>{
      const k=joinKeyOf(r.attributes[joinField]),raw=matches?(k===null?undefined:matches.get(k)):expression;
      if(raw===undefined)return [];
      const value=attributeValue(target,raw,mode==="null");
      return r.attributes[field]===value?[]:[{op_type:"update" as const,feature_id:r.feature_id,properties:{...r.attributes,[field]:value}}];
    });
  }
  return <details><summary>Tính trường, ghép Excel và sửa vùng chọn</summary>
    <fieldset disabled={!edit.editable || edit.disabled || loading}>
      <label>Phép cập nhật<select value={mode} onChange={e=>setMode(e.target.value)}>
        <option value="exact">Field Calculator · số chính xác</option><option value="ast">Field Calculator · biểu thức</option>
        <option value="constant">Gán cùng giá trị</option><option value="null">Gán NULL</option><option value="join">Ghép Excel theo khóa</option></select></label>
      <label>Trường đích<select value={field} onChange={e=>setField(e.target.value)}>{fields.map(f=><option key={f.field_id} value={f.field_id}>{f.name}</option>)}</select></label>
      {mode==="join"?<><label>Bảng Excel hoặc TSV<input type="file" accept=".xlsx,.tsv" onChange={e=>void loadFile(e.target.files?.[0])}/></label>
        <label>Trường khóa của lớp<select value={joinField} onChange={e=>setJoinField(e.target.value)}><option value="">—</option>{fields.map(f=><option key={f.field_id} value={f.field_id}>{f.name}</option>)}</select></label>
        {join.length>0 && <><label>Cột khóa Excel<select value={joinKey} onChange={e=>setJoinKey(Number(e.target.value))}>{join[0]!.map((h,i)=><option key={h} value={i}>{h}</option>)}</select></label>
          <label>Cột giá trị Excel<select value={joinValue} onChange={e=>setJoinValue(Number(e.target.value))}>{join[0]!.map((h,i)=><option key={h} value={i}>{h}</option>)}</select></label></>}
        {fileError && <p role="alert">{fileError}</p>}</>:mode!=="null" && <label>{mode==="constant"?"Giá trị":"Biểu thức"}<input value={expression} maxLength={4096} onChange={e=>setExpression(e.target.value)}/></label>}
      <button disabled={!ids.length || ids.length>100} onClick={()=>void edit.preview(plan)}>Tính trước cho {ids.length} FID</button>
      {edit.ops && <><p>{edit.ops.length} đối tượng có thay đổi.</p><ul>{edit.ops.slice(0,10).map(op=><li key={op.feature_id}>{op.feature_id} · {String(op.properties?.[field]??"NULL")}</li>)}</ul>
        <button onClick={()=>void edit.save("Cập nhật thuộc tính · "+field)}>Xác nhận ghi thuộc tính</button></>}
    </fieldset><button disabled={edit.disabled} onClick={()=>void edit.reconcile()}>Đối soát giao dịch thuộc tính</button>
    {edit.message && <p role="status">{edit.message}</p>}
  </details>;
}
