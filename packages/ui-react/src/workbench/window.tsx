import React,{useLayoutEffect,useRef,useState,type ReactNode} from "react";
import {HostedDialog,useModelessSurface} from "../hosted-dialog";
import type {DialogSize} from "../overlays";
import {Splitter} from "./splitter";
import {activateSurface,registerSurface} from "./surfaces";
import "./window.css";
const dialogWidths:Record<DialogSize,number>={xs:380,sm:480,md:640,lg:960,xl:1100,workbench:1280};
/** "modal": a decision, confirmation, destructive operation or transaction. Backdrop, focus trap, Escape cancels.
 * "modeless": a tool window (properties, statistics, references, managers). No backdrop or trap: the map and
 * workbench stay usable, Escape closes it only while it has focus, it can be moved and resized. */
export type WindowSurface="modal"|"modeless";
export type WorkbenchWindowProps={
 /** Stable surface id (e.g. "gis.layer-properties"); defaults to the resize scope, then the title. */
 id?:string;surface?:WindowSurface;
 title:string;close:()=>void;children:ReactNode;resizeScope?:string;size?:DialogSize;footer?:ReactNode;closeOnBackdrop?:boolean;
 /** Accessible name of the close button (e.g. "Đóng phân tích raster"). */
 closeLabel?:string;
 /** While true (a job is running) the close button is disabled and Escape/backdrop do not close. */
 closeDisabled?:boolean;
 /** Extra class on the window shell for feature content styling; never for placement or stacking. */
 className?:string;
};
export function WorkbenchWindow({id,surface="modal",title,close:requestClose,children,resizeScope,size="md",footer,closeOnBackdrop=true,closeLabel="Đóng",closeDisabled=false,className=""}:WorkbenchWindowProps){
 const blocked=useRef(closeDisabled);blocked.current=closeDisabled;
 const close=()=>{if(!blocked.current)requestClose()};
 const [maximized,setMaximized]=useState(false),[offset,setOffset]=useState<{x:number;y:number}|null>(null);
 const host=useRef<HTMLDivElement>(null),modeless=surface==="modeless",surfaceId=id??resizeScope??"window:"+title;
 useLayoutEffect(()=>registerSurface(surfaceId,surface,host.current!),[surfaceId,surface]);
 useModelessSurface(host,close,modeless,()=>!!document.querySelector(".ovg-split-ghost"));
 const width=dialogWidths[size],resizable=!!resizeScope,canMaximize=resizable&&!modeless;
 // Title-bar drag for modeless windows; buttons in the title bar keep their own clicks.
 const drag=(e:React.PointerEvent<HTMLElement>)=>{
  if(!modeless||e.button!==0||(e.target as Element).closest("button,a,input,select,textarea"))return;
  const start={x:e.clientX,y:e.clientY},from=offset??{x:0,y:0},bar=e.currentTarget,r=bar.getBoundingClientRect();bar.setPointerCapture(e.pointerId);
  // The title bar stays inside the viewport, so the window can always be grabbed again.
  const clamp=(v:number,lo:number,hi:number)=>Math.min(Math.max(v,lo),Math.max(lo,hi));
  const move=(m:PointerEvent)=>setOffset({x:from.x+clamp(m.clientX-start.x,-r.left,innerWidth-r.right),y:from.y+clamp(m.clientY-start.y,-r.top,innerHeight-r.bottom)});
  const end=()=>{bar.removeEventListener("pointermove",move);bar.removeEventListener("pointerup",end);bar.removeEventListener("pointercancel",end)};
  bar.addEventListener("pointermove",move);bar.addEventListener("pointerup",end);bar.addEventListener("pointercancel",end);
 };
 const dialog=<HostedDialog title={title} onRequestClose={close} modal={!modeless} escapeBlocked={()=>!!document.querySelector(".ovg-split-ghost")} data-dialog-size={size} className={"live-modal panel ovg-dialog-shell ovg-workbench-window"+(className?" "+className:"")+(resizable?" ovg-resizable-modal":"")+(maximized?" ovg-dialog-maximized":"")} style={{"--ovg-dialog-default-w":width+"px"} as React.CSSProperties}>
  <header onPointerDown={drag} data-drag-handle={modeless?"":undefined}><div><h2>{title}</h2></div>{canMaximize&&<button type="button" aria-label={maximized?"Khôi phục kích thước":"Phóng to cửa sổ"} title={maximized?"Khôi phục":"Phóng to"} onClick={()=>setMaximized(v=>!v)}>{maximized?"❐":"□"}</button>}<button type="button" aria-label={closeLabel} title={closeLabel+" (Esc)"} disabled={closeDisabled} onClick={close}>✕</button></header>
  <div className="live-modal-body ovg:min-w-0 ovg:min-h-0">{children}</div>
  {footer&&<footer className="ovg-dialog-footer ovg-ui-actions">{footer}</footer>}
  {resizable&&!maximized&&<><Splitter storageKey={resizeScope+":w"} cssVar="--ovg-dialog-w" axis="x" edge={modeless?"start":"end"} centered={!modeless} min={Math.min(modeless?320:420,width)} max={1400} defaultSize={width} label="Chiều rộng cửa sổ"/><Splitter storageKey={resizeScope+":h"} cssVar="--ovg-dialog-h" axis="y" edge="end" centered={!modeless} min={modeless?200:300} max={1000} defaultSize={640} label="Chiều cao cửa sổ"/></>}
 </HostedDialog>;
 if(modeless)return <div ref={host} className="ovg-modeless-host" onPointerDownCapture={()=>activateSurface(host.current?.dataset.surfaceId??surfaceId)} onFocusCapture={()=>activateSurface(host.current?.dataset.surfaceId??surfaceId)} style={offset?{transform:`translate(${offset.x}px,${offset.y}px)`}:undefined}>{dialog}</div>;
 return <div ref={host} className="live-shade" onMouseDown={e=>{if(closeOnBackdrop&&e.target===e.currentTarget)close()}}>{dialog}</div>;
}
