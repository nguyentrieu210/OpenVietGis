import {createContext,useContext,type ReactNode} from "react";
import type {PanelSpec} from "../workbench";

// The host owns business state. Every dockview consumes the same slot contract.
const Slots=createContext<ReadonlyMap<string,ReactNode>>(new Map());
export function WorkbenchSlots({content,children}:{content:ReadonlyMap<string,ReactNode>;children:ReactNode}){
 return <Slots.Provider value={content}>{children}</Slots.Provider>;
}
export function useWorkbenchSlot(id:string){return useContext(Slots).get(id)}
export function visiblePanelIds(specs:readonly PanelSpec[],content:ReadonlyMap<string,ReactNode>){
 return specs.filter(p=>p.persistent||!!content.get(p.id)).map(p=>p.id);
}
export type DockContribution={id:string;title:string;content:ReactNode;placement?:"left"|"right"|"below"|"within";initialWidth?:number;initialHeight?:number};
const validPart=/^[a-z][a-z0-9_-]{0,39}$/;
const size=(n:number|undefined)=>typeof n==="number"&&Number.isFinite(n)&&n>=120&&n<=2000?n:undefined;
// Only trusted, already-authorized host contributions reach this adapter.
export function registerPanelContributions(namespace:string,panels:readonly DockContribution[],render:PanelSpec["render"]){
 const result:{spec:PanelSpec;content:ReactNode}[]=[];
 if(!validPart.test(namespace))return result;
 const seen=new Set<string>();
 for(const p of panels.slice(0,32)){
  if(!validPart.test(p.id)||seen.has(p.id)||typeof p.title!=="string"||!p.title.trim()||p.title.length>160||!p.content)continue;
  seen.add(p.id);
  const placement=p.placement&&["left","right","below","within"].includes(p.placement)?p.placement:"right";
  const initialHeight=size(p.initialHeight);
  result.push({spec:{id:"plugin:"+namespace+":"+p.id,title:p.title,render,placement,initialWidth:size(p.initialWidth)??380,...(initialHeight!==undefined?{initialHeight}:{})},content:p.content});
 }
 return result;
}
