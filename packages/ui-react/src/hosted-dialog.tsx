import React,{createElement,useLayoutEffect,useRef,type HTMLAttributes} from 'react';
/** In-place host surface for docked/resizable product windows. Base UI owns
 * its own portalled modal focus lifecycle; never mount both traps on one panel. */
// Only the active blocking dialog owns Escape and Tab. Docked tools remain
// non-modal so users can continue working with the map.
const modalStack:HTMLElement[]=[];
export function visibleModal(exclude?:HTMLElement|null){
 const dialogs=document.querySelectorAll<HTMLElement>('[aria-modal="true"],dialog[open]');
 for(const el of Array.from(dialogs).reverse()){
  if(el===exclude||el.closest('[inert],[hidden],[aria-hidden="true"]')||getComputedStyle(el).visibility==='hidden')continue;
  const rect=el.getBoundingClientRect();
  if(rect.width>0&&rect.height>0)return el;
 }
 return null;
}
// Where focus came from last: a field with autoFocus is focused during React's commit, before the dialog's
// layout effect can record the opener, so the opener is the element that focus left.
let focusOrigin:HTMLElement|null=null;
if(typeof document!=="undefined")document.addEventListener("focusin",e=>{if(e.relatedTarget instanceof HTMLElement)focusOrigin=e.relatedTarget},true);
const focusable='button:not([disabled]),a[href],input:not([disabled]):not([type=hidden]),select:not([disabled]),textarea:not([disabled]),[tabindex]:not([tabindex="-1"])';
export function useHostedDialog(ref:React.RefObject<HTMLElement|null>,close:()=>void,enabled=true,escapeBlocked?:()=>boolean){
 const latest=useRef(close);latest.current=close;const blocked=useRef(escapeBlocked);blocked.current=escapeBlocked;
 const pendingRestore=useRef<{frame:number;dialog:HTMLElement;opener:HTMLElement|null}|null>(null);
 useLayoutEffect(()=>{
  const el=ref.current;if(!enabled||!el)return;
  const pending=pendingRestore.current;
  let previous=document.activeElement instanceof HTMLElement?document.activeElement:null;
  if(previous&&el.contains(previous))previous=focusOrigin&&!el.contains(focusOrigin)?focusOrigin:null;
  if(pending){
   cancelAnimationFrame(pending.frame);
   // Strict Mode reattaches the same modal before the scheduled restoration.
   if(pending.dialog===el)previous=pending.opener;
   pendingRestore.current=null;
  }
  modalStack.push(el);
  const items=()=>Array.from(el.querySelectorAll<HTMLElement>(focusable)).filter(x=>x.tabIndex>=0&&!x.matches(":disabled")&&!x.closest('[inert],[hidden],[aria-hidden="true"]')&&x.getClientRects().length>0&&getComputedStyle(x).visibility!=="hidden").sort((a,b)=>(a.tabIndex||Number.MAX_SAFE_INTEGER)-(b.tabIndex||Number.MAX_SAFE_INTEGER));
  const raf=requestAnimationFrame(()=>{if(top()&&!el.contains(document.activeElement))(el.querySelector<HTMLElement>('[autofocus]')??el).focus({preventScroll:true})});
  // Some product dialogs (for example exports) manage their own focus. They
  // suppress this trap only while focus is inside them; an unrelated visible
  // modal elsewhere in the tree must not disable this dialog's Tab loop.
  const foreignDialogOwnsFocus=()=>{const active=document.activeElement;return active instanceof Node&&Array.from(document.querySelectorAll<HTMLElement>('dialog[open],[aria-modal="true"]')).some(x=>x!==el&&!x.contains(el)&&!el.contains(x)&&!modalStack.includes(x)&&x.getClientRects().length>0&&x.contains(active))};
  const top=()=>modalStack.at(-1)===el&&!foreignDialogOwnsFocus();
  const key=(e:KeyboardEvent)=>{if(!top()||e.isComposing)return;
   if(e.key==="Escape"&&blocked.current?.())return;
   if(e.key==="Escape"){e.preventDefault();e.stopImmediatePropagation();latest.current();return}
   if(e.key!=="Tab")return;const all=items(),first=all[0],last=all.at(-1),current=document.activeElement;
   if(!first||!last){e.preventDefault();el.focus();return}
   if(!el.contains(current)||current===el||e.shiftKey&&current===first||!e.shiftKey&&current===last){e.preventDefault();(e.shiftKey?last:first).focus()}
  };
  const contain=(e:FocusEvent)=>{if(top()&&e.target instanceof Node&&!el.contains(e.target)){(items()[0]??el).focus({preventScroll:true})}};
  window.addEventListener("keydown",key,true);document.addEventListener("focusin",contain);
  return()=>{cancelAnimationFrame(raf);window.removeEventListener("keydown",key,true);document.removeEventListener("focusin",contain);const index=modalStack.lastIndexOf(el);if(index>=0)modalStack.splice(index,1);
   const frame=requestAnimationFrame(()=>{
    pendingRestore.current=null;
    const current=document.activeElement;
    if(previous?.isConnected&&(!current||current===document.body||el.contains(current))&&!previous.closest("[inert],[hidden]"))previous.focus({preventScroll:true});
   });
   pendingRestore.current={frame,dialog:el,opener:previous};
  };
 },[ref,enabled]);
}

