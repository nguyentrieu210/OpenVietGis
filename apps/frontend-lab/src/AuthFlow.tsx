import {useEffect,useState} from "react";
import {Alert,Button,Modal,Spin,Space} from "@openvietgis/ui-react/arco";
import {IconSafe,IconArrowRight,IconLaunch} from "@openvietgis/ui-react/arco-icons";
import {useLocation,useNavigate} from "react-router-dom";
import {listIdentityProviders,type IdentityProviderSummary} from "@openvietgis/client-sdk";
import {apiClient} from "./api";
import {Brand} from "./Brand";
import {isProtectedPath,loginEndpoint,loginPath,safeReturnPath,type AuthMode} from "./route-policy";
import {useSession} from "./session";

type Props={mode:AuthMode;lang:"vi"|"en";onClose:()=>void};
export function AuthDialog({mode,lang,onClose}:Props){
 const t=(vi:string,en:string)=>lang==="vi"?vi:en;
 const navigate=useNavigate(),location=useLocation(),{refresh}=useSession();
 const destination=safeReturnPath(new URLSearchParams(location.search).get("return_to"));
 const [providers,setProviders]=useState<IdentityProviderSummary[]>([]);
 const [status,setStatus]=useState<"loading"|"ready"|"error">("loading");
 const [revision,retry]=useState(0),[selected,setSelected]=useState<string|null>(null);
 const [notice,setNotice]=useState("");
 const primary=providers.find(p=>p.id==="rauthy");
 const recovery=providers.filter(p=>p.id!=="rauthy");
 const canRegister=providers.some(p=>!p.existing_accounts_only);
 const title=mode==="login"?t("Đăng nhập","Sign in"):mode==="register"?t("Đăng ký","Create account"):t("Quên mật khẩu","Reset password");
 useEffect(()=>{
  let active=true;
  setStatus("loading");setProviders([]);setSelected(null);setNotice("");
  listIdentityProviders(apiClient).then(async items=>{
   if(!active)return;
   if(!Array.isArray(items)||!items.length){setStatus("error");return;}
   setProviders(items);
   if(mode==="login"){
    const verified=await refresh();
    if(!active)return;
    if(verified.status==="active"){navigate(destination,{replace:true});return;}
   }
   setStatus("ready");
  }).catch(()=>{if(active)setStatus("error");});
  return()=>{active=false;};
 },[revision,mode,destination,refresh,navigate]);
 // Back navigation may restore the modal from the browser's BFCache.
 useEffect(()=>{
  const restore=()=>setSelected(null);
  window.addEventListener("pageshow",restore);
  return()=>window.removeEventListener("pageshow",restore);
 },[]);
 const startSignIn=(provider:IdentityProviderSummary)=>{
  if(selected||!providers.some(p=>p.id===provider.id))return;
  if(mode==="register"&&provider.existing_accounts_only)return;
  setSelected(provider.id);setNotice("");
  // The application never collects an IdP password, embeds an IdP iframe,
  // or opens a secondary login window. OIDC continues in this same tab.
  try{window.location.assign(loginEndpoint(provider.id,destination));}
  catch{setSelected(null);setNotice(t("Không thể chuyển đến dịch vụ xác thực. Vui lòng thử lại.","Could not open the identity service. Please retry."));}
 };
 const switchMode=(next:AuthMode)=>navigate(loginPath(destination,next),{replace:true,state:location.state});
 const providerLabel=(provider:IdentityProviderSummary)=>{
  if(provider.id==="rauthy")return mode==="register"?t("Tạo tài khoản","Create account"):mode==="forgot-password"?t("Khôi phục qua email","Recover via email"):t("Tiếp tục với OpenVietGIS","Continue with OpenVietGIS");
  return provider.display_name;
 };
 const renderProvider=(provider:IdentityProviderSummary,main=false)=><Button key={provider.id} type={main?"primary":"outline"} size="large" long className="lab-auth-provider" disabled={!!selected||(mode==="register"&&!!provider.existing_accounts_only)} loading={selected===provider.id} onClick={()=>startSignIn(provider)} icon={main?<IconArrowRight/>:undefined}>{providerLabel(provider)}</Button>;
 return <Modal visible title={title+" · OpenVietGIS"} footer={null} onCancel={onClose} focusLock escToExit
   className="lab-auth-modal lab-auth-modern" style={{width:440,maxWidth:"calc(100vw - 24px)"}}>
   <div className="lab-auth-content">
    <Brand/>
    <div className="lab-auth-heading"><h2>{mode==="login"?t("Chào mừng trở lại","Welcome back"):mode==="register"?t("Tạo tài khoản","Create your account"):t("Khôi phục tài khoản","Recover your account")}</h2><p>{t("Một tài khoản cho Web, Studio và Mobile.","One account for Web, Studio and Mobile.")}</p></div>
    {status==="loading"?<div className="lab-centered"><Spin tip={t("Đang kết nối dịch vụ xác thực…","Connecting to identity service…")}/></div>:
    status==="error"?<Alert type="warning" title={t("Dịch vụ xác thực chưa khả dụng","Identity service unavailable")} content={<><p>{t("Không kết nối được dịch vụ API/xác thực. Vui lòng thử lại.","Cannot connect to API or identity service. Please retry.")}</p><Button onClick={()=>retry(n=>n+1)}>{t("Thử lại","Retry")}</Button></>}/>:
    <>
     {mode==="register"&&!canRegister?<Alert type="warning" content={t("Tạm thời chưa mở đăng ký trong quá trình chuyển đổi tài khoản.","Registration is temporarily unavailable during account migration.")}/>:
      <>
       {mode==="forgot-password"&&<p className="lab-auth-note">{t("Nhập email tại dịch vụ xác thực và chọn quên mật khẩu.","Enter your email on the identity service and choose password recovery.")}</p>}
       {primary&&renderProvider(primary,true)}
       {primary&&<p className="lab-auth-note">{t("Xác thực email, mật khẩu hoặc passkey an toàn trong cùng tab.","Secure email, password or passkey sign-in in this tab.")}</p>}
       {!primary&&recovery.map(p=>renderProvider(p,true))}
       {primary&&recovery.length>0&&mode==="login"&&<details className="lab-auth-recovery"><summary>{t("Đăng nhập bằng tài khoản cũ","Sign in with an existing legacy account")}</summary><div className="lab-auth-recovery-options"><p>{t("Dành cho tài khoản chưa chuyển sang hệ thống xác thực mới.","For accounts not yet migrated to the new identity service.")}</p>{recovery.map(p=>renderProvider(p))}</div></details>}
       {primary?.existing_accounts_only&&mode==="login"&&<Alert type="info" content={t("Hệ thống đang chuyển đổi tài khoản. Tài khoản chưa liên kết có thể sử dụng phương thức đăng nhập cũ.","Account migration is in progress. Unlinked accounts may use their existing sign-in method.")}/>}
      </>}
     {selected&&<p className="lab-auth-note" role="status">{t("Đang chuyển đến dịch vụ xác thực…","Opening the identity service…")}</p>}
    </>}
    {notice&&<Alert type="error" content={notice}/>}
    <div className="lab-auth-links">
     {mode==="login"?<><Button type="text" disabled={!!selected} onClick={()=>switchMode("forgot-password")}>{t("Quên mật khẩu?","Forgot password?")}</Button>{status==="ready"&&canRegister&&<Button type="text" disabled={!!selected} onClick={()=>switchMode("register")}>{t("Đăng ký","Create account")}</Button>}</>:<Button type="text" disabled={!!selected} onClick={()=>switchMode("login")}>{t("Quay lại đăng nhập","Back to sign in")}</Button>}
    </div>
    <small className="lab-auth-security"><IconSafe/> {t("Kết nối bảo mật · Một tài khoản OpenVietGIS","Secure connection · One OpenVietGIS account")}</small>
    {import.meta.env.VITE_OVG_VPS_DEV!=="1"&&<Button type="text" href="https://openvietgis.cloud/" icon={<IconLaunch/>}>{t("Mở hệ thống chính thức","Open official website")}</Button>}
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
    navigate(destination,{replace:true});
  });
  return()=>{alive=false;};
 },[destination,refresh,navigate,rev,location.search]);
 return <main className="lab-auth-standalone"><Brand/><h1>{t("Hoàn tất xác thực","Complete sign-in")}</h1>
 {status==="checking"?<Spin tip={t("Đang xác nhận phiên…","Confirming session…")}/>:status==="done"?<Alert type="success" content={t("Máy chủ đã xác nhận phiên đăng nhập.","The server confirmed your session.")}/>:<><Alert type="error" content={t("Không xác minh được phiên đăng nhập.","Could not verify the session.")}/><Space><Button onClick={()=>retry(n=>n+1)}>{t("Thử lại","Retry")}</Button><Button href={loginPath(destination)}>{t("Đăng nhập lại","Sign in again")}</Button></Space></>}
 </main>;
}
