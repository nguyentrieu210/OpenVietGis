import {entryRoute,desktopEntry} from "../../web-next/src/entry-route";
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
 const canonical=entryRoute(path,search);
 if(desktopEntry(new URL(href)))return "native";
 if(["mobileConsent","mobileCallback","desktopConsent","desktopCallback","qgis","offline","developer"].includes(canonical))return "native";
 if(canonical==="marketplace")return "marketplace";
 if(canonical==="auth"||path==="/auth/callback")return "callback";
 return "router";
}
export function loginPath(destination:string="/app",mode:AuthMode="login"){return "/"+mode+"?return_to="+encodeURIComponent(safeReturnPath(destination));}
export function loginEndpoint(provider:string,destination:string){
 const callback="/auth/callback?return_to="+encodeURIComponent(safeReturnPath(destination))+"&auth_complete=1";
 return "/api/v1/auth/login/"+encodeURIComponent(provider)+"?"+new URLSearchParams({return_to:callback,prompt:"login"});
}
export const publicRoutes=["/",...publicPaths] as const;
// Transitional public-site deployment: keep the qualified legacy workbench and
// native entrypoints authoritative until SPEC 084 reaches feature parity.
export const publicCutover=import.meta.env.VITE_OVG_PUBLIC_CUTOVER==="1";
export const topLevelAuth=import.meta.env.VITE_OVG_AUTH_TOP_LEVEL==="1";
