import {desktopEntry} from "../../web-next/src/entry-route";
import {publicPaths} from "../../web-next/src/public-site/release";
export const authPaths=["/login","/register","/forgot-password"] as const;
export type AuthMode="login"|"register"|"forgot-password";
export const isAuthPath=(p:string)=>authPaths.some(x=>x===p);
export const isProtectedPath=(p:string)=>p==="/app"||p.startsWith("/app/");
export function safeReturnPath(value:string|null|undefined):string {
 if(!value||!value.startsWith("/")||value.startsWith("//")||/[\\\u0000-\u0020\u007f]/.test(value)||/%(?:2f|5c|0[0-9a-f]|1[0-9a-f]|7f)/i.test(value))return "/app";
 try{const u=new URL(value,"http://local.invalid");if(u.origin!=="http://local.invalid"||!isProtectedPath(u.pathname))return "/app";
  u.searchParams.delete("auth_complete");return u.pathname+u.search+u.hash;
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
export function loginEndpoint(provider:string,destination:string){
 const callback=new URLSearchParams({return_to:safeReturnPath(destination),auth_complete:"1"});
 const query=new URLSearchParams({return_to:"/auth/callback?"+callback});
 // Google does not accept prompt=login; the canonical provider owns its login ceremony.
 if(provider!=="google")query.set("prompt","login");
 return "/api/v1/auth/login/"+encodeURIComponent(provider)+"?"+query;
}
export const publicRoutes=["/",...publicPaths] as const;
// The VPS DEV host mounts the real feature components inside the new Router.
export const unifiedDev=import.meta.env.VITE_OVG_VPS_DEV==="1";
