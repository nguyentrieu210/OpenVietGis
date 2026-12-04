import {useId,useState} from "react";
import {AttributeFieldControl} from "../attributes/AttributeEditor";
import "../attributes/attribute-form-layout.css";
import type {AttributeField,FeatureRecord} from "../../../frontend/src/platform/desktop";
import {localField,type FieldDraft,type LocalAttributeDraft,type readLocalDraft} from "./local-attribute-draft";

type Props={
  record:Pick<FeatureRecord,"id"|"fields">; draft:LocalAttributeDraft; parsed:ReturnType<typeof readLocalDraft>;
  rawEditor?:boolean;
  fieldErrors?:ReadonlyMap<string,string>;
  disabled:boolean; change:(draft:LocalAttributeDraft)=>void;
};

export function LocalAttributeForm({record,draft,parsed,disabled,change,fieldErrors,rawEditor=true}:Props){
  const uid=useId();
  const [name,setName]=useState(""),[kind,setKind]=useState<AttributeField["kind"]>("text");
  const fields=new Map(record.fields?.map(f=>[f.name,f]));
  if(!record.fields){
    for(const [key,value] of Object.entries(parsed.base??{})){
      const type=typeof value;
      if(type==="boolean"||type==="number"||type==="string")fields.set(key,localField(key,type==="string"?"text":type));
    }
    for(const edit of draft.edits?.values()??[])fields.set(edit.field.name,edit.field);
  }
  const update=(edit:FieldDraft)=>change({text:draft.text,edits:new Map(draft.edits).set(edit.field.name,edit)});
  const allowedName=name.trim().length>0&&name.trim().length<=128&&!fields.has(name.trim())&&!Object.hasOwn(parsed.base??{},name.trim());
  return <div className="ovg-attribute-form">
    {parsed.base&&<fieldset disabled={disabled}><legend>Thuộc tính</legend>
      {[...fields.values()].map((field,i)=>{
        const value=Object.hasOwn(parsed.base!,field.name)?parsed.base![field.name]:undefined;
        const edit=draft.edits?.get(field.name)??{field,raw:value==null?"":String(value),nil:value==null&&!field.required};
        const id=uid+i;
        const error=parsed.errors.get(field.name)??fieldErrors?.get(field.name);
        return <AttributeFieldControl key={field.name} id={id} name={field.name} type={field.kind} raw={edit.raw}
          nullable={!field.required} nil={edit.nil} multiline={field.kind==="text"&&edit.raw.includes("\n")} error={error}
          change={raw=>update({...edit,raw,nil:false})} setNull={nil=>update({...edit,nil})}/>;
      })}
      {!record.fields&&<details><summary>Thêm thuộc tính</summary>
        <label>Tên thuộc tính<input value={name} maxLength={128} onChange={e=>setName(e.target.value)}/></label>
        <label htmlFor={uid+"-type"}>Kiểu dữ liệu</label>
        <select id={uid+"-type"} value={kind} onChange={e=>setKind(e.target.value as AttributeField["kind"])}>
          <option value="text">Văn bản</option><option value="integer">Số nguyên</option>
          <option value="number">Số thực</option><option value="boolean">Đúng / sai</option>
        </select>
        <button type="button" disabled={!allowedName} onClick={()=>{
          update({field:localField(name.trim(),kind),nil:false,raw:kind==="boolean"?"false":kind==="text"?"":"0"});
          setName("");
        }}>Thêm trường</button>
      </details>}
    </fieldset>}
    {rawEditor&&<details><summary>Thuộc tính dạng JSON</summary>
      <label>Thuộc tính {record.id}<textarea rows={3} value={parsed.text} disabled={disabled||parsed.errors.size>0} onChange={e=>change({text:e.target.value})}/></label>
      {!parsed.base&&<p role="alert">{parsed.problem}</p>}
    </details>}
  </div>;
}
