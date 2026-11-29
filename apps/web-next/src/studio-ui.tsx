import {Button,Input,Select,Field} from "./ui/primitives";
import {Splitter} from "./Splitter";
import React,{useEffect,useLayoutEffect,useRef,useState,type ReactNode} from "react";
import "./desktop-dialog.css";

// Only the active blocking dialog owns Escape and Tab. Docked tools remain
// non-modal so users can continue working with the map.
const modalStack:HTMLElement[]=[];
const focusable='button:not([disabled]),a[href],input:not([disabled]):not([type=hidden]),select:not([disabled]),textarea:not([disabled]),[tabindex]:not([tabindex="-1"])';
export function useDesktopDialog(ref:React.RefObject<HTMLElement|null>,close:()=>void,enabled=true){
 const latest=useRef(close);latest.current=close;
 useLayoutEffect(()=>{
  const el=ref.current;if(!enabled||!el)return;
  const previous=document.activeElement instanceof HTMLElement?document.activeElement:null;
  modalStack.push(el);
  const items=()=>Array.from(el.querySelectorAll<HTMLElement>(focusable)).filter(x=>x.tabIndex>=0&&!x.matches(":disabled")&&!x.closest('[inert],[hidden],[aria-hidden="true"]')&&x.getClientRects().length>0&&getComputedStyle(x).visibility!=="hidden").sort((a,b)=>(a.tabIndex||Number.MAX_SAFE_INTEGER)-(b.tabIndex||Number.MAX_SAFE_INTEGER));
  const raf=requestAnimationFrame(()=>{if(top()&&!el.contains(document.activeElement))(el.querySelector<HTMLElement>('[autofocus]')??el).focus({preventScroll:true})});
  // Some product dialogs (for example exports) manage their own focus. They
  // suppress this trap only while focus is inside them; an unrelated visible
  // modal elsewhere in the tree must not disable this dialog's Tab loop.
  const foreignDialogOwnsFocus=()=>{const active=document.activeElement;return active instanceof Node&&Array.from(document.querySelectorAll<HTMLElement>('dialog[open],[aria-modal="true"]')).some(x=>x!==el&&!x.contains(el)&&!el.contains(x)&&!modalStack.includes(x)&&x.getClientRects().length>0&&x.contains(active))};
  const top=()=>modalStack.at(-1)===el&&!foreignDialogOwnsFocus();
  const key=(e:KeyboardEvent)=>{if(!top()||e.isComposing)return;
   if(e.key==="Escape"&&document.querySelector(".ovg-split-ghost"))return;
   if(e.key==="Escape"){e.preventDefault();e.stopImmediatePropagation();latest.current();return}
   if(e.key!=="Tab")return;const all=items(),first=all[0],last=all.at(-1),current=document.activeElement;
   // When a boundary is handled here, no workspace shortcut may act on the same key.
   if(!first||!last){e.preventDefault();e.stopImmediatePropagation();el.focus({preventScroll:true});return}
   if(!el.contains(current)||current===el||e.shiftKey&&current===first||!e.shiftKey&&current===last){e.preventDefault();e.stopImmediatePropagation();(e.shiftKey?last:first).focus({preventScroll:true})}
  };
  const contain=(e:FocusEvent)=>{if(top()&&e.target instanceof Node&&!el.contains(e.target)){(items()[0]??el).focus({preventScroll:true})}};
  window.addEventListener("keydown",key,true);document.addEventListener("focusin",contain);
  return()=>{cancelAnimationFrame(raf);window.removeEventListener("keydown",key,true);document.removeEventListener("focusin",contain);const index=modalStack.lastIndexOf(el);if(index>=0)modalStack.splice(index,1);
   requestAnimationFrame(()=>{const current=document.activeElement;if(previous?.isConnected&&(!current||current===document.body||el.contains(current))&&!previous.closest("[inert],[hidden]"))previous.focus({preventScroll:true})})};
 },[ref,enabled]);
}
export type DialogSize="xs"|"sm"|"md"|"lg"|"xl"|"workbench";
const dialogWidths:Record<DialogSize,number>={xs:380,sm:480,md:640,lg:960,xl:1100,workbench:1280};
export function Modal({title,close,children,docked=false,resizeScope,size="md",footer,closeOnBackdrop=true}:{title:string;close:()=>void;children:ReactNode;docked?:boolean;resizeScope?:string;size?:DialogSize;footer?:ReactNode;closeOnBackdrop?:boolean}){
 const panel=useRef<HTMLElement>(null),[maximized,setMaximized]=useState(false);
 const width=dialogWidths[size],resizable=!!resizeScope&&!docked;
 useDesktopDialog(panel,close,!docked);
 return <div className={"live-shade"+(docked?" partner-docked":"")} onMouseDown={e=>{if(closeOnBackdrop&&!docked&&e.target===e.currentTarget)close()}}><section ref={panel} tabIndex={-1} data-dialog-size={size} className={"live-modal panel ovg-dialog-shell"+(resizeScope?" ovg-resizable-modal":"")+(maximized?" ovg-dialog-maximized":"")} style={{"--ovg-dialog-default-w":width+"px"} as React.CSSProperties} role="dialog" aria-modal={!docked} aria-label={title}><header><div><h2>{title}</h2></div>{resizable&&<button type="button" aria-label={maximized?"Khôi phục kích thước":"Phóng to cửa sổ"} title={maximized?"Khôi phục":"Phóng to"} onClick={()=>setMaximized(v=>!v)}>{maximized?"❐":"□"}</button>}<button type="button" aria-label="Đóng" title="Đóng (Esc)" onClick={close}>✕</button></header><div className="live-modal-body ovg:min-w-0 ovg:min-h-0">{children}</div>{footer&&<footer className="ovg-dialog-footer ovg-ui-actions">{footer}</footer>}{resizable&&!maximized&&<><Splitter storageKey={resizeScope+":w"} cssVar="--ovg-dialog-w" axis="x" edge="end" centered min={Math.min(420,width)} max={1400} defaultSize={width} label="Chiều rộng cửa sổ thuộc tính"/><Splitter storageKey={resizeScope+":h"} cssVar="--ovg-dialog-h" axis="y" edge="end" centered min={300} max={1000} defaultSize={640} label="Chiều cao cửa sổ thuộc tính"/></>}</section></div>
}

type Field={name:string;label:string;optional?:boolean;options?:{value:string;label:string}[]};
export function SimpleForm({fields,busy,submit}:{fields:Field[];busy:boolean;submit:(v:Record<string,string>)=>void}){const [v,setV]=useState<Record<string,string>>(()=>Object.fromEntries(fields.map(f=>[f.name,f.optional?"":f.options?.[0]?.value??""])));return <form className="ovg-ui-form" onSubmit={e=>{e.preventDefault();submit(v)}}>{fields.map(f=><Field key={f.name} label={f.label}>{f.options?<Select required={!f.optional} value={v[f.name]} onChange={e=>setV(w=>({...w,[f.name]:e.target.value}))}><option value="">Chọn…</option>{f.options.map(o=><option key={o.value} value={o.value}>{o.label}</option>)}</Select>:<Input required={!f.optional} value={v[f.name]} onChange={e=>setV(w=>({...w,[f.name]:e.target.value}))}/>}</Field>)}<Button type="submit" variant="primary" disabled={busy||fields.some(f=>!f.optional&&!v[f.name]?.trim())}>{busy?"Đang lưu…":"Lưu vào dự án"}</Button></form>}
