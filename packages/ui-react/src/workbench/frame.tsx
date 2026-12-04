import type {ReactNode,Ref,ButtonHTMLAttributes} from "react";
import "./frame.css";
import "./chrome-theme.css";
export type WorkbenchFrameProps={
 as?:"div"|"main";className:string;brand:ReactNode;project:ReactNode;tools?:ReactNode;
 storage:ReactNode;actions?:ReactNode;children:ReactNode;adaptive?:boolean;compactHeader?:boolean;
 rail?:ReactNode;railFallback?:ReactNode;railHostRef?:Ref<HTMLDivElement>;
};
/** Shared shell; no GIS state, router, API or renderer ownership. */
export function WorkbenchFrame({as:Root="div",className,brand,project,tools,storage,actions,children,adaptive=false,compactHeader=false,rail,railFallback,railHostRef}:WorkbenchFrameProps){
 const header=<header className="top ovg-project-header" data-header-layout={compactHeader?"compact":undefined}>{brand}{project}{storage}<div id="ovg-workspace-topbar">{tools}</div><div className="top-right">{!adaptive&&actions}</div></header>;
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
