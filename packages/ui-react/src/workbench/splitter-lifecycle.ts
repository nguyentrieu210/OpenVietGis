export type SplitterPointerCallbacks={move:(event:PointerEvent)=>void;finish:(commit:boolean)=>void};
/** Owns one splitter pointer session. Every terminal path removes listeners once. */
export function attachSplitterPointerLifecycle(win:Window,element:HTMLElement,pointerId:number,callbacks:SplitterPointerCallbacks){
 let done=false;
 const cleanup=()=>{win.removeEventListener('pointermove',move);win.removeEventListener('pointerup',up);win.removeEventListener('pointercancel',cancel);element.removeEventListener('lostpointercapture',cancel);win.removeEventListener('blur',blur);win.removeEventListener('keydown',key,true)};
 const settle=(commit:boolean)=>{if(done)return;done=true;cleanup();callbacks.finish(commit)};
 const move=(event:PointerEvent)=>{if(event.pointerId===pointerId)callbacks.move(event)};
 const up=(event:PointerEvent)=>{if(event.pointerId!==pointerId)return;callbacks.move(event);settle(true)};
 const cancel=(event:PointerEvent)=>{if(event.pointerId===pointerId)settle(false)};
 const blur=()=>settle(false);
 const key=(event:KeyboardEvent)=>{if(event.key!=='Escape')return;event.preventDefault();event.stopPropagation();settle(false)};
 win.addEventListener('pointermove',move);win.addEventListener('pointerup',up);win.addEventListener('pointercancel',cancel);element.addEventListener('lostpointercapture',cancel);win.addEventListener('blur',blur);win.addEventListener('keydown',key,true);
 return {cancel:()=>settle(false),dispose:()=>settle(false),active:()=>!done};
}
