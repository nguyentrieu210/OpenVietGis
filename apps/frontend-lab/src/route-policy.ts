import {desktopEntry} from "../../web-next/src/entry-route";
import {publicPaths} from "../../web-next/src/public-site/release";
export const authPaths=["/login","/register","/forgot-password"] as const;
export type AuthMode="login"|"register"|"forgot-password";
export const isAuthPath=(p:string)=>authPaths.some(x=>x===p);
export const isProtectedPath=(p:string)=>p==="/app"||p.startsWith("/app/");
export function safeReturnPath(value:string|null|undefined):string {
 if(!value||!value.startsWith("/")||value.startsWith("//")||/[\\\u0000-\u0020\u007f]/.test(value)||/%(?:2f|5c|0[0-9a-f]|1[0-9a-f]|7f)/i.test(value))return "/app";
 try{const u=new URL(value,"http://local.invalid");if(u.origin!=="http://local.invalid"||!isProtectedPath(u.pathname))return "/app";
  u.searchParams.delete("auth_complete");u.searchParams.delete("password_result");return u.pathname+u.search+u.hash;
 }catch{return "/app";}
}
export function classifyEntry(path:string,search:string,href:string){
 const query=new URLSearchParams(search);
 if(desktopEntry(new URL(href)))return "native";
 if(path==="/mobile/authorize")return unifiedDev?"mobileConsent":"native";
 if(path==="/mobile/callback")return unifiedDev?"mobileCallback":"native";
 if(path==="/desktop/authorize")return unifiedDev?"desktopConsent":"native";
 if(path==="/desktop/callback")return unifiedDev?"desktopCallback":"native";
 if(/^\/offline-field\/[^/]+\/[^/]+\/?$/.test(path))return unifiedDev?"offline":"native";
 if(query.get("qgis_connect")==="1")return unifiedDev?"qgis":"native";
 if(path==="/auth/callback"||query.get("auth_complete")==="1")return "callback";
 if(query.get("marketplace")==="1")return "marketplace";
 if(query.get("developer")==="1")return unifiedDev?"developer":"native";
 return "router";
}
export function loginPath(destination:string="/app",mode:AuthMode="login"){return "/"+mode+"?return_to="+encodeURIComponent(safeReturnPath(destination));}
export const authPopupKey="ovg:auth-popup";
const validPopupId=(value:string|null):value is string=>!!value&&/^[a-f0-9-]{36}$/.test(value);
export const authPopupChannel=(id:string)=>"ovg-auth:"+id;
export function loginEndpoint(provider:string,destination:string,popupId?:string,remember?:boolean){
 const callback=new URLSearchParams({return_to:safeReturnPath(destination),auth_complete:"1"});
 if(popupId&&validPopupId(popupId))callback.set("auth_popup",popupId);
 const query=new URLSearchParams({return_to:"/auth/callback?"+callback});
 if(remember!==undefined)query.set("remember_me",String(remember));
 // Google does not accept prompt=login. Let the real provider handle account
 // selection; continue using the existing explicit-login contract for Kanidm.
 if(provider!=="google")query.set("prompt","login");
 return "/api/v1/auth/login/"+encodeURIComponent(provider)+"?"+query;
}
// Only a browsing context explicitly opened for authentication may signal its
// parent flow. No credentials, tokens, or identity claims travel on this channel.
export function finishAuthPopup(result:"complete"|"cancelled",callbackId?:string|null):boolean{
 try{
  const id=sessionStorage.getItem(authPopupKey);
  if(!validPopupId(id)||(result==="complete"&&callbackId!==id))return false;
  sessionStorage.removeItem(authPopupKey);
  if(typeof BroadcastChannel!=="undefined"){
   const channel=new BroadcastChannel(authPopupChannel(id));
   channel.postMessage({type:result});channel.close();
  }
  window.close();
  return true;
 }catch{return false;}
}
export const publicRoutes=["/",...publicPaths] as const;
// The VPS DEV host mounts the real feature components inside the new Router.
export const unifiedDev=import.meta.env.VITE_OVG_VPS_DEV==="1";
export const topLevelAuth=import.meta.env.VITE_OVG_AUTH_TOP_LEVEL==="1";
