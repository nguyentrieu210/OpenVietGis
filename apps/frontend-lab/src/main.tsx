import {StrictMode,Suspense,lazy,useEffect,useLayoutEffect,useState,type MouseEvent,type ReactNode} from "react";
import {createRoot} from "react-dom/client";
import {BrowserRouter,Navigate,Route,Routes,useLocation,useNavigate,useParams} from "react-router-dom";
import {Alert,Button,ConfigProvider,Spin,Space} from "@openvietgis/ui-react/arco";
import {enUS,viVN} from "@openvietgis/ui-react/arco-theme";
import {applyPreferences,defaults,preferenceKey,readPreferences,writePreferences,type Preferences} from "@openvietgis/ui-react/preferences/model";
import LandingPage from "./LandingPage";
import {Brand} from "./Brand";
import {SessionProvider,useSession} from "./session";
import {classifyEntry,finishAuthPopup,isAuthPath,publicRoutes,loginPath,isProtectedPath,unifiedDev} from "./route-policy";
import "../../../packages/design-tokens/generated/arco-foundations.css";
import "./styles.css";
import "./pages.css";

const Workspace=lazy(()=>import("./App"));
const ProtectedPages=lazy(()=>import("./ProtectedPages"));
const UnifiedWorkspace=lazy(()=>import("./UnifiedWorkspace"));
const MobileConsent=lazy(()=>import("../../web-next/src/MobileConsentPage").then(m=>({default:m.MobileConsentPage})));
const MobileCallback=lazy(()=>import("../../web-next/src/MobileConsentPage").then(m=>({default:m.MobileCallbackPage})));
const DesktopConsent=lazy(()=>import("../../web-next/src/MobileConsentPage").then(m=>({default:m.DesktopConsentPage})));
const DesktopCallback=lazy(()=>import("../../web-next/src/MobileConsentPage").then(m=>({default:m.DesktopCallbackPage})));
const Qgis=lazy(()=>import("../../web-next/src/QgisConnectPage").then(m=>({default:m.QgisConnectPage})));
const Publisher=lazy(()=>import("../../web-next/src/plugins/PublisherPortal").then(m=>({default:m.PublisherPortal})));
const Offline=lazy(()=>import("../../web-next/src/workbenches/features/offline/OfflineFieldPage").then(m=>({default:()=> <m.OfflineFieldPage standalone/>})));
const NativeStyles=lazy(()=>import("./NativeStyles"));

