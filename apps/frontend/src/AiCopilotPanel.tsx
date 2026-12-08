import {useEffect,useRef,useState,type RefObject} from "react";
import {createPortal} from "react-dom";
import {requestAi} from "@openvietgis/client-sdk";
import {executeCadCopilot} from "./ai-copilot/cad-actions";
import {mountAiCopilot} from "./ai-copilot/first-party.js";
import "./ai-copilot/first-party.css";
import type {PartnerMapBridge} from "./plugins/partner-map-bridge";

/**
 * The core is not coupled to the AI relay process. A deployment that has
 * not published valid same-origin OAuth resource metadata remains hidden.
 * Project eligibility is enforced by the caller and revalidated by the relay.
 */
export function AiCopilotPanel({org,pid,bridge,mode,docked=false,onDismiss}:{org:string;pid:string;bridge:RefObject<PartnerMapBridge|null>;mode:"gis"|"cad"|"3d";docked?:boolean;onDismiss?:()=>void}) {
 const host=useRef<HTMLSpanElement>(null),modeRef=useRef(mode),modeEpoch=useRef(0);if(modeRef.current!==mode){modeRef.current=mode;modeEpoch.current++}
 const dismissRef=useRef(onDismiss);dismissRef.current=onDismiss;
 const [available,setAvailable]=useState(false),[checked,setChecked]=useState(false);
 const [mobile,setMobile]=useState(()=>window.matchMedia("(max-width:900px)").matches);
 useEffect(()=>{const query=window.matchMedia("(max-width:900px)");const onChange=()=>setMobile(query.matches);query.addEventListener("change",onChange);return()=>query.removeEventListener("change",onChange);},[]);
 useEffect(()=>{
   setAvailable(false);setChecked(false);
   const controller=new AbortController();
   let unmount:(()=>void)|undefined;
   void (async()=>{
     try {
       // A dock mount can be immediately disposed or replayed before it is visible.
       await Promise.resolve();
       if(controller.signal.aborted)return;
       const origin=window.location.origin;
       const response=await fetch("/.well-known/oauth-protected-resource/mcp",{
         credentials:"omit",cache:"no-store",redirect:"error",signal:controller.signal,
         headers:{Accept:"application/json"}
       });
       if(!response.ok||!response.headers.get("content-type")?.includes("application/json"))return;
       const metadata=await response.json();
       if(metadata.resource!==origin+"/mcp"||!Array.isArray(metadata.authorization_servers)||
          !metadata.authorization_servers.some((s:unknown)=>typeof s==="string"&&s.startsWith("https://")&&s.endsWith("/auth/v1/")))return;
       if(controller.signal.aborted||!host.current)return;
       unmount=mountAiCopilot(host.current,{organizationId:org,projectId:pid,getBridge:()=>bridge.current,getMode:()=>modeRef.current,getContextEpoch:()=>modeEpoch.current,requestAgent:requestAi,docked,onDismiss:()=>dismissRef.current?.(),runCad:(method,args)=>executeCadCopilot(org,pid,method,args)});
       setAvailable(true);
     }catch{/* Copilot remains unavailable until the approved service is ready. */}
     finally{if(!controller.signal.aborted)setChecked(true)}
   })();
   return()=>{controller.abort();unmount?.()};
 },[org,pid,bridge,docked,docked?false:mobile]);
 const element=<span ref={host} className="ai-copilot-host"/>;
 if(docked)return <div className="ovg-ai-dock-host">{element}{!available&&<div className="ovg-ai-unavailable" role="status" aria-busy={!checked}><p>{checked?"AI chưa sẵn sàng hoặc dịch vụ MCP chưa được xác minh.":"Đang kiểm tra dịch vụ AI…"}</p><button type="button" onClick={onDismiss}>Đóng AI Copilot</button></div>}</div>;
 return mobile?createPortal(element,document.body):element;
}
