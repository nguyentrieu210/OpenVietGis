import {Button,Input,Select,Field} from "@openvietgis/ui-react/compat";
import {useState} from "react";
import "@openvietgis/ui-react/workbench/styles/desktop-dialog.css";

export type {DialogSize} from "@openvietgis/ui-react";
export {WorkbenchWindow as Modal} from "@openvietgis/ui-react/workbench/window";

type Field={name:string;label:string;optional?:boolean;options?:{value:string;label:string}[]};
export function SimpleForm({fields,busy,submit}:{fields:Field[];busy:boolean;submit:(v:Record<string,string>)=>void}){const [v,setV]=useState<Record<string,string>>(()=>Object.fromEntries(fields.map(f=>[f.name,f.optional?"":f.options?.[0]?.value??""])));return <form className="ovg-ui-form" onSubmit={e=>{e.preventDefault();submit(v)}}>{fields.map(f=><Field key={f.name} label={f.label}>{f.options?<Select required={!f.optional} value={v[f.name]} onChange={e=>setV(w=>({...w,[f.name]:e.target.value}))}><option value="">Chọn…</option>{f.options.map(o=><option key={o.value} value={o.value}>{o.label}</option>)}</Select>:<Input required={!f.optional} value={v[f.name]} onChange={e=>setV(w=>({...w,[f.name]:e.target.value}))}/>}</Field>)}<Button type="submit" variant="primary" disabled={busy||fields.some(f=>!f.optional&&!v[f.name]?.trim())}>{busy?"Đang lưu…":"Lưu vào dự án"}</Button></form>}
