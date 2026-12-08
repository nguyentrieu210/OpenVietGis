import {useEffect,useLayoutEffect,useRef,useState,type CSSProperties,type ReactNode} from "react";
import {registerSurface} from "@openvietgis/ui-react/workbench/surfaces";
import {createPortal} from "react-dom";
import {HostedDialog} from "@openvietgis/ui-react";
import {GisIcon} from "@openvietgis/ui-react/toolbar/gis-icons";
import "./project-open.css";

export type ProjectItem = {id:string; name:string};
export const hue = (id:string) => [...id].reduce((h,c)=>(h*31+c.charCodeAt(0))%360,0);
const searchText = (value:string) => value.normalize("NFD").replace(/\p{M}/gu,"").toLocaleLowerCase("vi").replaceAll("đ","d").trim();

type Props = {
  projects:ProjectItem[];
  activeId?:string;
  location:string;
  onOpen:(id:string)=>void;
  onClose:()=>void;
  sidebar?:ReactNode;
  footer?:ReactNode;
  create?:()=>void;
  loading?:boolean;
  opening?:boolean;
  error?:string;
};

export function ProjectOpenDialog({projects,activeId,location,onOpen,onClose,sidebar,footer,create,loading,opening,error}:Props) {
  const [query,setQuery]=useState("");
  const search=useRef<HTMLInputElement>(null);
  useEffect(()=>{search.current?.focus({preventScroll:true})},[]);
  const needle=searchText(query);
  const matches=projects.filter(p=>searchText(p.name).includes(needle)||p.id.toLowerCase().includes(needle));
  const dismiss=()=>{if(!opening)onClose()};
  const shade=useRef<HTMLDivElement>(null);useLayoutEffect(()=>registerSurface("app.project-open","modal",shade.current!),[]);
  return createPortal(<div ref={shade} className="qgis-studio ovg-ws-shade" onMouseDown={e=>{if(e.target===e.currentTarget)dismiss()}}>
    <HostedDialog as="div" className="ovg-ws" title="Mở dự án" onRequestClose={dismiss}>
      <header><b>Mở dự án</b><button type="button" aria-label="Đóng" disabled={opening} onClick={dismiss}>×</button></header>
      <div className={"ovg-ws-body"+(sidebar?"":" ovg-ws-local")}>
        {sidebar}
        <section className="ovg-ws-projects" aria-label="Dự án">
          <div className="ovg-ws-head"><b>{location}</b><div className="ovg-ws-search"><GisIcon name="search" size={14}/><input ref={search} value={query} onChange={e=>setQuery(e.target.value)} onKeyDown={e=>{
            if(e.key==="Enter"&&!e.nativeEvent.isComposing&&!loading&&!opening&&needle&&matches.length===1){
              e.preventDefault();onOpen(matches[0]!.id);
            }
          }} placeholder="Tìm dự án…" aria-label="Tìm dự án"/></div></div>
          <div className="ovg-ws-grid" aria-busy={!!loading}>
            {matches.map(p=><button type="button" key={p.id} disabled={loading||opening} aria-current={p.id===activeId||undefined} className={"ovg-ws-card"+(p.id===activeId?" active":"")} onClick={()=>onOpen(p.id)}>
              <span className="ovg-ws-thumb" style={{"--h":hue(p.id)} as CSSProperties}><GisIcon name="layers" size={18}/></span><b>{p.name}</b><small>{p.id===activeId?"Đang mở":"Mở dự án"}</small>
            </button>)}
            {create&&<button type="button" className="ovg-ws-card ovg-ws-add" onClick={create}><span className="ovg-ws-thumb plus">＋</span><b>Dự án mới</b><small>{location}</small></button>}
            {opening?<p role="status">Đang mở dự án…</p>:error?<p role="alert">{error}</p>:loading?<p role="status">Đang tải dự án…</p>:!matches.length&&<p className="ovg-ws-empty" role="status">{query?"Không tìm thấy dự án phù hợp.":"Chưa có dự án."}</p>}
          </div>
          {footer&&<footer>{footer}</footer>}
        </section>
      </div>
    </HostedDialog>
  </div>,document.body);
}
