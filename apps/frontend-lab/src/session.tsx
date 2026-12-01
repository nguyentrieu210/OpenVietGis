import {createContext,useCallback,useContext,useEffect,useRef,useState,type ReactNode} from "react";
import {ApiError,getCurrentUser,loadCsrfToken,logout,type CurrentUser} from "@openvietgis/client-sdk";
import {apiClient} from "./api";
import {reconcileSessionActor} from "../../web-next/src/session-actor";
type SessionState={status:"idle"|"checking"|"anonymous"|"active"|"unavailable"|"disabled";account:CurrentUser|null};
type Session={state:SessionState;refresh:()=>Promise<SessionState>;signOut:()=>Promise<string|undefined>;expire:()=>void};
const Context=createContext<Session|null>(null);
const initial:SessionState={status:"idle",account:null};
export function SessionProvider({children}:{children:ReactNode}){
 const [state,setState]=useState(initial),generation=useRef(0),signingOut=useRef(false),flight=useRef<Promise<SessionState>|null>(null);
 const current=useRef(state);
 const actor=useRef<string|null>(null);
 const transition=useRef(Promise.resolve());
 const publish=(next:SessionState)=>{current.current=next;setState(next);};
 const reconcile=useCallback((next:string|null)=>{
   const previous=actor.current;actor.current=next;
   const job=transition.current.catch(()=>{}).then(()=>reconcileSessionActor(apiClient,previous,next));
   transition.current=job;
   return job;
 },[]);
 const refresh=useCallback(async()=>{
   if(signingOut.current)return current.current;
   if(flight.current)return flight.current;
   const version=++generation.current;
   // Keep the same confirmed actor mounted during focus revalidation. A denial
   // or unavailable session still removes all protected data immediately.
   if(current.current.status!=="active")publish({status:"checking",account:null});
   const request=(async()=>{
     let next:SessionState;
     try{const who=await getCurrentUser(apiClient);
       next=who&&typeof who.id==="string"&&who.status==="active"?{status:"active",account:who}:
        who?.status==="disabled"?{status:"disabled",account:null}:{status:"unavailable",account:null};
     }catch(e){next={status:e instanceof ApiError&&e.status===401?"anonymous":e instanceof ApiError&&e.status===403?"disabled":"unavailable",account:null};}
     if(version===generation.current&&!signingOut.current){
       if(current.current.account&&current.current.account.id!==next.account?.id)publish({status:"checking",account:null});
       try{await reconcile(next.account?.id??null);}catch{next={status:"unavailable",account:null};}
       if(version===generation.current&&!signingOut.current)publish(next);
     }
     return version===generation.current?next:current.current;
   })();
   flight.current=request;
   try{return await request;}finally{if(flight.current===request)flight.current=null;}
 },[reconcile]);
 const signOut=useCallback(async()=>{
   if(signingOut.current)return;
   const identityLogout=current.current.account?.identity_management?.logout_url;
   signingOut.current=true;generation.current++;flight.current=null;
   try{await loadCsrfToken(apiClient);await logout(apiClient);publish({status:"anonymous",account:null});await reconcile(null);return identityLogout;}
   catch(e){publish({status:"unavailable",account:null});apiClient.setCsrfToken(undefined);await reconcile(null).catch(()=>{});throw e;}
   finally{signingOut.current=false;}
 },[reconcile]);
 const expire=useCallback(()=>{
  generation.current++;flight.current=null;apiClient.setCsrfToken(undefined);
  publish({status:"anonymous",account:null});void reconcile(null).catch(()=>{});
 },[reconcile]);
 useEffect(()=>{
   const check=()=>{if(current.current.status==="active")void refresh();};
   window.addEventListener("focus",check);window.addEventListener("online",check);
   return()=>{window.removeEventListener("focus",check);window.removeEventListener("online",check);};
 },[refresh]);
 return <Context.Provider value={{state,refresh,signOut,expire}}>{children}</Context.Provider>;
}
export function useSession(){const context=useContext(Context);if(!context)throw Error("Missing SessionProvider");return context;}
