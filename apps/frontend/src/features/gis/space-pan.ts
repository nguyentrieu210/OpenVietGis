import type {Map as MapSurface} from "../../../../web-next/src/map-surface";

/** Temporary pan belongs to the visible map canvas. The camera receives ordinary user moves. */
export function attachSpacePan(map:MapSurface) {
  const canvas=map.getCanvas();
  let last:{x:number;y:number} | null=null;
  let held=false, previousPan=false, previousCursor="", suppressClick=false;
  let dx=0, dy=0, frame=0;
  function flush() {
    frame=0;
    if(dx || dy)map.panBy([-dx,-dy],{duration:0});
    dx=dy=0;
  }
  function release() {
    if(!held)return;
    if(frame){cancelAnimationFrame(frame);flush();}
    held=false;
    delete document.body.dataset.ovgSpacePan;
    canvas.style.cursor=previousCursor;
    if(previousPan)map.dragPan.enable();
  }
  function stop(event:Event) {event.preventDefault();event.stopImmediatePropagation();}
  function keydown(event:KeyboardEvent) {
    if(event.code!=="Space" || event.defaultPrevented || event.isComposing || event.altKey || event.ctrlKey || event.metaKey)return;
    if(event.target!==canvas && !(event.target===document.body && last))return;
    if(!canvas.checkVisibility() || canvas.closest("[inert]") ||
        Array.from(document.querySelectorAll<HTMLElement>('[aria-modal="true"], dialog[open]')).some(el=>el.checkVisibility()))return;
    stop(event);
    if(held)return;
    previousPan=map.dragPan.isEnabled();
    previousCursor=canvas.style.cursor;
    held=true;
    document.body.dataset.ovgSpacePan="1";
    window.dispatchEvent(new Event("ovg:space-pan-start"));
    map.stop(); map.dragPan.disable(); canvas.style.cursor="grab";
  }
  function keyup(event:KeyboardEvent) {
    if(held && event.code==="Space"){stop(event);release();}
  }
  function move(event:PointerEvent) {
    if(event.pointerType==="touch")return;
    if(held && last){
      dx+=event.clientX-last.x;dy+=event.clientY-last.y;
      if(!frame)frame=requestAnimationFrame(flush);
    }
    last={x:event.clientX,y:event.clientY};
  }
  function leave(){last=null;}
  function down(event:MouseEvent){
    suppressClick=held;
    if(held)stop(event);
  }
  function click(event:MouseEvent){
    if(held || suppressClick){stop(event);suppressClick=false;}
  }
  const cancel=()=>{release();leave();};
  const hidden=()=>{if(document.hidden)cancel();};
  window.addEventListener("keydown",keydown,true);
  window.addEventListener("keyup",keyup,true);
  window.addEventListener("blur",cancel);
  document.addEventListener("visibilitychange",hidden);
  canvas.addEventListener("blur",cancel);
  canvas.addEventListener("pointermove",move);
  canvas.addEventListener("pointerleave",leave);
  canvas.addEventListener("pointercancel",cancel);
  canvas.addEventListener("mousedown",down,true);
  canvas.addEventListener("click",click,true);
  return ()=>{
    cancel();
    window.removeEventListener("keydown",keydown,true);
    window.removeEventListener("keyup",keyup,true);
    window.removeEventListener("blur",cancel);
    document.removeEventListener("visibilitychange",hidden);
    canvas.removeEventListener("blur",cancel);
    canvas.removeEventListener("pointermove",move);
    canvas.removeEventListener("pointerleave",leave);
    canvas.removeEventListener("pointercancel",cancel);
    canvas.removeEventListener("mousedown",down,true);
    canvas.removeEventListener("click",click,true);
  };
}
