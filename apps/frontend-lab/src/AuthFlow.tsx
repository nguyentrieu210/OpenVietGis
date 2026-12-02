import {useEffect,useRef,useState} from "react";
import {Alert,Button,Divider,Modal,Spin,Space} from "@openvietgis/ui-react/arco";
import {IconSafe,IconArrowRight,IconLaunch} from "@openvietgis/ui-react/arco-icons";
import {useLocation,useNavigate} from "react-router-dom";
import {listIdentityProviders,type IdentityProviderSummary} from "@openvietgis/client-sdk";
import {apiClient} from "./api";
import {Brand} from "./Brand";
import {KanidmLoginForm} from "./KanidmLoginForm";
import {authPopupChannel,authPopupKey,finishAuthPopup,isProtectedPath,loginEndpoint,loginPath,safeReturnPath,topLevelAuth,unifiedDev,type AuthMode} from "./route-policy";
import {useSession} from "./session";

type Props={mode:AuthMode;lang:"vi"|"en";onClose:()=>void};
export function AuthDialog({mode,lang,onClose}:Props){
 const t=(vi:string,en:string)=>lang==="vi"?vi:en;
 const navigate=useNavigate(),location=useLocation(),{refresh}=useSession();
 const destination=safeReturnPath(new URLSearchParams(location.search).get("return_to"));
 const [providers,setProviders]=useState<IdentityProviderSummary[]>([]),[provider,setProvider]=useState(""),[status,setStatus]=useState<"loading"|"ready"|"error">("loading"),[revision,retry]=useState(0),[notice,setNotice]=useState(""),[height,setHeight]=useState(456);
 const frame=useRef<HTMLIFrameElement>(null),requested=useRef(false),pending=useRef(false);
 const popup=useRef<Window|null>(null);
 const [flow,setFlow]=useState<{id:string;provider:string}|null>(null);
 const [fallback,setFallback]=useState("");
 const [localActive,setLocalActive]=useState(false);
 const [remember,setRemember]=useState(false);
 const google=providers.find(p=>p.id==="google");
 const kanidm=providers.find(p=>p.id==="kanidm");
 // DEV uses its local Kanidm form. Configured external providers open on request.
 // Other self-hosted deployments retain their explicitly configured legacy providers.
 const mayLaunch=(id:string)=>id!=="kanidm"&&(!unifiedDev||id==="google"||id==="rauthy");
 const title=mode==="login"?t("Đăng nhập","Sign in"):mode==="register"?t("Đăng ký","Create account"):t("Quên mật khẩu","Reset password");
 useEffect(()=>{
  let active=true;setStatus("loading");setProvider("");setProviders([]);
  listIdentityProviders(apiClient).then(async items=>{
   if(!active)return;
   if(!Array.isArray(items)||!items.length){setStatus("error");return;}
   setProviders(items);
   const preferred=items.find(p=>p.id==="google")??items.find(p=>p.id==="keycloak")??items[0];
   if(mode==="login"&&window.top===window.self){
    const verified=await refresh();
    if(!active)return;
    if(verified.status==="active"){navigate(destination,{replace:true});return;}
   }

   // Show the chooser even when only one provider is available. External
   // identity navigation is always an explicit user action, not a mount effect.
   if(!unifiedDev&&preferred?.id==="keycloak"&&!topLevelAuth)setProvider(preferred.id);
   setStatus("ready");
  }).catch(()=>{if(active)setStatus("error");});
  return()=>{active=false;};
 },[revision,mode,destination,refresh,navigate]);
 useEffect(()=>{requested.current=false;setHeight(mode==="register"?620:456);},[mode,provider,revision]);
 useEffect(()=>{setNotice("");},[mode,destination,revision]);
 useEffect(()=>{
  let active=true;
  const receive=async(e:MessageEvent)=>{
   if(e.origin!==window.location.origin||e.source!==frame.current?.contentWindow||!active)return;
   if(e.data?.type==="ovg:auth-height"&&typeof e.data.height==="number"&&Number.isFinite(e.data.height))setHeight(Math.max(300,Math.min(1000,e.data.height)));
   if(e.data?.type==="ovg:social-start")setNotice(t("Đang chuyển đến nhà cung cấp xác thực.","Opening the identity provider."));
   if(e.data?.type==="ovg:auth-cancelled"){setNotice(t("Đã hủy đăng nhập. Hãy thử lại.","Sign-in cancelled. Please retry."));setProvider("");}
   if(e.data?.type==="ovg:auth-complete"&&!pending.current){
    pending.current=true;
    try{const result=await refresh();if(!active)return;if(result.status==="active"){navigate(destination,{replace:true});}else setNotice(t("Không xác nhận được phiên từ máy chủ.","Server session could not be confirmed."));}
    finally{pending.current=false;}
   }
  };
  window.addEventListener("message",receive);return()=>{active=false;window.removeEventListener("message",receive);};
 },[destination,refresh,navigate,lang]);
 const startPopup=(id:string)=>{
  if(flow||localActive||!mayLaunch(id)||!providers.some(p=>p.id===id))return;
  setNotice("");setFallback("");
  const destinationUrl=loginEndpoint(id,destination,undefined,kanidm?.remember_session?remember:undefined);
  const handle=window.open("about:blank","_blank","popup,width=500,height=720");
  if(!handle){
   setFallback(destinationUrl);
   setNotice(t("Trình duyệt đã chặn cửa sổ đăng nhập. Bạn có thể tiếp tục bằng trang xác thực riêng.","The sign-in window was blocked. Continue on the provider page."));
   return;
  }
  const flowId=crypto.randomUUID();
  try{
   handle.sessionStorage.setItem(authPopupKey,flowId);
   // External IdPs must never gain control of the original application tab.
   handle.opener=null;
   popup.current=handle;
   setFlow({id:flowId,provider:id});
   handle.location.replace(loginEndpoint(id,destination,flowId,kanidm?.remember_session?remember:undefined));
  }catch{
   try{handle.close();}catch{}
   popup.current=null;setFlow(null);setFallback(destinationUrl);
   setNotice(t("Không mở được cửa sổ xác thực. Hãy tiếp tục bằng trang riêng.","Could not open sign-in window. Continue on the provider page."));
  }
 };
 useEffect(()=>{
  if(!flow)return;
  let active=true,checking=false;
  const channel=typeof BroadcastChannel!=="undefined"?new BroadcastChannel(authPopupChannel(flow.id)):null;
  const check=async()=>{
   if(!active||checking)return;
   checking=true;
   try{
    // Popup messages are hints only; access always requires a real API session.
    const session=await refresh();
    if(!active)return;
    if(session.status==="active"){setFlow(null);navigate(destination,{replace:true});}
    else if(session.status==="disabled"){setFlow(null);setNotice(t("Tài khoản hoặc quyền truy cập đã bị từ chối.","Account access was denied."));}
   }finally{checking=false;}
  };
  if(channel)channel.onmessage=e=>{
   if(!active)return;
   if(e.data?.type==="complete")void check();
   else if(e.data?.type==="cancelled"){setFlow(null);setNotice(t("Đã hủy đăng nhập. Hãy thử lại.","Sign-in cancelled. Please retry."));}
  };
  const focus=()=>void check();
  const timer=window.setInterval(()=>{if(document.visibilityState==="visible")void check();},3000);
  const expiry=window.setTimeout(()=>{if(active){setFlow(null);setNotice(t("Phiên xác thực đã hết hạn. Vui lòng thử lại.","Sign-in expired. Please try again."));}},600000);
  window.addEventListener("focus",focus);
  return()=>{active=false;channel?.close();window.clearInterval(timer);window.clearTimeout(expiry);window.removeEventListener("focus",focus);try{popup.current?.close();}catch{}popup.current=null;};
 },[flow,destination,refresh,navigate,lang]);
 const loaded=()=>{
  if(!frame.current||requested.current)return;
  try{
   const d=frame.current.contentDocument;if(!d||d.location.origin!==window.location.origin)return;
   if(mode==="login")return;
   // Follow Keycloak's own registered recovery/registration action; never submit credentials ourselves.
   const link=d.querySelector<HTMLAnchorElement>(mode==="register"?"#kc-registration a":"a[href*='/login-actions/reset-credentials']");
   if(link&&new URL(link.href).origin===window.location.origin){requested.current=true;link.click();}
   else if(d.querySelector("#kc-form-login"))setNotice(mode==="register"?t("Nhà cung cấp chưa bật đăng ký tự phục vụ.","Self-registration is not enabled."):t("Hãy sử dụng liên kết khôi phục do Keycloak cung cấp.","Use the recovery option provided by Keycloak."));
  }catch{/* External providers keep their own top-level consent. */}
 };
 const switchMode=(next:AuthMode)=>navigate(loginPath(destination,next),{replace:true,state:location.state});
 return <Modal visible title={title+" · OpenVietGIS"} footer={null} onCancel={onClose} focusLock escToExit
   className="lab-auth-modal lab-auth-modern" style={{width:440,maxWidth:"calc(100vw - 24px)"}}>
   <div className="lab-auth-content">
    <Brand/>
    <div className="lab-auth-heading"><h2>{mode==="login"?t("Chào mừng trở lại","Welcome back"):mode==="register"?t("Tạo tài khoản","Create your account"):t("Khôi phục tài khoản","Recover your account")}</h2><p>{mode==="login"?t("Đăng nhập để tiếp tục với OpenVietGIS.","Sign in to continue to OpenVietGIS."):mode==="register"?t("Một tài khoản cho Web, Studio và Mobile.","One account for Web, Studio and Mobile."):t("Khôi phục quyền truy cập an toàn.","Recover access securely.")}</p></div>
    {status==="loading"?<div className="lab-centered"><Spin tip={t("Đang kết nối dịch vụ xác thực…","Connecting to identity service…")}/></div>:
    status==="error"?<Alert type="warning" title={t("Dịch vụ xác thực chưa khả dụng","Identity service unavailable")} content={<><p>{t("Không kết nối được dịch vụ API/xác thực. Vui lòng thử lại.","Cannot connect to API or identity service. Please retry.")}</p><Button onClick={()=>retry(n=>n+1)}>{t("Thử lại","Retry")}</Button></>}/>:
    <>
      {mode==="register"&&<Alert type="info" content={t("Hiện có thể tạo tài khoản bằng Google. Đăng ký bằng email đang chờ cấu hình xác minh email.","Create an account with Google. Email registration is awaiting email verification configuration.")}/>}
      {mode==="forgot-password"&&<><Alert type="info" content={t("Gửi mã xác minh qua email chưa được cấu hình. Với tài khoản nội bộ, liên hệ quản trị viên.","Email recovery is not configured. For local accounts, contact your administrator.")}/><Button type="outline" long href="https://accounts.google.com/signin/recovery" target="_blank" rel="noopener noreferrer">{t("Khôi phục tài khoản Google","Recover Google account")}</Button></>}
      {mode==="login"&&kanidm?.headless===true&&<KanidmLoginForm lang={lang} disabled={!!flow} onActiveChange={setLocalActive} emailLogin={kanidm.email_login===true} rememberSupported={kanidm.remember_session===true} remember={remember} onRememberChange={setRemember} onForgotPassword={()=>switchMode("forgot-password")} onComplete={async()=>{
       apiClient.setCsrfToken(undefined);
       const result=await refresh();
       if(result.status!=="active")return false;
       navigate(destination,{replace:true});return true;
      }}/>}
      {mode==="login"&&kanidm&&kanidm.headless!==true&&<small className="lab-auth-provider-status">{t("Đăng nhập tài khoản nội bộ đang chờ xác nhận Backend.","Local-account sign-in is awaiting backend qualification.")}</small>}
      {mode==="login"&&kanidm?.headless===true&&<Divider className="lab-auth-divider">{t("hoặc","or")}</Divider>}
      {mode!=="forgot-password"&&<Button className="lab-google-button" type="outline" size="large" long disabled={!google||!!flow||localActive} loading={flow?.provider==="google"} onClick={()=>startPopup("google")}><svg aria-hidden="true" width="18" height="18" viewBox="0 0 48 48"><path fill="#EA4335" d="M24 9.5c3.54 0 6.71 1.22 9.21 3.6l6.85-6.85C35.9 2.38 30.47 0 24 0 14.62 0 6.51 5.38 2.56 13.22l7.98 6.19C12.43 13.71 17.74 9.5 24 9.5z"/><path fill="#4285F4" d="M46.98 24.55c0-1.57-.15-3.09-.38-4.55H24v9.02h12.94c-.58 2.96-2.17 5.48-4.72 7.18l7.73 6C44.46 38.02 46.98 31.86 46.98 24.55z"/><path fill="#FBBC05" d="M10.53 28.59a14.47 14.47 0 0 1 0-9.18l-7.98-6.19a24 24 0 0 0 0 21.56z"/><path fill="#34A853" d="M24 48c6.48 0 11.93-2.13 15.91-5.8l-7.73-6c-2.15 1.45-4.92 2.3-8.18 2.3-6.26 0-11.57-4.21-13.47-9.91l-7.98 6.19C6.5 42.62 14.62 48 24 48z"/></svg>{t("Đăng nhập với Google","Sign in with Google")}</Button>}
      {mode!=="forgot-password"&&!google&&<small className="lab-auth-provider-status">{t("Google chưa được cấu hình trên máy chủ.","Google sign-in is not configured on the server.")}</small>}
      {!unifiedDev&&provider==="keycloak"&&!topLevelAuth?<iframe key={mode+":"+revision} ref={frame} title={title+" Keycloak"} src={loginEndpoint(provider,destination)} onLoad={loaded} className="lab-auth-frame" style={{height:Math.min(height,Math.round(innerHeight*.58))}}/>:null}
      {providers.filter(p=>p.id!=="google"&&mayLaunch(p.id)&&(p.id!=="keycloak"||!provider)).map(p=>p.id==="keycloak"&&!topLevelAuth?<Button key={p.id} type="primary" long disabled={!!flow||localActive} onClick={()=>{setNotice("");setProvider(p.id);}}>{p.display_name}</Button>:
       <Button key={p.id} type="primary" size="large" long disabled={!!flow||localActive} loading={flow?.provider===p.id} onClick={()=>startPopup(p.id)} icon={<IconArrowRight/>}>{p.display_name}</Button>)}
      {flow&&<><p className="lab-auth-note" role="status">{t("Hoàn tất xác thực trong cửa sổ vừa mở. Trang này sẽ tự cập nhật sau khi máy chủ xác nhận phiên.","Complete sign-in in the new window. This page updates after the server confirms your session.")}</p><Button type="text" onClick={()=>{setFlow(null);setNotice(t("Đã dừng chờ xác thực.","Stopped waiting for sign-in."));}}>{t("Hủy","Cancel")}</Button></>}
      {!!fallback&&<Button type="text" href={fallback} icon={<IconLaunch/>}>{t("Tiếp tục trong trang xác thực riêng","Continue on provider page")}</Button>}
    </>}
    {notice&&<Alert type="info" content={notice}/>}
    {status==="ready"&&provider&&mayLaunch(provider)&&<Button type="text" href={loginEndpoint(provider,destination)} icon={<IconLaunch/>}>{t("Mở trang xác thực riêng","Open provider in a full page")}</Button>}
    <div className="lab-auth-links">
      {mode==="login"?<><span>{t("Chưa có tài khoản?","New to OpenVietGIS?")}</span><Button type="text" disabled={localActive||!!flow} onClick={()=>switchMode("register")}>{t("Đăng ký","Create account")}</Button></>:<><span>{t("Đã có tài khoản?","Already have an account?")}</span><Button type="text" disabled={!!flow} onClick={()=>switchMode("login")}>{t("Đăng nhập","Sign in")}</Button></>}
    </div>
    <small className="lab-auth-security"><IconSafe/> {t("Kết nối bảo mật · Một tài khoản OpenVietGIS","Secure connection · One OpenVietGIS account")}</small>
    {import.meta.env.VITE_OVG_VPS_DEV!=="1"&&<Button type="text" href="https://openvietgis.cloud/" icon={<IconLaunch/>}>{t("Mở hệ thống chính thức (phiên riêng)","Open official website (separate session)")}</Button>}
   </div>
 </Modal>;
}

