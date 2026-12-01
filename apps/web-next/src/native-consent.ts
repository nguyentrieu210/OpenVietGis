export type NativeConsentTarget = "mobile" | "desktop";
export type NativeConsent<T extends NativeConsentTarget = NativeConsentTarget> = {
 target:T;challenge:string;state:string;device:string;
};

// The browser never accepts a client, endpoint or callback supplied by a URL.
export const nativeConsentProfiles = {
 mobile:{name:"Mobile",client:"openvietgis-mobile",callback:"/mobile/callback",grant:"/api/v1/mobile/auth/grant"},
 desktop:{name:"Desktop",client:"openvietgis-desktop",callback:"/desktop/callback",grant:"/api/v1/desktop/auth/grant"},
} as const;
const token=(value:string)=>/^[A-Za-z0-9_-]{43}$/.test(value);
const uuid=(value:string)=>/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/.test(value)&&value!=="00000000-0000-0000-0000-000000000000";
const keys=["client_id","code_challenge","code_challenge_method","state","device_id"];
function checkedOrigin(origin:string):string{
 const url=new URL(origin);
 if(url.protocol!=="https:"||url.origin!==origin||url.port!==""||url.username||url.password)throw Error("INVALID_ISSUER");
 return origin;
}
function checkRequest(target:NativeConsentTarget,request:NativeConsent):void{
 if(request.target!==target||!token(request.challenge)||!token(request.state)||!uuid(request.device))throw Error("INVALID_NATIVE_REQUEST");
}
export function parseNativeConsent<T extends NativeConsentTarget>(target:T,search:string):NativeConsent<T>{
 const profile=nativeConsentProfiles[target],params=new URLSearchParams(search);
 if(Array.from(params.keys()).length!==keys.length||keys.some(key=>params.getAll(key).length!==1)||
   params.get("client_id")!==profile.client||params.get("code_challenge_method")!=="S256")throw Error("INVALID_NATIVE_REQUEST");
 const request={target,challenge:params.get("code_challenge")!,state:params.get("state")!,device:params.get("device_id")!};
 checkRequest(target,request);
 return request;
}
export function nativeCallback(target:NativeConsentTarget,origin:string,request:NativeConsent,grant:unknown):string{
 checkedOrigin(origin);checkRequest(target,request);
 if(!grant||typeof grant!=="object")throw Error("INVALID_GRANT");
 const value=grant as Record<string,unknown>;
 if(value.iss!==origin||typeof value.code!=="string"||!value.code||value.code.length>4096||
   /\p{Cc}/u.test(value.code)||value.expires_in!==300)throw Error("INVALID_GRANT");
 // Fragment keeps the one-use code out of HTTP request paths and referrers.
 return origin+nativeConsentProfiles[target].callback+"#"+new URLSearchParams({code:value.code,state:request.state,iss:origin});
}
// Only the explicit Desktop profile leaves the browser through the Windows
// custom URI handler. The API redirect_uri remains the reviewed HTTPS
// /desktop/callback. A one-use code is transported in the URI fragment and is
// rechecked by the native pending PKCE/issuer gate after OS delivery.
export function desktopAppCallback(callback:string,origin:string):string{
 checkedOrigin(origin);
 const url=new URL(callback);
 if(url.origin!==origin||url.pathname!=="/desktop/callback"||url.search||!url.hash||url.username||url.password)throw Error("INVALID_DESKTOP_CALLBACK");
 const params=new URLSearchParams(url.hash.slice(1));
 const keys=["code","state","iss"];
 if([...params.keys()].length!==keys.length||keys.some(key=>params.getAll(key).length!==1)||
   !/^ovg_mc_[A-Za-z0-9_-]{43}$/.test(params.get("code")!)||
   !token(params.get("state")!)||params.get("iss")!==origin)throw Error("INVALID_DESKTOP_CALLBACK");
 return "openvietgis-desktop://auth/callback#"+new URLSearchParams({
  code:params.get("code")!,state:params.get("state")!,iss:origin
 });
}

export async function grantNativeConsent(target:NativeConsentTarget,origin:string,request:NativeConsent,fetcher:typeof fetch=fetch):Promise<string>{
 checkedOrigin(origin);checkRequest(target,request);
 const profile=nativeConsentProfiles[target];
 const csrfResponse=await fetcher("/api/v1/auth/csrf",{
  credentials:"same-origin",redirect:"error",cache:"no-store",headers:{accept:"application/json"},
 });
 if(!csrfResponse.ok)throw Error("CSRF");
 const csrf=await csrfResponse.json();
 if(typeof csrf?.token!=="string"||!csrf.token)throw Error("CSRF");
 const response=await fetcher(profile.grant,{
  method:"POST",credentials:"same-origin",redirect:"error",cache:"no-store",
  headers:{"content-type":"application/json",accept:"application/json","x-openvietgis-csrf":csrf.token},
  body:JSON.stringify({client_id:profile.client,redirect_uri:origin+profile.callback,
   code_challenge:request.challenge,code_challenge_method:"S256",device_id:request.device,consent:true}),
 });
 if(!response.ok)throw Error("GRANT");
 return nativeCallback(target,origin,request,await response.json());
}
