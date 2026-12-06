import {useEffect,useRef,useState,type ReactNode,type Ref,type ButtonHTMLAttributes,type KeyboardEvent} from "react";
import {IconMore} from "../arco-icons";
import "./frame.css";
import "./chrome-theme.css";
export type WorkbenchFrameProps={
 as?:"div"|"main";className:string;brand:ReactNode;project:ReactNode;tools?:ReactNode;
 storage:ReactNode;actions?:ReactNode;children:ReactNode;adaptive?:boolean;compactHeader?:boolean;
 rail?:ReactNode;railFallback?:ReactNode;railHostRef?:Ref<HTMLDivElement>;toolsLabel?:string;
};
/** Shared shell; no GIS state, router, API or renderer ownership. */
export function WorkbenchFrame({as:Root="div",className,brand,project,tools,storage,actions,children,adaptive=false,compactHeader=false,rail,railFallback,railHostRef,toolsLabel="Công cụ"}:WorkbenchFrameProps){
 const [toolsOpen,setToolsOpen]=useState(false),headerRef=useRef<HTMLElement>(null);
 // Light dismiss: a tap on the map or a panel, or a command run from the row (shared ovg:menu-command
 // protocol, e.g. via the command palette), closes the phone tools row so it never stays over the map;
 // taps inside the header or in a dialog/menu it opened (command palette, popovers) keep it.
 useEffect(()=>{if(!toolsOpen)return;const close=()=>setToolsOpen(false);const away=(e:PointerEvent)=>{const t=e.target as Element|null;if(!t||headerRef.current?.contains(t)||t.closest('[role=dialog],[role=menu],[role=listbox],.arco-trigger'))return;close()};const left=(e:FocusEvent)=>{const t=e.relatedTarget as Element|null;if(t&&!headerRef.current?.contains(t)&&!t.closest('[role=dialog],[role=menu],[role=listbox],.arco-trigger'))close()};const h=headerRef.current;
  // Capture phase: some controls (dock tab close) stop pointerdown propagation.
  document.addEventListener('pointerdown',away,true);h?.addEventListener('focusout',left);window.addEventListener('ovg:menu-command',close);return()=>{document.removeEventListener('pointerdown',away,true);h?.removeEventListener('focusout',left);window.removeEventListener('ovg:menu-command',close)}},[toolsOpen]);
 // Phone width (CSS-gated): the same tool nodes open under a disclosure instead of wrapping the header; nothing is duplicated or remounted.
 const collapsible=adaptive&&compactHeader&&tools!=null;
 const toggle=collapsible?<WorkbenchHeaderAction className="ovg-header-tools-toggle" label={toolsLabel} icon={<IconMore/>} aria-expanded={toolsOpen} aria-controls="ovg-workspace-topbar" onClick={()=>setToolsOpen(v=>!v)}/>:null;
 const closeTools=collapsible?(e:KeyboardEvent<HTMLDivElement>)=>{const t=e.currentTarget.parentElement?.querySelector<HTMLElement>(".ovg-header-tools-toggle");
  // Wide screens hide the toggle and show the row inline; Escape must not drop focus to <body> there.
  if(e.key!=="Escape"||!toolsOpen||e.defaultPrevented||!t?.offsetParent)return;setToolsOpen(false);t.focus()}:undefined;
 const header=<header ref={headerRef} className="top ovg-project-header" data-header-layout={compactHeader?"compact":undefined}>{brand}{project}{storage}{toggle}<div id="ovg-workspace-topbar" data-open={collapsible&&toolsOpen?"":undefined} onKeyDown={closeTools}>{tools}</div><div className="top-right">{!adaptive&&actions}</div></header>;
 if(!adaptive)return <Root className={className+" ovg-workbench-frame"}>{header}{children}</Root>;
 return <Root className={className+" ovg-workbench-frame ovg-adaptive-frame"}>
  <aside className="ovg-activity-host">
   {rail==null&&<div className="ovg-rail-fallback">{railFallback}</div>}
   <div className="ovg-rail-host" ref={rail==null?railHostRef:undefined}>{rail}</div>
   <div className="ovg-rail-account">{actions}</div>
  </aside>
  <div className="ovg-adaptive-main">{header}{children}</div>
 </Root>;
}

/** A labelled, keyboard-accessible action for the existing Workbench header.
 * Domain handlers, disabled state, toggles and notification counts remain with callers. */
export function WorkbenchHeaderAction({label,icon,className="",title,children,showText=false,...props}:ButtonHTMLAttributes<HTMLButtonElement>&{label:string;icon:ReactNode;showText?:boolean}){
 return <button {...props} type="button" className={"plugin-tool ovg-header-icon-action "+className} aria-label={label} title={title??label}>
  {icon}{showText&&<span className="ovg-header-action-text">{label}</span>}{children}
 </button>;
}
