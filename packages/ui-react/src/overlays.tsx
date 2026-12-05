import {useId,useLayoutEffect,useRef,useState,type ReactNode} from 'react';
import {createPortal} from 'react-dom';
import {Dropdown,Menu as ArcoMenu,Popover as ArcoPopover,Tooltip as ArcoTooltip} from './arco';
import {Button} from './primitives';
import {HostedDialog,visibleModal} from './hosted-dialog';

export type DialogSize='xs'|'sm'|'md'|'lg'|'xl'|'workbench';
// Use the existing Workbench modal focus owner for both portalled and docked
// windows. No second focus trap, including nested resizable GIS windows.
export function Dialog({open,onOpenChange,title,description,children,footer,size='md',closeLabel='Close',closeOnBackdrop=true}:{open:boolean;onOpenChange:(open:boolean)=>void;title:string;description?:string;children:ReactNode;footer?:ReactNode;size?:DialogSize;closeLabel?:string;closeOnBackdrop?:boolean}){
 const descId=useId();if(!open)return null;
 return createPortal(<><div className="ovg-v2-backdrop" onClick={()=>{if(closeOnBackdrop)onOpenChange(false)}}/>
  <HostedDialog title={title} onRequestClose={()=>onOpenChange(false)} className="ovg-v2-dialog" data-size={size} aria-describedby={description?descId:undefined}>
   <header className="ovg-v2-dialog-header"><h2 className="ovg-v2-title">{title}</h2><Button variant="ghost" aria-label={closeLabel} onClick={()=>onOpenChange(false)}>×</Button></header>
   <div className="ovg-v2-dialog-body">{description&&<p id={descId} className="ovg-v2-description">{description}</p>}{children}</div>
   {footer&&<footer className="ovg-v2-dialog-footer">{footer}</footer>}
  </HostedDialog></>,document.body);
}
export type MenuItem={id:string;label:string;disabled?:boolean;onSelect:()=>void};
export function Menu({label,items}:{label:string;items:readonly MenuItem[]}){
 const menu=<ArcoMenu onClickMenuItem={id=>{const item=items.find(i=>i.id===id);if(item&&!item.disabled)item.onSelect()}}>{items.map(i=><ArcoMenu.Item key={i.id} disabled={!!i.disabled} aria-disabled={i.disabled||undefined}>{i.label}</ArcoMenu.Item>)}</ArcoMenu>;
 return <Dropdown trigger="click" droplist={menu} position="bl"><Button aria-haspopup="menu">{label}</Button></Dropdown>;
}
export function Popover({label,title,children}:{label:string;title:string;children:ReactNode}){
 const [open,setOpen]=useState(false),trigger=useRef<HTMLButtonElement>(null);
 // Escape belongs to the visible layout surface even when a dock operation
 // moves focus to a map canvas. Do not consume Escape from a blocking modal.
 useLayoutEffect(()=>{
  if(!open)return;
  const key=(e:KeyboardEvent)=>{
   if(e.key!=="Escape"||e.isComposing||e.defaultPrevented||visibleModal())return;
   e.preventDefault();e.stopImmediatePropagation();setOpen(false);
   trigger.current?.focus({preventScroll:true});
  };
  window.addEventListener("keydown",key,true);
  return()=>window.removeEventListener("keydown",key,true);
 },[open]);
 // Arco keeps its popup mounted for the exit transition. Hide its controls
 // at logical close so no stale focus/click target survives the transition.
 return <ArcoPopover trigger="click" position="bl" escToClose={false} popupVisible={open} onVisibleChange={setOpen}
  title={<span className="ovg-v2-title">{title}</span>} content={<div className="ovg-v2-popover" hidden={!open} inert={!open}>{children}</div>}
  triggerProps={{autoFitPosition:true}}><Button ref={trigger} aria-haspopup="dialog" aria-expanded={open}>{label}</Button></ArcoPopover>;
}
export function Tooltip({label,children}:{label:string;children:ReactNode}){
 return <ArcoTooltip content={label}><Button>{children}</Button></ArcoTooltip>;
}
