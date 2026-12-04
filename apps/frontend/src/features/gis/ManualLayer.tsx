import {useLayoutEffect,useRef,useState} from "react";
import {getSpatialLayer} from "../../../../../packages/client-sdk/src/spatial";
import {ApiError,projectApiPath} from "../../../../../packages/client-sdk/src/http";
import {loadCsrfToken} from "../../project-data";
import {loadProcessingAccess} from "../processing/processing-access";
import {errorText,useGis} from "./context";

type Field={field_id:string;name:string;type:string;nullable:boolean};
export function ManualLayer(){
  const {client,accountId,project,access,refreshLayers}=useGis();
  const {organization_id:org,id:pid}=project;
  const [name,setName]=useState(""),[family,setFamily]=useState("Point"),[fields,setFields]=useState<Field[]>([]);
  const [busy,setBusy]=useState(false),[message,setMessage]=useState("");
  const lock=useRef(false),live=useRef(false);
  const allowed=access.full && access.write && project.status==="active";
  useLayoutEffect(()=>{live.current=allowed;return ()=>{live.current=false;};},[allowed,accountId,org,pid]);
  if(!allowed)return null;
  const update=(i:number,patch:Partial<Field>)=>setFields(old=>old.map((f,n)=>n===i?{...f,...patch}:f));
  async function create(){
    if(lock.current || !name.trim())return;
    lock.current=true;setBusy(true);setMessage("");
    const journalKey="ovg:manual-layer:v1:"+JSON.stringify([accountId,org,pid]);
    let first=false,sent=false;
    try{
      if(fields.some(f=>!f.name.trim() || !/^[a-zA-Z][a-zA-Z0-9_]{0,63}$/.test(f.field_id)) ||
        new Set(fields.map(f=>f.field_id)).size!==fields.length || new Set(fields.map(f=>f.name.trim())).size!==fields.length)
        throw Error("Kiểm tra tên và mã trường trùng hoặc không hợp lệ.");
      const access=await loadProcessingAccess(client,org,pid,accountId);
      if(!access.unrestricted || !access.canEdit)throw Error("Quyền tạo lớp đã thay đổi.");
      const body={name:name.trim(),geometry_family:family,fields:fields.map(f=>({...f,name:f.name.trim()}))};
      const hash=Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256",new TextEncoder().encode(JSON.stringify(body))))).join(".");
      const csrf=await loadCsrfToken(client);
      if(!live.current)return;
      // Rust replays exactly the same operation and payload for this actor. Store only the ID and digest.
      const raw=localStorage.getItem(journalKey);
      const intent=raw ? JSON.parse(raw) as {operation:string;hash:string} : {operation:crypto.randomUUID(),hash};
      if(typeof intent.operation!=="string" || intent.hash!==hash)throw Error("Còn yêu cầu tạo lớp chưa xác nhận. Nhập lại tên, kiểu và các trường của yêu cầu đó để đối soát.");
      first=!raw;
      localStorage.setItem(journalKey,JSON.stringify(intent));
      sent=true;
      const r=await client.request<{layer_id:string;source_id:string;operation_id:string}>(projectApiPath(org,pid)+"/layers/manual",{
        method:"POST",headers:{"x-openvietgis-csrf":csrf},body:JSON.stringify({operation_id:intent.operation,...body})});
      sent=false;
      if(r.operation_id!==intent.operation || !r.layer_id || !r.source_id)throw Error("Biên nhận tạo lớp không khớp.");
      const layer=await getSpatialLayer(client,org,pid,r.layer_id);
      if(layer.organization_id!==org || layer.project_id!==pid || layer.id!==r.layer_id || layer.source_id!==r.source_id ||
        layer.source?.id!==r.source_id || layer.source.organization_id!==org || layer.source.project_id!==pid ||
        layer.source.schema.geometry_family!==family || layer.lifecycle!=="active")throw Error("Chưa xác minh được lớp vừa tạo.");
      localStorage.removeItem(journalKey);
      if(live.current){setMessage("Đã xác nhận lớp "+layer.name);setName("");setFields([]);refreshLayers();}
    }catch(e){
      if(first && sent && e instanceof ApiError && [400,403,422].includes(e.status))localStorage.removeItem(journalKey);
      if(live.current)setMessage(errorText(e));
    }finally{lock.current=false;if(live.current)setBusy(false);}
  }
  return <details><summary>Tạo lớp vector trống</summary><fieldset disabled={busy}>
    <label>Tên lớp mới<input value={name} maxLength={120} onChange={e=>setName(e.target.value)}/></label>
    <label>Kiểu hình học<select value={family} onChange={e=>setFamily(e.target.value)}>{["Point","LineString","Polygon"].map(v=><option key={v}>{v}</option>)}</select></label>
    {fields.map((f,i)=><fieldset key={i}><legend>Trường {i+1}</legend>
      <label>Mã trường<input value={f.field_id} maxLength={64} onChange={e=>update(i,{field_id:e.target.value})}/></label>
      <label>Tên hiển thị<input value={f.name} maxLength={120} onChange={e=>update(i,{name:e.target.value})}/></label>
      <label>Kiểu<select value={f.type} onChange={e=>update(i,{type:e.target.value})}>{["text","integer","decimal","boolean","timestamp"].map(t=><option key={t}>{t}</option>)}</select></label>
      <label><input type="checkbox" checked={f.nullable} onChange={e=>update(i,{nullable:e.target.checked})}/>Cho phép NULL</label>
      <button onClick={()=>setFields(fields.filter((_,n)=>n!==i))}>Bỏ trường</button></fieldset>)}
    <button disabled={fields.length>=100} onClick={()=>setFields([...fields,{field_id:"",name:"",type:"text",nullable:true}])}>Thêm trường</button>
    <button disabled={!name.trim()} onClick={()=>void create()}>Tạo hoặc đối soát lớp</button>
    </fieldset>{message && <p role="status">{message}</p>}</details>;
}
