import type {Map as MapSurface} from "../../../../web-next/src/map-surface";
import {attachSpacePanController} from "../../../../../packages/spatial-workspace/src/space-pan";
export function attachSpacePan(map:MapSurface){
 const canvas=map.getCanvas();let cursor=canvas.style.cursor;
 const visible=()=>canvas.checkVisibility()&&!canvas.closest("[inert]");
 return attachSpacePanController({map:()=>map,enabled:visible,
  modalOpen:()=>Array.from(document.querySelectorAll<HTMLElement>('[aria-modal="true"],dialog[open]')).some(el=>el.checkVisibility()),
  target:(_m,t)=>canvas.contains(t),canStart:(_m,target,pointer)=>{
   if(target!==canvas&&!(target===document.body&&pointer&&canvas.contains(document.elementFromPoint(pointer.x,pointer.y))))return false;
   cursor=canvas.style.cursor;return true;
  },preserveView:()=>{},cursor:()=>cursor});
}
