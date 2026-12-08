/** Shared QGIS-compatible temporary pan. Map ownership, visibility and
 * draft-dependent cursor are injected by each host; no GIS engine duplicate. */
export interface PanMap {
 getContainer():HTMLElement;getCanvas():HTMLCanvasElement;
 unproject(pixel:[number,number]):{lng:number;lat:number};
 jumpTo(options:{center:{lng:number;lat:number}}):unknown;
 stop():unknown;dragPan:{isEnabled():boolean;enable():void;disable():void};
}
export interface SpacePanHost {
 map():PanMap|null|undefined;
 enabled():boolean;
 modalOpen():boolean;
 target(map:PanMap,target:Element):boolean;
 canStart(map:PanMap,target:HTMLElement|null,pointer:{x:number;y:number}|null):boolean;
 preserveView():void;
 cursor():string;
}
export function attachSpacePanController(host:SpacePanHost){
 let held=false;let heldMap:PanMap|null=null;let previous=true;let drag:{x:number;y:number}|null=null;let suppress=false;let frame=0;let dx=0,dy=0;let pointer:{x:number;y:number}|null=null;
  const flush=()=>{frame=0;const m=heldMap;if(m&&(dx||dy)){const canvas=m.getCanvas(),c=m.unproject([canvas.clientWidth/2-dx,canvas.clientHeight/2-dy]);dx=dy=0;host.preserveView();m.jumpTo({center:c})}else{dx=dy=0}};
  const endDrag=()=>{if(frame){cancelAnimationFrame(frame);flush()}drag=null;if(held)delete document.body.dataset.ovgSpaceDragging};
  const release=()=>{if(!held)return;endDrag();held=false;delete document.body.dataset.ovgSpacePan;const m=heldMap;heldMap=null;if(m){if(previous)m.dragPan.enable();else m.dragPan.disable();m.getCanvas().style.cursor=host.cursor()}};
  const mapTarget=(target:EventTarget|null)=>{const m=host.map();return !!m&&target instanceof Element&&host.target(m,target)&&!target.closest("button:not(.advanced-vertex),input,textarea,a,.core-command,.ovg-map-mode,.ovg-chat-pane,.core-workbench,.live-modal")};
  const onMap=(e:MouseEvent)=>mapTarget(e.target);
  const pointerOnMap=()=>!!pointer&&mapTarget(document.elementFromPoint(pointer.x,pointer.y));
  const track=(e:PointerEvent)=>{pointer={x:e.clientX,y:e.clientY}};
  const stop=(e:Event)=>{e.preventDefault();e.stopImmediatePropagation()};
  const down=(e:KeyboardEvent)=>{if(e.code!=="Space"&&e.key!==" "&&e.key!=="Spacebar"&&e.keyCode!==32)return;if(!host.enabled()||e.defaultPrevented||e.isComposing||e.ctrlKey||e.altKey||e.metaKey||host.modalOpen())return;const target=e.target instanceof HTMLElement?e.target:null;const input=target?.closest("input,textarea,select,[contenteditable]:not([contenteditable=false])");if(input||target?.closest("button,a,[role=button],[role=separator],[data-surface=modeless],[data-surface=drawer]"))return;const m=host.map();if(!m||!host.canStart(m,target,pointer)||!m.getContainer().getClientRects().length||m.getContainer().closest('[inert]')||m.getContainer().closest('[data-workspace-mode="3d"]'))return;if(document.body.dataset.ovgSpacePan&&!held)return;stop(e);if(held)return;held=true;heldMap=m;document.body.dataset.ovgSpacePan="1";window.dispatchEvent(new Event("ovg:space-pan-start"));previous=m.dragPan.isEnabled();m.stop();m.dragPan.disable();m.getCanvas().focus({preventScroll:true});m.getCanvas().style.cursor="grab";drag=pointerOnMap()&&pointer?{...pointer}:null};
  const up=(e:KeyboardEvent)=>{if((e.code==="Space"||e.key===" "||e.key==="Spacebar"||e.keyCode===32)&&held){stop(e);release()}};
  const mouseDown=(e:PointerEvent)=>{suppress=false;if(!held||e.button!==0||!onMap(e))return;stop(e);drag={x:e.clientX,y:e.clientY};try{host.map()?.getCanvas().setPointerCapture(e.pointerId)}catch{}suppress=true;document.body.dataset.ovgSpaceDragging="1"};
  const mouseMove=(e:MouseEvent)=>{if(!held)return;if(!host.enabled()||host.map()!==heldMap){release();return}if(!onMap(e)&&!(e.buttons&1)){endDrag();return}stop(e);const next={x:e.clientX,y:e.clientY};if(drag){dx+=next.x-drag.x;dy+=next.y-drag.y;if(dx||dy){document.body.dataset.ovgSpaceDragging="1";if(!frame)frame=requestAnimationFrame(flush)}}drag=next};
  const mouseUp=(e:MouseEvent)=>{if(e.button!==0||!suppress)return;stop(e);if(held){drag={x:e.clientX,y:e.clientY}}else endDrag()};
  const click=(e:MouseEvent)=>{if(suppress||(held&&onMap(e))){stop(e);suppress=false}};
  const hidden=()=>{if(document.hidden)release()};const cancelled=()=>{endDrag();suppress=false;release()};
  window.addEventListener("pointermove",track,true);window.addEventListener("pointerdown",track,true);window.addEventListener("keydown",down,true);window.addEventListener("keyup",up,true);window.addEventListener("pointerdown",mouseDown,true);window.addEventListener("pointermove",mouseMove,true);window.addEventListener("pointerup",mouseUp,true);window.addEventListener("click",click,true);window.addEventListener("pointercancel",cancelled,true);window.addEventListener("blur",release);document.addEventListener("visibilitychange",hidden);
  return()=>{window.removeEventListener("pointermove",track,true);window.removeEventListener("pointerdown",track,true);window.removeEventListener("keydown",down,true);window.removeEventListener("keyup",up,true);window.removeEventListener("pointerdown",mouseDown,true);window.removeEventListener("pointermove",mouseMove,true);window.removeEventListener("pointerup",mouseUp,true);window.removeEventListener("click",click,true);window.removeEventListener("pointercancel",cancelled,true);window.removeEventListener("blur",release);document.removeEventListener("visibilitychange",hidden);release()}
}
