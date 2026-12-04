import type {Map as MapSurface} from "../../../../web-next/src/map-surface";

/** Tool-only clicks precede MapLibre selection. Native drag, modifiers and temporary Space-pan keep their listeners. */
export function attachPrimaryMapClick(map:MapSurface,accept:(pixel:[number,number])=>void){
  const canvas=map.getCanvas();
  let origin:{x:number;y:number}|null=null;
  function down(e:PointerEvent){
    origin=e.isPrimary && e.button===0 ? {x:e.clientX,y:e.clientY} : null;
  }
  function cancel(){origin=null;}
  function click(e:MouseEvent){
    const start=origin;origin=null;
    if(!start || e.defaultPrevented || e.button!==0 || e.shiftKey || e.metaKey || e.ctrlKey || e.altKey ||
      document.body.dataset.ovgSpacePan || Math.hypot(e.clientX-start.x,e.clientY-start.y)>4)return;
    const rect=canvas.getBoundingClientRect();
    if(!rect.width || !rect.height)return;
    e.stopImmediatePropagation();e.preventDefault();
    accept([(e.clientX-rect.left)*canvas.clientWidth/rect.width,(e.clientY-rect.top)*canvas.clientHeight/rect.height]);
  }
  canvas.addEventListener("pointerdown",down,true);canvas.addEventListener("pointercancel",cancel,true);
  canvas.addEventListener("click",click,true);window.addEventListener("ovg:space-pan-start",cancel);
  return ()=>{
    canvas.removeEventListener("pointerdown",down,true);canvas.removeEventListener("pointercancel",cancel,true);
    canvas.removeEventListener("click",click,true);window.removeEventListener("ovg:space-pan-start",cancel);
  };
}
