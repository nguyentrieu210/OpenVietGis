import {useState,type ReactNode} from "react";
import {AdaptiveRail,AdaptiveRailHost} from "./AdaptiveRail";
import {Brand} from "./Brand";
import {GisIcon} from "./GisIcon";
import "./project-workbench-frame.css";

export function projectModePath(mode:"online"|"offline",org:string,project:string){
 const base=location.pathname.startsWith("/devui/")?"/devui":"";
 const scope=encodeURIComponent(org),id=encodeURIComponent(project);
 return base+(mode==="offline"?"/offline-field/"+scope+"/"+id:"/app/organizations/"+scope+"/projects/"+id+"/spatial");
}

export function ProjectStorageMode({mode,switchHref,reason,switchMode}:{mode:"online"|"offline";switchHref?:string;reason?:string;switchMode?:(href:string)=>Promise<void>}){
 return <details className="ovg-storage-mode"><summary aria-label={"Chế độ dự án: "+(mode==="online"?"Online":"Offline")}>{mode==="online"?"Online":"Offline"}</summary>
  <div><strong>{mode==="online"?"Dự án trên máy chủ":"Dự án trên thiết bị"}</strong>
   {switchHref?<a href={switchHref} onClick={event=>{if(switchMode&&!event.ctrlKey&&!event.metaKey&&!event.shiftKey&&!event.altKey){event.preventDefault();void switchMode(switchHref);}}}>{mode==="online"?"Mở gói khảo sát offline":"Mở dự án online"}</a>:<span>{reason}</span>}
  </div></details>;
}

type FrameProps={
 as?:"div"|"main"; className:string; project:ReactNode; tools?:ReactNode;
 storage:ReactNode;actions?:ReactNode; children:ReactNode; adaptive?:boolean;onHome?:()=>void;
};

export function ProjectWorkbenchFrame({as:Root="div",className,project,tools,storage,actions,children,adaptive=false,onHome}:FrameProps){
 const [host,setHost]=useState<HTMLDivElement|null>(null);
 const header=<header className="top ovg-project-header"><Brand/>{project}{storage}<div id="ovg-workspace-topbar">{tools}</div><div className="top-right">{!adaptive&&actions}</div></header>;
 if(!adaptive)return <Root className={className+" ovg-workbench-frame"}>{header}{children}</Root>;
 return <Root className={className+" ovg-workbench-frame ovg-adaptive-frame"}><AdaptiveRailHost.Provider value={host}>
  <aside className="ovg-activity-host"><div className="ovg-rail-fallback"><AdaptiveRail active="home" onChoose={()=>onHome?.()} unavailable={area=>area==="home"?undefined:"Chọn dự án trước khi mở phân hệ."}/></div><div className="ovg-rail-host" ref={setHost}/><div className="ovg-rail-account">{actions}</div></aside>
  <div className="ovg-adaptive-main">{header}{children}</div>
 </AdaptiveRailHost.Provider></Root>;
}

export function ProjectSwitcherButton({scope,name,open,disabled,title,onClick}:{
 scope:string;name:string;open:boolean;disabled?:boolean;title:string;onClick:()=>void;
}){
 return <button type="button" className="ovg-picker-trigger ovg-ws-trigger" aria-haspopup="dialog"
  aria-expanded={open} disabled={disabled} title={title} onClick={onClick}>
  <span className="org">{scope}</span><span className="ovg-workspace-divider">/</span>
  <b>{name}</b><GisIcon name="chevron" size={12}/>
 </button>;
}