/** Modeless window lifecycle (surface kind "modeless"): no trap and no backdrop, so the map stays usable.
 * Focus moves into the window when it opens and returns to the opener when it closes, if focus was still in
 * the window. Escape closes it only while focus is inside it, and never while an inner popup (an expanded
 * select/menu) or a nested dialog owns the key. */
export function useModelessSurface(ref:React.RefObject<HTMLElement|null>,close:()=>void,enabled=true,escapeBlocked?:()=>boolean){
 const latest=useRef(close);latest.current=close;const blocked=useRef(escapeBlocked);blocked.current=escapeBlocked;
 useLayoutEffect(()=>{
  const el=ref.current;if(!enabled||!el)return;
  const active=document.activeElement,opener=active instanceof HTMLElement&&active!==document.body&&!el.contains(active)?active:null;
  const target=()=>el.querySelector<HTMLElement>('[autofocus]')??el.querySelector<HTMLElement>('[role=dialog]')??el;
  const raf=requestAnimationFrame(()=>{if(!el.contains(document.activeElement)&&!visibleModal())target().focus({preventScroll:true})});
  const key=(e:KeyboardEvent)=>{
   if(e.key!=='Escape'||e.defaultPrevented||e.isComposing||blocked.current?.())return;
   const t=e.target instanceof Element?e.target:null,inner=t?.closest('[role=dialog]');
   if(inner&&inner!==(el.querySelector('[role=dialog]')??el))return;
   if(t?.closest('[aria-expanded="true"],details[data-surface=popover][open]'))return; // an inner popup takes Escape first
   e.preventDefault();e.stopPropagation();latest.current();
  };
  el.addEventListener('keydown',key);
  return()=>{cancelAnimationFrame(raf);el.removeEventListener('keydown',key);const inside=el.contains(document.activeElement);
   requestAnimationFrame(()=>{const current=document.activeElement;if(opener?.isConnected&&(inside||!current||current===document.body)&&!opener.closest('[inert],[hidden]'))opener.focus({preventScroll:true})})};
 },[ref,enabled]);
}

export type HostedDialogProps=HTMLAttributes<HTMLElement>&{as?:'section'|'div';title:string;onRequestClose:()=>void;modal?:boolean;escapeBlocked?:()=>boolean};
export function HostedDialog({as='section',title,onRequestClose,modal=true,escapeBlocked,children,...props}:HostedDialogProps){
 const ref=useRef<HTMLElement>(null);useHostedDialog(ref,onRequestClose,modal,escapeBlocked);
 return createElement(as,{...props,ref,tabIndex:-1,role:'dialog','aria-modal':modal,'aria-label':title},children);
}
