import {describe,expect,it,vi} from "vitest";
import {desktopAppCallback,grantNativeConsent,nativeCallback,parseNativeConsent,type NativeConsentTarget} from "./native-consent";

const origin="https://gis.example.invalid";
const device="12345678-1234-1234-1234-123456789abc";
const challenge="a".repeat(43),state="b".repeat(43);
const query=(target:NativeConsentTarget)=>new URLSearchParams({
 client_id:"openvietgis-"+target,code_challenge:challenge,code_challenge_method:"S256",state,device_id:device,
});
const grant={code:"one-use-grant",iss:origin,expires_in:300};

describe.each(["mobile","desktop"] as const)("%s fixed native consent profile",target=>{
 it("binds the request and fragment callback to its fixed client",()=>{
  const request=parseNativeConsent(target,query(target).toString());
  expect(request).toEqual({target,challenge,state,device});
  const callback=new URL(nativeCallback(target,origin,request,grant));
  expect(callback.origin).toBe(origin);
  expect(callback.pathname).toBe("/"+target+"/callback");
  expect(callback.search).toBe("");
  expect(Object.fromEntries(new URLSearchParams(callback.hash.slice(1)))).toEqual({code:grant.code,state,iss:origin});
 });
 it.each([
  ["redirect_uri","https://evil.invalid/callback"],["response_type","code"],["nonce","unregistered"],
  ["scope","admin"],["code_challenge_method","plain"],["client_id","arbitrary-client"],
  ["code_challenge","a".repeat(42)],["code_challenge","a".repeat(44)],["code_challenge","+".repeat(43)],
  ["state","a".repeat(64)],["state","a".repeat(42)],["state","/".repeat(43)],["state",""],
  ["device_id","00000000-0000-0000-0000-000000000000"],
  ["device_id",device.toUpperCase()],["device_id",device.replaceAll("-","")],
 ])("rejects an invalid or unregistered %s value", (key,value)=>{
  const params=query(target);params.set(key,value);
  expect(()=>parseNativeConsent(target,params.toString())).toThrow();
 });
 it.each(["client_id","code_challenge","code_challenge_method","state","device_id"])("rejects missing or duplicated %s",key=>{
  const missing=query(target);missing.delete(key);
  expect(()=>parseNativeConsent(target,missing.toString())).toThrow();
  const duplicate=query(target);duplicate.append(key,duplicate.get(key)!);
  expect(()=>parseNativeConsent(target,duplicate.toString())).toThrow();
 });
 it("rejects the other registered client rather than changing the profile",()=>{
  expect(()=>parseNativeConsent(target,query(target==="mobile"?"desktop":"mobile").toString())).toThrow();
 });
 it.each([
  "http://gis.example.invalid","https://gis.example.invalid:8443",
  "https://gis.example.invalid:443","https://gis.example.invalid/",
  "https://gis.example.invalid/path","https://user@gis.example.invalid",
  "https://gis.example.invalid?next=other","https://gis.example.invalid#other",
 ])("rejects noncanonical server origin %s",badOrigin=>{
  expect(()=>nativeCallback(target,badOrigin,parseNativeConsent(target,query(target).toString()),grant)).toThrow();
 });
 it.each([
  {iss:"https://other.invalid"},{code:""},{code:null},{code:"a".repeat(4097)},{code:"unsafe\ncode"},
  {expires_in:301},{expires_in:"300"},
 ])("rejects a grant with invalid issuer, code or expiry",patch=>{
  expect(()=>nativeCallback(target,origin,parseNativeConsent(target,query(target).toString()),{...grant,...patch})).toThrow();
 });
 it("obtains CSRF then submits the exact consent body without native tokens",async()=>{
  const fetcher=vi.fn<typeof fetch>()
   .mockResolvedValueOnce(Response.json({token:"fixture-csrf"}))
   .mockResolvedValueOnce(Response.json(grant,{status:201}));
  const callback=await grantNativeConsent(target,origin,parseNativeConsent(target,query(target).toString()),fetcher);
  expect(fetcher).toHaveBeenCalledTimes(2);
  expect(fetcher.mock.calls[0]).toEqual(["/api/v1/auth/csrf",{
   credentials:"same-origin",redirect:"error",cache:"no-store",headers:{accept:"application/json"},
  }]);
  const [path,init]=fetcher.mock.calls[1]!;
  expect(path).toBe("/api/v1/"+target+"/auth/grant");
  expect(init).toEqual({
   method:"POST",credentials:"same-origin",redirect:"error",cache:"no-store",
   headers:{"content-type":"application/json",accept:"application/json","x-openvietgis-csrf":"fixture-csrf"},
   body:JSON.stringify({client_id:"openvietgis-"+target,redirect_uri:origin+"/"+target+"/callback",
    code_challenge:challenge,code_challenge_method:"S256",device_id:device,consent:true}),
  });
  expect(new URL(callback).hash).toContain("code=one-use-grant");
  expect(callback).not.toContain("fixture-csrf");
 });
 it.each([401,403])("does not request a grant when CSRF fails with %s",async status=>{
  const fetcher=vi.fn<typeof fetch>().mockResolvedValueOnce(new Response(null,{status}));
  await expect(grantNativeConsent(target,origin,parseNativeConsent(target,query(target).toString()),fetcher)).rejects.toThrow("CSRF");
  expect(fetcher).toHaveBeenCalledTimes(1);
 });
 it.each([{},null,{token:""},{token:123}])("does not grant with a malformed CSRF response",async csrf=>{
  const fetcher=vi.fn<typeof fetch>().mockResolvedValueOnce(Response.json(csrf));
  await expect(grantNativeConsent(target,origin,parseNativeConsent(target,query(target).toString()),fetcher)).rejects.toThrow("CSRF");
  expect(fetcher).toHaveBeenCalledTimes(1);
 });
 it("does not retry a rejected grant",async()=>{
  const fetcher=vi.fn<typeof fetch>().mockResolvedValueOnce(Response.json({token:"fixture-csrf"}))
   .mockResolvedValueOnce(new Response(null,{status:403}));
  await expect(grantNativeConsent(target,origin,parseNativeConsent(target,query(target).toString()),fetcher)).rejects.toThrow("GRANT");
  expect(fetcher).toHaveBeenCalledTimes(2);
 });
 it("does not retry an uncertain grant or expose a foreign issuer callback",async()=>{
  const request=parseNativeConsent(target,query(target).toString());
  const lost=vi.fn<typeof fetch>().mockResolvedValueOnce(Response.json({token:"fixture-csrf"}))
   .mockRejectedValueOnce(new TypeError("Connection lost"));
  await expect(grantNativeConsent(target,origin,request,lost)).rejects.toThrow();
  expect(lost).toHaveBeenCalledTimes(2);
  const foreign=vi.fn<typeof fetch>().mockResolvedValueOnce(Response.json({token:"fixture-csrf"}))
   .mockResolvedValueOnce(Response.json({...grant,iss:"https://other.invalid"}));
  await expect(grantNativeConsent(target,origin,request,foreign)).rejects.toThrow("INVALID_GRANT");
  expect(foreign).toHaveBeenCalledTimes(2);
 });
 it("rejects mixed-profile requests before any network call",async()=>{
  const other=target==="mobile"?"desktop":"mobile";
  const request=parseNativeConsent(other,query(other).toString()),fetcher=vi.fn<typeof fetch>();
  expect(()=>nativeCallback(target,origin,request,grant)).toThrow("INVALID_NATIVE_REQUEST");
  await expect(grantNativeConsent(target,origin,request,fetcher)).rejects.toThrow("INVALID_NATIVE_REQUEST");
  expect(fetcher).not.toHaveBeenCalled();
 });
});


