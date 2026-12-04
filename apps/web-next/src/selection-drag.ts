import {mapSelectionMode} from "@openvietgis/spatial-workspace/map-selection";
/** One owner for the transient selection rectangle; never owns persisted selection. */
export type ScreenPoint={x:number;y:number};
export type SelectionGesture={start:ScreenPoint;end:ScreenPoint;add:boolean;remove:boolean};
type Active={start:ScreenPoint;add:boolean;remove:boolean;dragged:boolean};
type Options={allowed:()=>boolean;point:(e:MouseEvent)=>ScreenPoint|null;inside:(e:MouseEvent)=>boolean;preview:(a:ScreenPoint,b:ScreenPoint)=>void;clear:()=>void;commit:(g:SelectionGesture)=>void;suppressClick:()=>void;error:(e:unknown)=>void};
export function attachSelectionDrag(win:Window,doc:Document,o:Options){
 let active:Active|null=null;
 const take=()=>{const a=active;active=null;if(a)o.clear();return a};
 const cancel=()=>{const a=take();if(a)o.suppressClick()};
 const start=(p:ScreenPoint,e:Pick<MouseEvent,'ctrlKey'|'metaKey'|'shiftKey'|'altKey'>)=>{cancel();if(!o.allowed())return false;const mode=mapSelectionMode(e);active={start:p,add:mode==="add",remove:mode==="remove",dragged:false};return true};
 const move=(e:MouseEvent)=>{if(!active)return;if(!o.allowed()||!(e.buttons&1)){cancel();return}const p=o.point(e);if(!p){cancel();return}if(!active.dragged&&Math.hypot(p.x-active.start.x,p.y-active.start.y)<5)return;active.dragged=true;o.preview(active.start,p)};
 const end=(e:MouseEvent)=>{if(!active||e.button!==0)return;const p=o.point(e),valid=o.allowed()&&o.inside(e)&&p!==null;const a=take()!;const dragged=a.dragged||(p!==null&&Math.hypot(p.x-a.start.x,p.y-a.start.y)>=5);if(!dragged)return;o.suppressClick();if(!valid||!p)return;try{o.commit({start:a.start,end:p,add:a.add,remove:a.remove})}catch(err){o.error(err)}};
 const mousePointer=(e:PointerEvent)=>e.pointerType==='mouse'||e.pointerType==='pen';
 const pointerMove=(e:PointerEvent)=>{if(mousePointer(e))move(e)};
 const pointerUp=(e:PointerEvent)=>{if(mousePointer(e))end(e)};
 const pointerCancel=(e:PointerEvent)=>{if(mousePointer(e))cancel()};
 const key=(e:KeyboardEvent)=>{if(active&&e.key==='Escape'){cancel();e.preventDefault();e.stopImmediatePropagation()}};
 const visibility=()=>{if(doc.hidden)cancel()};
 win.addEventListener('pointermove',pointerMove,true);win.addEventListener('mousemove',move,true);
 win.addEventListener('pointerup',pointerUp,true);win.addEventListener('mouseup',end,true);
 win.addEventListener('pointercancel',pointerCancel,true);win.addEventListener('lostpointercapture',pointerCancel,true);
 win.addEventListener('blur',cancel);win.addEventListener('keydown',key,true);win.addEventListener('ovg:space-pan-start',cancel);doc.addEventListener('visibilitychange',visibility);
 return {start,cancel,check:()=>{if(active&&!o.allowed())cancel()},dispose:()=>{cancel();win.removeEventListener('pointermove',pointerMove,true);win.removeEventListener('mousemove',move,true);win.removeEventListener('pointerup',pointerUp,true);win.removeEventListener('mouseup',end,true);win.removeEventListener('pointercancel',pointerCancel,true);win.removeEventListener('lostpointercapture',pointerCancel,true);win.removeEventListener('blur',cancel);win.removeEventListener('keydown',key,true);win.removeEventListener('ovg:space-pan-start',cancel);doc.removeEventListener('visibilitychange',visibility)}};
}
