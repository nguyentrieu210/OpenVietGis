import {attachSelectionDrag} from "../../../../web-next/src/selection-drag";
import type {Map as MapSurface,MapMouseEvent} from "../../../../web-next/src/map-surface";
import {sameKeys} from "../../../../web-next/src/query-selection";
import type {GisWorkspace} from "./context";
import {currentHit} from "./map-interaction";

export function attachBoxSelection(map:MapSurface, current:()=>{gis:GisWorkspace|null;visible?:ReadonlySet<string>},
  suppress:(value:boolean)=>void, report:(message:string)=>void) {
  const canvas=map.getCanvas();
  let rectangle:HTMLDivElement | undefined, before:GisWorkspace|null=null;
  const drag=attachSelectionDrag(window,document,{
    allowed:()=>{
      const {gis,visible}=current(), id=before?.activeLayerId;
      return !!before && !!gis && !!id && gis.activeLayerId===id && !!visible?.has(id) &&
        gis.entries.get(id)===before.entries.get(id) && sameKeys(before.selection,gis.selection) &&
        !gis.editDraft && !gis.editBusy && !document.body.dataset.ovgSpacePan;
    },
    point:event=>{const r=canvas.getBoundingClientRect();return r.width && r.height ? {x:event.clientX-r.left,y:event.clientY-r.top} : null;},
    inside:event=>event.target===canvas,
    preview:(a,b)=>{
      if(!rectangle){rectangle=document.createElement("div");rectangle.className="gis-selection-box";map.getCanvasContainer().appendChild(rectangle);}
      Object.assign(rectangle.style,{left:Math.min(a.x,b.x)+"px",top:Math.min(a.y,b.y)+"px",
        width:Math.abs(a.x-b.x)+"px",height:Math.abs(a.y-b.y)+"px"});
    },
    clear:()=>{rectangle?.remove();rectangle=undefined;},
    suppressClick:()=>suppress(true),
    error:e=>report(e instanceof Error ? e.message : String(e)),
    commit:({start:a,end:b,remove})=>{
      const {gis,visible}=current(),id=gis?.activeLayerId;
      if(!gis || !id || !visible || !map.getLayer("layer-"+id))return;
      const hits=map.queryRenderedFeatures([[Math.min(a.x,b.x),Math.min(a.y,b.y)],[Math.max(a.x,b.x),Math.max(a.y,b.y)]],{layers:["layer-"+id]});
      const fids=hits.flatMap(f=>{const hit=currentHit(f,gis.entries,visible);return hit ? [hit.fid] : [];});
      if(fids.length)gis.selectFeatures(id,fids,remove?"remove":"add");
    }
  });
  const down=(event:MapMouseEvent)=>{
    drag.cancel();suppress(false);
    before=current().gis;
    if(event.originalEvent.button===0 && event.originalEvent.shiftKey && drag.start(event.point,event.originalEvent))event.preventDefault();
  };
  map.on("mousedown",down);map.on("movestart",drag.cancel);map.on("resize",drag.cancel);
  return ()=>{drag.dispose();map.off("mousedown",down);map.off("movestart",drag.cancel);map.off("resize",drag.cancel);};
}
