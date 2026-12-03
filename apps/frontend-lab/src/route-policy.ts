import {publicPaths} from "../../web-next/src/public-site/public-paths.ts";
export const authPaths=["/login","/register","/forgot-password"] as const;
export type AuthMode="login"|"register"|"forgot-password";
export const isAuthPath=(p:string)=>authPaths.some(x=>x===p);
export const isProtectedPath=(p:string)=>p==="/app"||p.startsWith("/app/");
export function legacyDevPath(path:string,search:string,hash:string){
 const target=path.slice("/devui".length)||"/";
 if(!target.startsWith("/")||target.startsWith("//")||/[\\\u0000-\u001f]/.test(target))return "/";
 return target+search+hash;
}
export function safeReturnPath(value:string|null|undefined):string {
 if(!value||!value.startsWith("/")||value.startsWith("//")||/[\\\u0000-\u0020\u007f]/.test(value)||/%(?:2f|5c|0[0-9a-f]|1[0-9a-f]|7f)/i.test(value))return "/app";
 try{const u=new URL(value,"http://local.invalid");if(u.origin!=="http://local.invalid"||!isProtectedPath(u.pathname))return "/app";
  u.searchParams.delete("auth_complete");u.searchParams.delete("auth_popup");u.searchParams.delete("auth_cancelled");return u.pathname+u.search+u.hash;
 }catch{return "/app";}
}
export function loginPath(destination:string="/app",mode:AuthMode="login"){return "/"+mode+"?return_to="+encodeURIComponent(safeReturnPath(destination));}
export const authPopupKey="ovg:auth-popup";
const validPopupId=(value:string|null):value is string=>!!value&&/^[a-f0-9-]{36}$/.test(value);
export const authPopupChannel=(id:string)=>"ovg-auth:"+id;
export function loginEndpoint(destination:string,popupId?:string){
 const callback=new URLSearchParams({return_to:safeReturnPath(destination),auth_complete:"1"});
 if(popupId&&validPopupId(popupId))callback.set("auth_popup",popupId);
 const query=new URLSearchParams({return_to:"/auth/callback?"+callback});
 query.set("prompt","login");
 return "/api/v1/auth/login/rauthy?"+query;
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
export function publicCanonical(origin:string,path:string,production:boolean,publicPage:boolean){
 if(!production||!publicPage||origin!=="https://openvietgis.cloud"||!publicRoutes.some(p=>p===path))return null;
 return new URL(path,origin).href;
}
