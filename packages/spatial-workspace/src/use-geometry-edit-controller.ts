import {useState,useSyncExternalStore} from "react";
import {GeometryEditController} from "./geometry-edit-controller";

/** Keep one controller instance for the lifetime of the mounted, keyed
 * document. Stable readers make map events see the latest state immediately,
 * including before React commits a batched render. */
export function useGeometryEditController<M,V>(initial:V,equal?:(a:V,b:V)=>boolean,limit?:number){
 const [controller]=useState(()=>new GeometryEditController<M,V>(initial,equal,limit));
 const state=useSyncExternalStore(controller.subscribe,controller.getSnapshot,controller.getSnapshot);
 return {controller,state};
}
