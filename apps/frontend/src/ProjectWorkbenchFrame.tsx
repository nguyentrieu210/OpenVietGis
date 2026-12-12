import {useState,useSyncExternalStore,type ReactNode} from "react";
import {AdaptiveRail,AdaptiveRailHost} from "./AdaptiveRail";
import {Brand} from "./WorkbenchBrand";
import {GisIcon} from "@openvietgis/ui-react/toolbar/gis-icons";
import {IconSettings} from "@openvietgis/ui-react/arco-icons";
import {WorkbenchFrame} from "@openvietgis/ui-react/workbench/frame";

export function projectModePath(mode:"online"|"offline",org:string,project:string){
 const base=location.pathname.startsWith("/devui/")?"/devui":"";
 const scope=encodeURIComponent(org),id=encodeURIComponent(project);
 return base+(mode==="offline"?"/offline-field/"+scope+"/"+id:"/app/organizations/"+scope+"/projects/"+id+"/spatial");
}

function subscribeConnectivity(listener:()=>void){
 window.addEventListener("online",listener);
 window.addEventListener("offline",listener);
 return ()=>{window.removeEventListener("online",listener);window.removeEventListener("offline",listener)};
}
const networkAvailable=()=>navigator.onLine;
export function ProjectStorageMode({mode,switchHref,reason,switchMode}:{mode:"online"|"offline";switchHref?:string;reason?:string;switchMode?:(href:string)=>Promise<void>}){
 const connected=useSyncExternalStore(subscribeConnectivity,networkAvailable);
 const storageLabel=mode==="online"?"Máy chủ":"Thiết bị";
 return <details data-surface="popover" className="ovg-storage-mode"><summary aria-label={"Chế độ dự án: "+(mode==="online"?"Online":"Offline")} title={storageLabel}>{storageLabel}</summary>
  <div><strong>{mode==="online"?"Dự án trên máy chủ":"Dự án trên thiết bị"}</strong>
   <span role="status">{connected?"Thiết bị có kết nối mạng":"Thiết bị đang ngoại tuyến"}</span>
   {switchHref?<a href={switchHref} onClick={event=>{if(switchMode&&!event.ctrlKey&&!event.metaKey&&!event.shiftKey&&!event.altKey){event.preventDefault();void switchMode(switchHref);}}}>{mode==="online"?"Mở gói khảo sát offline":"Mở dự án online"}</a>:<span>{reason}</span>}
  </div></details>;
}

type FrameProps={
 as?:"div"|"main";className:string;project:ReactNode;tools?:ReactNode;
 storage:ReactNode;actions?:ReactNode;children:ReactNode;adaptive?:boolean;compactHeader?:boolean;rail?:ReactNode;onHome?:()=>void;onSettings?:()=>void;onAdmin?:()=>void;
};
export function ProjectWorkbenchFrame({onHome,onSettings,onAdmin,...props}:FrameProps){
 const [host,setHost]=useState<HTMLDivElement|null>(null);
 const settings=onSettings&&<details className="ovg-rail-settings" data-surface="popover"><summary aria-label="Cài đặt" title="Cài đặt"><IconSettings/></summary><div><button type="button" onClick={onSettings}>Cài đặt giao diện</button>{onAdmin&&<button type="button" onClick={onAdmin}>Quản trị tổ chức</button>}</div></details>;
 const frame=<WorkbenchFrame {...props} actions={<>{settings}{props.actions}</>} brand={<Brand onHome={onHome} />} railHostRef={setHost} railFallback={<AdaptiveRail active="home" onChoose={()=>onHome?.()} unavailable={area=>area==="home"?undefined:"Chọn dự án trước khi mở phân hệ."}/>}/>;
 return props.adaptive?<AdaptiveRailHost.Provider value={host}>{frame}</AdaptiveRailHost.Provider>:frame;
}

export function ProjectSwitcherButton({scope,name,open,disabled,title,onClick}:{
 scope:string;name:string;open:boolean;disabled?:boolean;title:string;onClick:()=>void;
}){
 return <button type="button" className="ovg-picker-trigger ovg-ws-trigger" aria-haspopup="dialog"
  aria-expanded={open} disabled={disabled} data-same-scope={scope===name?"true":undefined} aria-label={scope+" / "+name} title={(title??"")+(title?" · ":"")+scope+" / "+name} onClick={onClick}>
  <span className="org">{scope}</span><span className="ovg-workspace-divider">/</span>
  <b>{name}</b><GisIcon name="chevron" size={12}/>
 </button>;
}
