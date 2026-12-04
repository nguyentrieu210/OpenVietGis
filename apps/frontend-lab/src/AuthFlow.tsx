import {useEffect,useRef,useState} from "react";
import {Alert,Button,Modal,Spin,Space} from "@openvietgis/ui-react/arco";
import {IconSafe,IconArrowRight,IconLaunch} from "@openvietgis/ui-react/arco-icons";
import {useLocation,useNavigate} from "react-router-dom";
import {listIdentityProviders,type IdentityProviderSummary} from "@openvietgis/client-sdk";
import {apiClient} from "../../frontend/src/platform/web";
import {Brand} from "./Brand";
import {authPopupChannel,authPopupKey,finishAuthPopup,isProtectedPath,loginEndpoint,loginPath,safeReturnPath,type AuthMode} from "./route-policy";
import {useSession} from "./session";

type Props={mode:AuthMode;lang:"vi"|"en";onClose:()=>void};
export function AuthDialog({mode,lang,onClose}:Props){
 const t=(vi:string,en:string)=>lang==="vi"?vi:en;
 const navigate=useNavigate(),location=useLocation(),{refresh}=useSession();
 const destination=safeReturnPath(new URLSearchParams(location.search).get("return_to"));
 const [providers,setProviders]=useState<IdentityProviderSummary[]>([]),[status,setStatus]=useState<"loading"|"ready"|"error">("loading"),[revision,retry]=useState(0),[notice,setNotice]=useState("");
 const popup=useRef<Window|null>(null);
 const [flow,setFlow]=useState<{id:string;provider:string}|null>(null);
 const [fallback,setFallback]=useState("");
 const title=mode==="login"?t("Đăng nhập","Sign in"):mode==="register"?t("Đăng ký","Create account"):t("Quên mật khẩu","Reset password");
 useEffect(()=>{
  let active=true;setStatus("loading");setProviders([]);
  listIdentityProviders(apiClient).then(async items=>{
   if(!active)return;
   const rauthy=items.find(item=>item.id==="rauthy");
   if(!rauthy){setStatus("error");return;}
   setProviders([rauthy]);
   if(mode==="login"&&window.top===window.self){
    const verified=await refresh();
    if(!active)return;
    if(verified.status==="active"){navigate(destination,{replace:true});return;}
   }

   // Show the chooser even when only one provider is available. External
   // identity navigation is always an explicit user action, not a mount effect.
   setStatus("ready");
  }).catch(()=>{if(active)setStatus("error");});
  return()=>{active=false;};
 },[revision,mode,destination,refresh,navigate]);
 useEffect(()=>{setNotice("");},[mode,destination,revision]);
 const startPopup=(id:string)=>{
  if(flow||!providers.some(p=>p.id===id))return;
  setNotice("");setFallback("");
  const destinationUrl=loginEndpoint(destination);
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
   handle.location.replace(loginEndpoint(destination,flowId));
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
 const switchMode=(next:AuthMode)=>navigate(loginPath(destination,next),{replace:true,state:location.state});
 return <Modal visible title={title+" · OpenVietGIS"} footer={null} onCancel={onClose} focusLock escToExit
   className="lab-auth-modal lab-auth-modern" style={{width:440,maxWidth:"calc(100vw - 24px)"}}>
   <div className="lab-auth-content">
    <Brand/>
    <div className="lab-auth-heading"><h2>{mode==="login"?t("Chào mừng trở lại","Welcome back"):mode==="register"?t("Tạo tài khoản","Create your account"):t("Khôi phục tài khoản","Recover your account")}</h2><p>{mode==="login"?t("Đăng nhập để tiếp tục với OpenVietGIS.","Sign in to continue to OpenVietGIS."):mode==="register"?t("Một tài khoản cho Web, Studio và Mobile.","One account for Web, Studio and Mobile."):t("Khôi phục quyền truy cập an toàn.","Recover access securely.")}</p></div>
    {status==="loading"?<div className="lab-centered"><Spin tip={t("Đang kết nối dịch vụ xác thực…","Connecting to identity service…")}/></div>:
    status==="error"?<Alert type="warning" title={t("Dịch vụ xác thực chưa khả dụng","Identity service unavailable")} content={<><p>{t("Không kết nối được dịch vụ API/xác thực. Vui lòng thử lại.","Cannot connect to API or identity service. Please retry.")}</p><Button onClick={()=>retry(n=>n+1)}>{t("Thử lại","Retry")}</Button></>}/>:
    <>
      {mode==="register"&&<Alert type="info" content={t("Tài khoản được tạo tại trang của nhà cung cấp danh tính.","Accounts are created on the identity provider page.")}/>}
      {mode==="forgot-password"&&<Alert type="info" content={t("Tiếp tục tới Rauthy và chọn quên mật khẩu.","Continue to Rauthy and select password recovery.")}/>}
      {providers.map(p=><Button key={p.id} type="primary" size="large" long disabled={!!flow} loading={flow?.provider===p.id} onClick={()=>startPopup(p.id)} icon={<IconArrowRight/>}>{p.display_name}</Button>)}
      {flow&&<><p className="lab-auth-note" role="status">{t("Hoàn tất xác thực trong cửa sổ vừa mở. Trang này sẽ tự cập nhật sau khi máy chủ xác nhận phiên.","Complete sign-in in the new window. This page updates after the server confirms your session.")}</p><Button type="text" onClick={()=>{setFlow(null);setNotice(t("Đã dừng chờ xác thực.","Stopped waiting for sign-in."));}}>{t("Hủy","Cancel")}</Button></>}
      {!!fallback&&<Button type="text" href={fallback} icon={<IconLaunch/>}>{t("Tiếp tục trong trang xác thực riêng","Continue on provider page")}</Button>}
    </>}
    {notice&&<Alert type="info" content={notice}/>}
    <div className="lab-auth-links">
      {mode==="login"?<><span>{t("Chưa có tài khoản?","New to OpenVietGIS?")}</span><Button type="text" disabled={!!flow} onClick={()=>switchMode("register")}>{t("Đăng ký","Create account")}</Button></>:<><span>{t("Đã có tài khoản?","Already have an account?")}</span><Button type="text" disabled={!!flow} onClick={()=>switchMode("login")}>{t("Đăng nhập","Sign in")}</Button></>}
    </div>
    <small className="lab-auth-security"><IconSafe/> {t("Kết nối bảo mật · Một tài khoản OpenVietGIS","Secure connection · One OpenVietGIS account")}</small>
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
  refresh().then(result=>{
    if(!alive)return;
    if(result.status!=="active"){setStatus("error");return;}
    setStatus("done");
    if(finishAuthPopup("complete",new URLSearchParams(location.search).get("auth_popup")))return;
    navigate(destination,{replace:true});
  });
  return()=>{alive=false;};
 },[destination,refresh,navigate,rev,location.search]);
 return <main className="lab-auth-standalone"><Brand/><h1>{t("Hoàn tất xác thực","Complete sign-in")}</h1>
 {status==="checking"?<Spin tip={t("Đang xác nhận phiên…","Confirming session…")}/>:status==="done"?<Alert type="success" content={t("Máy chủ đã xác nhận phiên đăng nhập.","The server confirmed your session.")}/>:<><Alert type="error" content={t("Không xác minh được phiên đăng nhập.","Could not verify the session.")}/><Space><Button onClick={()=>retry(n=>n+1)}>{t("Thử lại","Retry")}</Button><Button href={loginPath(destination)}>{t("Đăng nhập lại","Sign in again")}</Button></Space></>}
 </main>;
}
