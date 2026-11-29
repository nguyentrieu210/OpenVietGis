/** Shared interruption boundary for map tools that commit only on a map mouseup. */
export function attachGestureCancellation(win:Window,doc:Document,canvas:HTMLElement,active:()=>boolean,cancel:()=>void){
 const abort=()=>{if(active())cancel()};
 const outside=(e:MouseEvent)=>{if(e.button!==0||!active())return;const r=canvas.getBoundingClientRect();if(!(e.target instanceof Node)||!canvas.contains(e.target)||e.clientX<r.left||e.clientX>r.right||e.clientY<r.top||e.clientY>r.bottom)abort()};
 const release=(e:MouseEvent)=>{if(e.button===0)abort()};
 const pointerOutside=(e:PointerEvent)=>{if(e.pointerType!=='touch')outside(e)};
 const pointerCancel=(e:PointerEvent)=>{if(e.pointerType!=='touch')abort()};
 const missed=(e:MouseEvent)=>{if(!(e.buttons&1))abort()};
 const pointerMissed=(e:PointerEvent)=>{if(e.pointerType!=='touch')missed(e)};
 const key=(e:KeyboardEvent)=>{if(e.key==='Escape')abort()};
 const hidden=()=>{if(doc.hidden)abort()};
 win.addEventListener('pointerup',pointerOutside,true);win.addEventListener('mouseup',outside,true);win.addEventListener('mouseup',release);
 win.addEventListener('pointermove',pointerMissed,true);win.addEventListener('mousemove',missed,true);win.addEventListener('pointercancel',pointerCancel,true);win.addEventListener('lostpointercapture',pointerCancel,true);
 win.addEventListener('blur',abort);win.addEventListener('ovg:space-pan-start',abort);win.addEventListener('keydown',key,true);doc.addEventListener('visibilitychange',hidden);
 return ()=>{abort();win.removeEventListener('pointerup',pointerOutside,true);win.removeEventListener('mouseup',outside,true);win.removeEventListener('mouseup',release);win.removeEventListener('pointermove',pointerMissed,true);win.removeEventListener('mousemove',missed,true);win.removeEventListener('pointercancel',pointerCancel,true);win.removeEventListener('lostpointercapture',pointerCancel,true);win.removeEventListener('blur',abort);win.removeEventListener('ovg:space-pan-start',abort);win.removeEventListener('keydown',key,true);doc.removeEventListener('visibilitychange',hidden)};
}