describe("Desktop native OS return link",()=>{
 const code="ovg_mc_"+"a".repeat(43);
 const callback=origin+"/desktop/callback#"+new URLSearchParams({code,state,iss:origin});
 it("preserves only the exact grant/state/issuer in the desktop custom scheme",()=>{
  const next=desktopAppCallback(callback,origin);
  const url=new URL(next);
  expect(url.protocol).toBe("openvietgis-desktop:");
  expect(url.host).toBe("auth");
  expect(url.pathname).toBe("/callback");
  expect(url.search).toBe("");
  expect(Object.fromEntries(new URLSearchParams(url.hash.slice(1)))).toEqual({code,state,iss:origin});
 });
 it.each([
  callback.replace("/desktop/callback","/mobile/callback"),
  callback.replace("ovg_mc_","ovg_ma_"),
  callback.replace("state=","state=bad"),
  callback.replace("gis.example.invalid","other.example.invalid"),
  callback.replace("#","?"),
  callback+"&code=ovg_mc_"+"a".repeat(43),
  callback+"&next=https%3A%2F%2Fevil.invalid",
  origin+"/desktop/callback#",
 ])("rejects malformed or non-Desktop callback %s",bad=>{
  expect(()=>desktopAppCallback(bad,origin)).toThrow("INVALID_DESKTOP_CALLBACK");
 });
});
