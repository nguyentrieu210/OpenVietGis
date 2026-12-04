import {useEffect,useState} from "react";
import type {Command as SemanticCommand} from "@openvietgis/ui-react/commands";
import type {Project} from "../../../frontend/src/platform/desktop";
export const STUDIO_COMMAND_EVENT="ovg:studio-command" as const;
export function studioCommandFor(event:Event,projectId:string):string|null{const detail=(event as CustomEvent<unknown>).detail;if(!detail||typeof detail!=="object")return null;const command=detail as {id?:unknown;projectId?:unknown};return command.projectId===projectId&&typeof command.id==="string"?command.id:null;}
export type StudioMode="gis"|"photo";
export type StudioDocumentActivity={busy:boolean;dirty:boolean};
export type StudioDocumentLifecycle={save:()=>Promise<boolean>;discard:()=>void|Promise<boolean>};
export type StudioMapStatus={crs:string;lon?:number;lat?:number;zoom?:number;scale?:number;selection:number;snap:string;job?:string};
export type Command=SemanticCommand;
type Recent=Record<string,{name:string;lastOpened:number}>;
const key="ovg:studio:local-recent:v1";
export function readRecent():Recent{
 try{const raw:unknown=JSON.parse(localStorage.getItem(key)??"{}");if(!raw||typeof raw!=="object"||Array.isArray(raw))return {};return Object.fromEntries(Object.entries(raw).filter(([id,v])=>/^[a-zA-Z0-9-]{1,80}$/.test(id)&&v&&typeof v.name==="string"&&v.name.length<=128&&Number.isFinite(v.lastOpened)).slice(0,200));}catch{return {}}
}
export function saveRecent(recent:Recent){try{localStorage.setItem(key,JSON.stringify(Object.fromEntries(Object.entries(recent).sort((a,b)=>b[1].lastOpened-a[1].lastOpened).slice(0,200))))}catch{/* local preference only */}}
export function StudioHome({projects,recent,mode,ready,onCreate,onOpen,onRestore,onRefresh}:{projects:Project[];recent:Recent;mode:StudioMode;ready:boolean;onCreate:(name:string,mode:StudioMode)=>void;onOpen:(id:string)=>void;onRestore:()=>void;onRefresh:()=>void}){
 const [name,setName]=useState("");const [query,setQuery]=useState("");const [template,setTemplate]=useState<StudioMode>(mode);
 useEffect(()=>setTemplate(mode),[mode]);
 const list=[...projects].sort((a,b)=>(recent[b.id]?.lastOpened??0)-(recent[a.id]?.lastOpened??0)).filter(p=>(recent[p.id]?.name??p.id).toLowerCase().includes(query.toLowerCase()));
 return <div className="studio-home"><section className="studio-intro"><img src={import.meta.env.BASE_URL+"brand/ovg-icon-192.png"} alt="" width={64} height={64}/><div><p className="studio-eyebrow">KHÔNG GIAN SẢN XUẤT DỮ LIỆU KHÔNG GIAN</p><h1>OpenVietGIS Studio</h1><p>GIS, CAD, 3D và xử lý ảnh Flycam. Làm việc cục bộ, không cần đăng nhập.</p></div></section><div className="studio-home-grid"><section className="studio-card"><h2>Tạo dự án</h2><p>Chọn không gian làm việc khởi đầu.</p><div className="studio-templates"><button aria-pressed={template==="gis"} onClick={()=>setTemplate("gis")}><b>GIS</b><span>Bản đồ, lớp và dữ liệu</span></button><button aria-pressed={template==="photo"} onClick={()=>setTemplate("photo")}><b>Flycam</b><span>Ảnh, tái dựng và sản phẩm</span></button></div><form onSubmit={e=>{e.preventDefault();if(name.trim()&&ready)onCreate(name.trim(),template)}}><label>Tên dự án<input value={name} onChange={e=>setName(e.target.value)} maxLength={128} required placeholder="Ví dụ: Khảo sát khu vực A"/></label><button className="studio-primary" disabled={!ready||!name.trim()}>Tạo dự án</button></form><p className="studio-hint">Tên hiển thị lưu trên thiết bị. Dữ liệu gốc do Native Host quản lý.</p><button disabled={!ready} onClick={onRestore}>Khôi phục dự án từ bản sao</button></section><section className="studio-card"><div className="studio-heading"><h2>Dự án cục bộ</h2><button disabled={!ready} onClick={onRefresh}>Làm mới</button></div><input type="search" aria-label="Tìm dự án" placeholder="Tìm dự án…" value={query} onChange={e=>setQuery(e.target.value)}/><div className="studio-recent">{list.map(p=><button key={p.id} disabled={!ready} onClick={()=>onOpen(p.id)}><span className="studio-project-icon">GIS</span><span><b>{recent[p.id]?.name??"Dự án "+p.id.slice(0,8)}</b><small>{recent[p.id]?.lastOpened?new Date(recent[p.id]!.lastOpened).toLocaleString("vi-VN"):"GeoPackage · Cục bộ"}</small></span><span>›</span></button>)}{!list.length&&<p>{ready?"Không có dự án phù hợp.":"Đang kết nối Native Host…"}</p>}</div></section></div></div>;
}
