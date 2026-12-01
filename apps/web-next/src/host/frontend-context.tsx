import {createContext,useContext,type ReactNode} from "react";
import type {FrontendRuntime} from "./frontend-runtime";

// Web and Desktop now receive their capabilities from one root provider,
// not separate component trees guessing from the URL or window globals.
const Runtime=createContext<FrontendRuntime|null>(null);
export function FrontendRuntimeProvider({runtime,children}:{runtime:FrontendRuntime;children:ReactNode}){
 return <Runtime.Provider value={runtime}>{children}</Runtime.Provider>;
}
export function useFrontendRuntime(){
 const runtime=useContext(Runtime);
 if(!runtime)throw Error("Frontend runtime provider is missing");
 return runtime;
}