const AuthCallback=lazy(()=>import("./AuthFlow").then(m=>({default:m.AuthCallback})));
const account="frontend-lab";
const loading=<div className="lab-loading"><Spin tip="OpenVietGIS"/></div>;
function RouteScroll(){
 const location=useLocation();
 useEffect(()=>{
   if(isAuthPath(location.pathname)||isProtectedPath(location.pathname)||location.pathname.startsWith("/offline-field/"))return;
   if(!location.hash){window.scrollTo(0,0);return;}
   let observer:MutationObserver|undefined;
   const scroll=()=>{try{const el=document.getElementById(decodeURIComponent(location.hash.slice(1)));if(el){el.scrollIntoView({block:"start"});observer?.disconnect();return true;}}catch{}return false;};
   if(!scroll()){observer=new MutationObserver(scroll);observer.observe(document.body,{childList:true,subtree:true});}
   return()=>observer?.disconnect();
 },[location.pathname,location.hash]);
 return null;
}
function ProtectedBoundary({children}:{children:ReactNode}){
 const {state,refresh}=useSession(),location=useLocation(),navigate=useNavigate();
 useEffect(()=>{if(state.status==="idle")void refresh();},[state.status,refresh]);
 if(state.status==="idle"||state.status==="checking")return loading;
 if(state.status==="anonymous")return <Navigate replace to={loginPath(location.pathname+location.search+location.hash)}/>;
 if(state.status==="active"&&state.account)return <>{children}</>;
 return <main className="lab-auth-standalone"><Brand/><h1>{state.status==="disabled"?"Không có quyền truy cập":"Chưa kết nối dịch vụ"}</h1><Alert type="warning" content={state.status==="disabled"?"Tài khoản bị từ chối hoặc vô hiệu hóa.": "Không xác nhận được phiên qua API local. Dữ liệu dự án vẫn được khóa."}/><Space wrap><Button type="primary" onClick={()=>void refresh()}>Thử lại</Button><Button onClick={()=>navigate(loginPath(location.pathname+location.search+location.hash))}>Đăng nhập</Button><Button href="/">Trang chủ</Button></Space></main>;
}
function ProjectAlias(){
 const {id}=useParams(),location=useLocation();
 const org=new URLSearchParams(location.search).get("organization");
 if(!org||!id)return <main className="lab-auth-standalone"><Alert type="warning" title="Thiếu phạm vi tổ chức và dự án"/><Button href="/app/projects">Chọn dự án</Button></main>;
 return <Navigate replace to={"/app/organizations/"+encodeURIComponent(org)+"/projects/"+encodeURIComponent(id)+"/spatial"}/>;
}
function RoutedApp({preferences,onPreferences}:{preferences:Preferences;onPreferences:(p:Preferences)=>void}){
 const location=useLocation(),navigate=useNavigate(),{refresh,state}=useSession();
 const entry=classifyEntry(location.pathname,location.search,window.location.href);
 const cancelled=new URLSearchParams(location.search).get("auth_cancelled")==="1";
 const inviteParams=new URLSearchParams(location.hash.slice(1));
 const invitePending=unifiedDev&&(inviteParams.has("secret")||inviteParams.has("invitation_id"));
 useEffect(()=>{
  if(!invitePending)return;
  let active=true;
  void import("../../web-next/src/InviteFlow").then(({readInvitation})=>{
   if(!active)return;
   readInvitation();
   navigate("/app"+location.search,{replace:true});
  }).catch(()=>{if(active)navigate("/app",{replace:true});});
  return()=>{active=false;};
 },[invitePending,location.search,location.hash,navigate]);
 const nativePage=entry==="mobileConsent"||entry==="mobileCallback"||entry==="desktopConsent"||entry==="desktopCallback"||entry==="qgis"||entry==="developer"||entry==="offline";
 const workspaceSurface=unifiedDev&&(isProtectedPath(location.pathname)&&location.pathname!=="/app/settings"||nativePage||location.pathname==="/rewrite/copilot.html");
 // The prior Workbench CSS is still needed by its reusable domain components.
 // In source-dev only, isolate their Vite styles from the Arco public pages.
 useLayoutEffect(()=>{
  if(!unifiedDev)return;
  const apply=()=>{for(const el of document.querySelectorAll<HTMLStyleElement>("style[data-vite-dev-id]")){
   const id=el.getAttribute("data-vite-dev-id")??"";
   if(id.includes("/apps/web-next/src/")&&el.sheet)el.sheet.disabled=!workspaceSurface;
  }};
  apply();
  const observer=new MutationObserver(apply);
  observer.observe(document.head,{childList:true,subtree:true});
  return()=>{observer.disconnect();};
 },[workspaceSurface]);
 const lang=preferences.locale;
 useEffect(()=>{if(window.top===window.self&&entry==="router"&&!cancelled)void refresh();},[entry,cancelled,refresh]);
 useEffect(()=>{if(cancelled&&!finishAuthPopup("cancelled")&&window.parent!==window)window.parent.postMessage({type:"ovg:auth-cancelled"},window.location.origin);},[cancelled]);
 useEffect(()=>{if(entry==="native"&&/\/(mobile|desktop)\/callback$/.test(location.pathname)&&(location.search||location.hash))navigate(location.pathname,{replace:true});},[entry,location.pathname,location.search,location.hash,navigate]);
 useEffect(()=>{
   const names:Record<string,string>={"/features":"Tính năng","/download":"Tải xuống","/download/archive":"Lịch sử phát hành","/docs":"Tài liệu","/plugins":"Plugin Marketplace","/community":"Cộng đồng","/changelog":"Changelog","/login":"Đăng nhập","/register":"Đăng ký","/forgot-password":"Quên mật khẩu","/app":"Không gian làm việc","/preview":"Frontend Lab Preview"};
   document.title=(names[location.pathname]?names[location.pathname]+" · ":"")+"OpenVietGIS";
 },[location.pathname,lang]);
 // Retain accessible native anchor behavior for external URLs, new tabs and downloads.
 const handleLink=(event:MouseEvent<HTMLDivElement>)=>{
   if(event.defaultPrevented||event.button!==0||event.metaKey||event.ctrlKey||event.shiftKey||event.altKey)return;
   const a=(event.target as Element).closest<HTMLAnchorElement>("a[href]");
   if(!a||a.hasAttribute("download")||(a.target&&a.target!=="_self"))return;
   const url=new URL(a.href,window.location.href);
   if(url.origin!==window.location.origin||url.pathname.startsWith("/api/")||url.pathname.startsWith("/brand/")||url.pathname.startsWith("/src/")||url.pathname.startsWith("/assets/")||url.pathname.startsWith("/realms/")||url.pathname.startsWith("/resources/")||url.pathname==="/popout.html"||url.pathname.startsWith("/ovg084/"))return;
   const path=url.pathname+url.search+url.hash;
   if(url.pathname===location.pathname&&url.search===location.search&&url.hash)return;
   event.preventDefault();

   navigate(path,{state:isAuthPath(url.pathname)?{publicFrom:publicRoutes.some(p=>p===location.pathname)?location.pathname:"/"}:undefined});
 };
 const publicElement=<LandingPage preferences={preferences} onPreferences={onPreferences} onOpenWorkspace={()=>navigate(unifiedDev?"/app":"/preview")}/>;
 return <div className="ovg-arco-theme" data-router-owner="spec084" onClick={handleLink}>
  <RouteScroll/>
  {invitePending?loading:cancelled?<main className="lab-auth-standalone"><Brand/><h1>{lang==="vi"?"Đã hủy đăng nhập":"Sign-in cancelled"}</h1><Alert type="info" content={lang==="vi"?"Bạn có thể đăng nhập lại khi sẵn sàng.":"You can sign in again when ready."}/><Space><Button type="primary" href="/login">{lang==="vi"?"Đăng nhập lại":"Try again"}</Button><Button href="/">{lang==="vi"?"Trang chủ":"Home"}</Button></Space></main>:
   entry==="callback"?<Suspense fallback={loading}><AuthCallback lang={lang}/></Suspense>:
   entry==="marketplace"?<Navigate replace to={"/plugins"+location.hash}/>:
   nativePage?<Suspense fallback={loading}><NativeStyles/>{entry==="mobileConsent"?<MobileConsent/>:entry==="mobileCallback"?<MobileCallback/>:entry==="desktopConsent"?<DesktopConsent/>:entry==="desktopCallback"?<DesktopCallback/>:entry==="qgis"?<Qgis/>:entry==="developer"?<Publisher/>:<Routes><Route path="/offline-field/:organizationId/:projectId" element={<Offline/>}/></Routes>}</Suspense>:

   entry==="native"?<main className="lab-auth-standalone"><Brand/><h1>Điểm vào ứng dụng native</h1><Alert type="info" content="Frontend Lab HTTP local không xử lý cấp quyền native, QGIS hoặc offline token. Sử dụng ứng dụng/host chính thức đã cấu hình HTTPS. Không chuyển tiếp tham số xác thực."/><Button href="/">Trang chủ</Button></main>:
   <Routes>
    {publicRoutes.map(path=><Route key={path} path={path} element={publicElement}/>)}
    {["/login","/register","/forgot-password"].map(path=><Route key={path} path={path} element={publicElement}/>)}
    <Route path="/preview" element={unifiedDev?<Navigate replace to="/app"/>:<Suspense fallback={loading}><Workspace onHome={()=>navigate("/")}/></Suspense>}/>
    {unifiedDev&&<Route path="/app/projects/:id" element={<ProtectedBoundary><ProjectAlias/></ProtectedBoundary>}/>}
    <Route path="/app/*" element={<ProtectedBoundary><Suspense fallback={loading}>{unifiedDev&&location.pathname!=="/app/settings"?<UnifiedWorkspace/>:<ProtectedPages preferences={preferences} onPreferences={onPreferences}/>}</Suspense></ProtectedBoundary>}/>
    {unifiedDev&&<Route path="/rewrite/copilot.html" element={<Navigate replace to="/app"/>}/>}
    <Route path="/index.html" element={<Navigate replace to={"/"+location.search+location.hash}/>}/>
    <Route path="/devui/*" element={<Navigate replace to={(location.pathname.slice(6)||"/")+location.search+location.hash}/>}/>
    <Route path="/organizations/*" element={<Navigate replace to={"/app"+location.pathname+location.search+location.hash}/>}/>
    <Route path="/identity" element={<Navigate replace to="/app/account"/>}/>
    <Route path="*" element={publicElement}/>
   </Routes>}
 </div>;
}
function Root(){
 const [preferences,setPreferences]=useState<Preferences>(()=>{try{return localStorage.getItem(preferenceKey(account))?readPreferences(localStorage,account):{...defaults,theme:"light"};}catch{return {...defaults,theme:"light"};}});
 useEffect(()=>{
   const media=window.matchMedia("(prefers-color-scheme: dark)");
   const sync=()=>{const dark=preferences.theme==="dark"||(preferences.theme==="system"&&media.matches);document.body.setAttribute("arco-theme",dark?"dark":"light");document.body.classList.add("ovg-arco-theme");document.documentElement.style.colorScheme=dark?"dark":"light";};
   applyPreferences(document.documentElement,preferences);sync();media.addEventListener("change",sync);try{writePreferences(localStorage,account,preferences);}catch{}
   return()=>media.removeEventListener("change",sync);
 },[preferences]);
 return <ConfigProvider locale={preferences.locale==="vi"?viVN:enUS} size="default"><SessionProvider><RoutedApp preferences={preferences} onPreferences={setPreferences}/></SessionProvider></ConfigProvider>;
}
createRoot(document.getElementById("root")!).render(<StrictMode><BrowserRouter><Root/></BrowserRouter></StrictMode>);
