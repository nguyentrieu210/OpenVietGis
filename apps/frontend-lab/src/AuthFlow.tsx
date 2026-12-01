import {useEffect,useRef,useState} from "react";
import {Alert,Button,Modal,Spin,Space} from "@openvietgis/ui-react/arco";
import {IconSafe,IconArrowRight,IconLaunch} from "@openvietgis/ui-react/arco-icons";
import {useLocation,useNavigate} from "react-router-dom";
import {listIdentityProviders,type IdentityProviderSummary} from "@openvietgis/client-sdk";
import {apiClient} from "./api";
import {Brand} from "./Brand";
import {isProtectedPath,loginEndpoint,loginPath,safeReturnPath,topLevelAuth,type AuthMode} from "./route-policy";
import {useSession} from "./session";

type Props={mode:AuthMode;lang:"vi"|"en";onClose:()=>void};
export function AuthDialog({mode,lang,onClose}:Props){
 const t=(vi:string,en:string)=>lang==="vi"?vi:en;
 const navigate=useNavigate(),location=useLocation(),{refresh}=useSession();
 const destination=safeReturnPath(new URLSearchParams(location.search).get("return_to"));
 const [providers,setProviders]=useState<IdentityProviderSummary[]>([]),[provider,setProvider]=useState(""),[status,setStatus]=useState<"loading"|"ready"|"error">("loading"),[revision,retry]=useState(0),[notice,setNotice]=useState(""),[height,setHeight]=useState(456);
 const frame=useRef<HTMLIFrameElement>(null),requested=useRef(false),pending=useRef(false);
 const title=mode==="login"?t("Đăng nhập","Sign in"):mode==="register"?t("Đăng ký","Create account"):t("Quên mật khẩu","Reset password");
 useEffect(()=>{
  let active=true;setStatus("loading");setProvider("");setProviders([]);
  listIdentityProviders(apiClient).then(async items=>{
   if(!active)return;
   if(!Array.isArray(items)||!items.length){setStatus("error");return;}
   setProviders(items);
   const preferred=items.find(p=>p.id==="kanidm")??items.find(p=>p.id==="keycloak")??items[0];
   if(mode==="login"&&window.top===window.self){
    const verified=await refresh();
    if(!active)return;
    if(verified.status==="active"){navigate(destination,{replace:true});return;}
   }

   // The DEV issuer is on a different origin; avoid a redundant modal step
   // and use a genuine top-level OIDC navigation. Keep provider choice if
   // multiple providers are configured. Never treat a UI action as a session.
   if((topLevelAuth||preferred?.id!=="keycloak")&&mode==="login"&&items.length===1&&preferred&&window.top===window.self){
    const session=await refresh();
    if(!active)return;
    if(session.status==="active"){
     navigate(destination,{replace:true});
     return;
    }
    if(session.status!=="disabled"){
     window.location.replace(loginEndpoint(preferred.id,destination));
     return;
    }
    setNotice(t("Tài khoản hoặc quyền truy cập đã bị từ chối. Có thể thử đăng nhập bằng tài khoản khác.","Account access was denied. You may sign in with a different account."));
   }
   if(preferred?.id==="keycloak"&&!topLevelAuth)setProvider(preferred.id);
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
   className="lab-auth-modal" style={{width:540,maxWidth:"calc(100vw - 24px)"}}>
   <div className="lab-auth-content">
    <Brand/>
    <p className="lab-auth-note"><IconSafe/> {t("Xác thực an toàn bằng dịch vụ danh tính hiện có.","Secure authentication through the existing identity service.")}</p>
    {status==="loading"?<div className="lab-centered"><Spin tip={t("Đang kết nối dịch vụ xác thực…","Connecting to identity service…")}/></div>:
    status==="error"?<Alert type="warning" title={t("Dịch vụ xác thực chưa khả dụng","Identity service unavailable")} content={<><p>{t("Không kết nối được dịch vụ API/xác thực. Vui lòng thử lại.","Cannot connect to API or identity service. Please retry.")}</p><Button onClick={()=>retry(n=>n+1)}>{t("Thử lại","Retry")}</Button></>}/>:
    <>{topLevelAuth&&<Alert type="info" content={mode==="register"?t("Tài khoản Kanidm cần được cấp hoặc kích hoạt; nếu nhà cung cấp cho phép đăng ký, thực hiện trên trang xác thực.","Kanidm accounts must be provisioned or activated. Register on the provider page only if supported."):mode==="forgot-password"?t("Sử dụng chức năng khôi phục của nhà cung cấp nếu có, hoặc liên hệ quản trị viên.","Use the provider recovery option if available, or contact your administrator."):t("Xác thực trên trang nhà cung cấp, sau đó quay về hệ thống.","Authenticate on the provider page and return to the application.")}/>}{provider==="keycloak"&&!topLevelAuth?<iframe key={mode+":"+revision} ref={frame} title={title+" Keycloak"} src={loginEndpoint(provider,destination)} onLoad={loaded} className="lab-auth-frame" style={{height:Math.min(height,Math.round(innerHeight*.58))}}/>:null}
      {providers.filter(p=>p.id!=="keycloak"||!provider).map(p=>p.id==="keycloak"&&!topLevelAuth?<Button key={p.id} type="primary" long onClick={()=>{setNotice("");setProvider(p.id);}}>{p.display_name}</Button>:
       <Button key={p.id} type={p.id==="keycloak"?"primary":"secondary"} long href={loginEndpoint(p.id,destination)} icon={<IconArrowRight/>}>{p.id==="keycloak"?t("Tiếp tục đến trang xác thực OpenVietGIS","Continue to OpenVietGIS sign-in"):p.display_name}</Button>)}</>}
    {notice&&<Alert type="info" content={notice}/>}
    {status==="ready"&&provider&&<Button type="text" href={loginEndpoint(provider,destination)} icon={<IconLaunch/>}>{t("Mở trang xác thực riêng","Open provider in a full page")}</Button>}
    <div className="lab-auth-links">
      {mode!=="login"&&<Button type="text" onClick={()=>switchMode("login")}>{t("Đăng nhập","Sign in")}</Button>}
      {mode!=="register"&&<Button type="text" onClick={()=>switchMode("register")}>{t("Đăng ký","Create account")}</Button>}
      {mode!=="forgot-password"&&<Button type="text" onClick={()=>switchMode("forgot-password")}>{t("Quên mật khẩu?","Forgot password?")}</Button>}
    </div>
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
    if(window.parent!==window)window.parent.postMessage({type:"ovg:auth-complete"},window.location.origin);
    else navigate(destination,{replace:true});
  });
  return()=>{alive=false;};
 },[destination,refresh,navigate,rev,location.search]);
 return <main className="lab-auth-standalone"><Brand/><h1>{t("Hoàn tất xác thực","Complete sign-in")}</h1>
 {status==="checking"?<Spin tip={t("Đang xác nhận phiên…","Confirming session…")}/>:status==="done"?<Alert type="success" content={t("Máy chủ đã xác nhận phiên đăng nhập.","The server confirmed your session.")}/>:<><Alert type="error" content={t("Không xác minh được phiên đăng nhập.","Could not verify the session.")}/><Space><Button onClick={()=>retry(n=>n+1)}>{t("Thử lại","Retry")}</Button><Button href={loginPath(destination)}>{t("Đăng nhập lại","Sign in again")}</Button></Space></>}
 </main>;
}
