import type {AttributeField,Attributes} from "../../../frontend/src/platform/desktop";

export type FieldDraft = {field:AttributeField;raw:string;nil:boolean};
export type LocalAttributeDraft = {text:string;edits?:Map<string,FieldDraft>};

export function localField(name:string,kind:AttributeField["kind"]):AttributeField {
  return {name,kind,required:false,min:null,max:null,max_length:null};
}

function fieldValue({field,raw,nil}:FieldDraft) {
  if(nil){
    if(field.required)throw Error("Trường này bắt buộc.");
    return null;
  }
  if(field.kind==="text"){
    if(field.max_length!==null&&Array.from(raw).length>field.max_length)throw Error("Tối đa "+field.max_length+" ký tự.");
    return raw;
  }
  if(field.kind==="boolean"){
    if(raw==="true"||raw==="false")return raw==="true";
    throw Error("Chọn true hoặc false.");
  }
  const number=Number(raw);
  if(field.kind==="integer"){
    if(!/^[+-]?\d+$/.test(raw)||!Number.isSafeInteger(number))throw Error("Nhập số nguyên trong phạm vi biểu diễn chính xác.");
  }else if(!/^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:e[+-]?\d+)?$/i.test(raw)||!Number.isFinite(number)){
    throw Error("Nhập số hữu hạn, dùng dấu chấm cho phần thập phân.");
  }
  if(field.min!==null&&number<field.min)throw Error("Giá trị nhỏ nhất là "+field.min+".");
  if(field.max!==null&&number>field.max)throw Error("Giá trị lớn nhất là "+field.max+".");
  return number;
}

export function readLocalDraft({text,edits}:LocalAttributeDraft) {
  const errors=new Map<string,string>();
  let base:Attributes;
  try{
    base=JSON.parse(text);
    if(!base||typeof base!=="object"||Array.isArray(base))throw Error();
  }catch{
    return {base:null,text,errors,problem:"Thuộc tính phải là một đối tượng JSON hợp lệ."};
  }
  if(!edits?.size)return {base,text,errors,problem:""};
  const entries=new Map(Object.entries(base));
  for(const [name,draft] of edits){
    try{entries.set(name,fieldValue(draft))}
    catch(error){errors.set(name,(error as Error).message)}
  }
  const first=errors.entries().next().value;
  return {base,text:JSON.stringify(Object.fromEntries(entries),null,2),errors,problem:first?first[0]+" · "+first[1]:""};
}

export function validateLocalAttributes(fields:AttributeField[]|null,values:Attributes){
  const errors=new Map<string,string>();
  if(!fields)return errors;
  const names=new Set(fields.map(f=>f.name));
  for(const key of Object.keys(values)){
    if(!names.has(key))errors.set(key,"Trường chưa được khai báo trong lớp.");
  }
  for(const field of fields){
    const value=Object.hasOwn(values,field.name)?values[field.name]:null;
    if(value==null){
      if(field.required)errors.set(field.name,"Trường này bắt buộc.");
      continue;
    }
    const type=field.kind==="text"?"string":field.kind==="integer"?"number":field.kind;
    if(typeof value!==type){
      errors.set(field.name,"Kiểu giá trị không khớp với trường.");
      continue;
    }
    try{fieldValue({field,raw:String(value),nil:false})}
    catch(error){errors.set(field.name,(error as Error).message)}
  }
  return errors;
}
