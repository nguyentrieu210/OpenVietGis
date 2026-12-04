import {useState,useSyncExternalStore} from "react";
import {NativeWriteFence} from "./native-write-fence";
export function useNativeWriteFence<T>(){
 const [fence]=useState(()=>new NativeWriteFence<T>());
 const write=useSyncExternalStore(fence.subscribe,fence.getSnapshot,fence.getSnapshot);
 return {fence,write};
}
