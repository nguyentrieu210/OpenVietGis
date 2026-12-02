import React,{useEffect,useRef,useState} from "react";
import {getCurrentUser,listIdentityProviders,signInMode,type CurrentUser,type IdentityProviderSummary} from "@openvietgis/client-sdk";
import {apiClient} from "./workbenches/app/api";
import {Brand} from "./Brand";
import {desktopAppCallback,grantNativeConsent,nativeConsentProfiles,parseNativeConsent,type NativeConsent,type NativeConsentTarget} from "./native-consent";

function NativeConsentPage({target}:{target:NativeConsentTarget}){
 const profile=nativeConsentProfiles[target];
 const [request]=useState<NativeConsent|null>(()=>{try{return parseNativeConsent(target,location.search)}catch{return null}});
 const [user,setUser]=useState<CurrentUser|null>(null),[providers,setProviders]=useState<IdentityProviderSummary[]>([]);
 const [loading,setLoading]=useState(true),[busy,setBusy]=useState(false),[error,setError]=useState("");
 const [callback,setCallback]=useState("");
 const issued=useRef(false),alive=useRef(true);
 useEffect(()=>{
  alive.current=true;
  if(!request||!window.isSecureContext||location.protocol!=="https:"||window.top!==window.self){setLoading(false);return}
  let active=true;
  Promise.all([getCurrentUser(apiClient).catch(()=>null),listIdentityProviders(apiClient)]).then(([who,rows])=>{
   if(active){setUser(who);setProviders(rows)}
  }).catch(()=>{if(active)setError("Không xác minh được dịch vụ đăng nhập.")}).finally(()=>{if(active)setLoading(false)});
  return()=>{active=false;alive.current=false};
 },[request]);
 useEffect(()=>{if(!callback)return;const timeout=window.setTimeout(()=>{setCallback("");setError("Mã cấp quyền đã hết hạn. Hãy bắt đầu lại từ ứng dụng.")},240000);return()=>window.clearTimeout(timeout)},[callback]);
 async function grant(){
  if(!request||!user||user.status!=="active"||issued.current||busy||!window.isSecureContext||window.top!==window.self)return;
  issued.current=true;setBusy(true);setError("");
  try{
   const next=await grantNativeConsent(target,location.origin,request);
   if(alive.current)setCallback(target==="desktop"?desktopAppCallback(next,location.origin):next);
  }catch{if(alive.current)setError("Không cấp được quyền "+profile.name+". Hãy bắt đầu lại từ ứng dụng; không tự thử lại yêu cầu cấp mã.")}
  finally{if(alive.current)setBusy(false)}
 }
 const valid=!!request&&window.isSecureContext&&location.protocol==="https:"&&window.top===window.self;
 // This page signs in by redirect, so a first-party ("native") provider cannot be used here.
 const redirects=providers.filter(p=>signInMode(p)!=="native"),signInWith=redirects.find(p=>p.id==="rauthy")??redirects[0];
 return <main className="auth-complete" style={{maxWidth:540,margin:"48px auto",padding:24}}>
  <Brand/><h1>Cấp quyền OpenVietGIS {profile.name}</h1>
  {!valid?<p>Yêu cầu không hợp lệ. Mở lại từ ứng dụng {profile.name}.</p>:loading?<p role="status">Đang kiểm tra phiên…</p>:<>
   <p>Chỉ tiếp tục nếu chính bạn vừa bắt đầu đăng nhập trên ứng dụng. Không chia sẻ mã cấp quyền hoặc chuyển tiếp liên kết.</p>
   {!user&&signInWith&&<a href={"/api/v1/auth/login/"+encodeURIComponent(signInWith.id)+"?return_to="+encodeURIComponent(location.pathname+location.search)+"&prompt=login"}>Đăng nhập tài khoản OpenVietGIS</a>}
   {user&&<><p>Tài khoản: {user.id}</p><p>Thiết bị: {request.device}</p><p>Ứng dụng sẽ nhận một mã dùng một lần, gắn với PKCE của yêu cầu. Quyền tổ chức và dự án vẫn do máy chủ kiểm tra.</p>
    <button disabled={busy||issued.current||user.status!=="active"} onClick={()=>void grant()}>Đồng ý cấp quyền</button></>}
   {callback&&<p><a href={callback} rel="noreferrer" referrerPolicy="no-referrer">Quay về ứng dụng {profile.name}</a></p>}
   {!callback&&<p><a href="/">Hủy và về trang chủ</a></p>}
   {error&&<p role="alert">{error}</p>}
  </>}
 </main>
}
function NativeCallbackPage({target}:{target:NativeConsentTarget}){
 useEffect(()=>{history.replaceState(null,"",location.pathname)},[]);
 return <main className="auth-complete"><Brand/><p>Ứng dụng {nativeConsentProfiles[target].name} chưa nhận được liên kết xác thực. Quay lại ứng dụng và bắt đầu lại; không sao chép mã xác thực.</p></main>
}
export function MobileConsentPage(){return <NativeConsentPage target="mobile"/>}
export function MobileCallbackPage(){return <NativeCallbackPage target="mobile"/>}
export function DesktopConsentPage(){return <NativeConsentPage target="desktop"/>}
export function DesktopCallbackPage(){return <NativeCallbackPage target="desktop"/>}
