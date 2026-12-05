import {nativeCallback,parseNativeConsent,type NativeConsent} from "./native-consent";
export type MobileConsent = Omit<NativeConsent<"mobile">,"target">;
export function parseMobileConsent(search:string):MobileConsent{
 try{
  const {challenge,state,device}=parseNativeConsent("mobile",search);
  return {challenge,state,device};
 }catch{throw Error("INVALID_MOBILE_REQUEST")}
}
export function mobileCallback(origin:string,request:MobileConsent,grant:unknown):string{
 return nativeCallback("mobile",origin,{...request,target:"mobile"},grant);
}
