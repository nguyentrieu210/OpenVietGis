import {createContext,useContext,useLayoutEffect,useRef,useState,type ReactNode} from "react";
import {createPortal} from "react-dom";
import {WorkbenchPanelBoundary} from "@openvietgis/ui-react/panel-boundary";

export type ToolSlotId="map-hud"|"editor-hud"|"map-dock"|"editor-dock";
export type ToolSlotState={host:HTMLDivElement;visible:boolean};
export type ToolSlots=Partial<Record<ToolSlotId,ToolSlotState>>;
type ToolPlacement={
  register:(id:ToolSlotId,slot:ToolSlotState|null,previous?:HTMLDivElement)=>void;
  directMap:boolean;directEditor:boolean;hideEditor:()=>void;
};
export const ToolPlacementContext=createContext<ToolPlacement|null>(null);

/** Slots only own placement and visibility. They never instantiate an editor or a map listener. */
export function ToolSlot({id,visible}:{id:ToolSlotId;visible:boolean}){
  const placement=useContext(ToolPlacementContext),ref=useRef<HTMLDivElement>(null);
  const register=placement?.register;
  useLayoutEffect(()=>{
    const host=ref.current;if(!register||!host)return;
    register(id,{host,visible});return ()=>register(id,null,host);
  },[id,visible,register]);
  return <div ref={ref} className="gis-tool-slot" data-tool-slot={id}/>;
}

/** Portal identity is stable: changing from a map HUD to an explicitly opened
 * dock moves the container, not the controller, draft, or React subtree. */
export function ToolSurface({target,children,label}:{target:ToolSlotState|undefined;children:ReactNode;label:string}){
  const [node]=useState(()=>{const n=document.createElement("div");n.className="gis-tool-surface";return n;});
  useLayoutEffect(()=>{
    if(target?.host)target.host.appendChild(node);
    return ()=>node.remove();
  },[node,target?.host]);
  return createPortal(<WorkbenchPanelBoundary renderFallback={retry=><div role="alert">{label} · Không thể mở công cụ. <button type="button" onClick={retry}>Thử lại</button></div>}>{children}</WorkbenchPanelBoundary>,node);
}
