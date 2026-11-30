export type MobileConsent = {challenge:string;state:string;device:string};
const token=(v:string)=>/^[A-Za-z0-9_-]{43}$/.test(v);
const uuid=(v:string)=>/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/.test(v)&&v!=="00000000-0000-0000-0000-000000000000";
export function parseMobileConsent(search:string):MobileConsent{
 const p=new URLSearchParams(search);
 const keys=["client_id","code_challenge","code_challenge_method","state","device_id"];
 if(Array.from(p.keys()).length!==keys.length||keys.some(k=>p.getAll(k).length!==1)||p.get("client_id")!=="openvietgis-mobile"||p.get("code_challenge_method")!=="S256")throw Error("INVALID_MOBILE_REQUEST");
 const challenge=p.get("code_challenge")!,state=p.get("state")!,device=p.get("device_id")!;
 if(!token(challenge)||!token(state)||!uuid(device))throw Error("INVALID_MOBILE_REQUEST");
 return {challenge,state,device};
}
export function mobileCallback(origin:string,request:MobileConsent,grant:unknown):string{
 const url=new URL(origin);
 if(url.protocol!=="https:"||url.origin!==origin||url.port!==""||url.username||url.password)throw Error("INVALID_ISSUER");
 if(!grant||typeof grant!=="object")throw Error("INVALID_GRANT");
 const g=grant as Record<string,unknown>;
 if(g.iss!==origin||typeof g.code!=="string"||!g.code||g.code.length>4096||g.expires_in!==300)throw Error("INVALID_GRANT");
 // Fragment avoids sending the single-use code in HTTP request paths or referrers.
 return origin+"/mobile/callback#"+new URLSearchParams({code:g.code,state:request.state,iss:origin});
}