export function AuthCallback({lang}:{lang:"vi"|"en"}){
 const {refresh}=useSession(),navigate=useNavigate(),location=useLocation();
 const t=(vi:string,en:string)=>lang==="vi"?vi:en;
 const [status,setStatus]=useState<"checking"|"error"|"done">("checking"),[rev,retry]=useState(0);
 const destination=safeReturnPath(new URLSearchParams(location.search).get("return_to")??(isProtectedPath(location.pathname)?location.pathname+location.search+location.hash:null));
 useEffect(()=>{
  let alive=true;
  const password=new URLSearchParams(location.search).get("password_result");
  if(password){if(window.parent!==window)window.parent.postMessage({type:"ovg:password-result",result:password},window.location.origin);else navigate("/app/account?password_result="+encodeURIComponent(password),{replace:true});return;}
  refresh().then(result=>{
    if(!alive)return;
    if(result.status!=="active"){setStatus("error");return;}
    setStatus("done");
    if(finishAuthPopup("complete",new URLSearchParams(location.search).get("auth_popup")))return;
    if(window.parent!==window)window.parent.postMessage({type:"ovg:auth-complete"},window.location.origin);
    else navigate(destination,{replace:true});
  });
  return()=>{alive=false;};
 },[destination,refresh,navigate,rev,location.search]);
 return <main className="lab-auth-standalone"><Brand/><h1>{t("Hoàn tất xác thực","Complete sign-in")}</h1>
 {status==="checking"?<Spin tip={t("Đang xác nhận phiên…","Confirming session…")}/>:status==="done"?<Alert type="success" content={t("Máy chủ đã xác nhận phiên đăng nhập.","The server confirmed your session.")}/>:<><Alert type="error" content={t("Không xác minh được phiên đăng nhập.","Could not verify the session.")}/><Space><Button onClick={()=>retry(n=>n+1)}>{t("Thử lại","Retry")}</Button><Button href={loginPath(destination)}>{t("Đăng nhập lại","Sign in again")}</Button></Space></>}
 </main>;
}
