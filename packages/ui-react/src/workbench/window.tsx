import React,{useState,type ReactNode} from "react";
import {HostedDialog} from "../hosted-dialog";
import type {DialogSize} from "../overlays";
import {Splitter} from "./splitter";
import "./window.css";
const dialogWidths:Record<DialogSize,number>={xs:380,sm:480,md:640,lg:960,xl:1100,workbench:1280};
export function WorkbenchWindow({title,close,children,docked=false,resizeScope,size="md",footer,closeOnBackdrop=true}:{title:string;close:()=>void;children:ReactNode;docked?:boolean;resizeScope?:string;size?:DialogSize;footer?:ReactNode;closeOnBackdrop?:boolean}){
 const [maximized,setMaximized]=useState(false);
 const width=dialogWidths[size],resizable=!!resizeScope&&!docked;
 return <div className={"live-shade"+(docked?" partner-docked":"")} onMouseDown={e=>{if(closeOnBackdrop&&!docked&&e.target===e.currentTarget)close()}}><HostedDialog title={title} onRequestClose={close} modal={!docked} escapeBlocked={()=>!!document.querySelector(".ovg-split-ghost")} data-dialog-size={size} className={"live-modal panel ovg-dialog-shell ovg-workbench-window"+(resizeScope?" ovg-resizable-modal":"")+(maximized?" ovg-dialog-maximized":"")} style={{"--ovg-dialog-default-w":width+"px"} as React.CSSProperties}><header><div><h2>{title}</h2></div>{resizable&&<button type="button" aria-label={maximized?"Khôi phục kích thước":"Phóng to cửa sổ"} title={maximized?"Khôi phục":"Phóng to"} onClick={()=>setMaximized(v=>!v)}>{maximized?"❐":"□"}</button>}<button type="button" aria-label="Đóng" title="Đóng (Esc)" onClick={close}>✕</button></header><div className="live-modal-body ovg:min-w-0 ovg:min-h-0">{children}</div>{footer&&<footer className="ovg-dialog-footer ovg-ui-actions">{footer}</footer>}{resizable&&!maximized&&<><Splitter storageKey={resizeScope+":w"} cssVar="--ovg-dialog-w" axis="x" edge="end" centered min={Math.min(420,width)} max={1400} defaultSize={width} label="Chiều rộng cửa sổ thuộc tính"/><Splitter storageKey={resizeScope+":h"} cssVar="--ovg-dialog-h" axis="y" edge="end" centered min={300} max={1000} defaultSize={640} label="Chiều cao cửa sổ thuộc tính"/></>}</HostedDialog></div>
}

