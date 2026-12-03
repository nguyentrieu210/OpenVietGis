import {StrictMode,Suspense,lazy,useEffect,useLayoutEffect,type MouseEvent,type ReactNode} from "react";
import {createRoot} from "react-dom/client";
import {createBrowserRouter,RouterProvider,Navigate,Route,Routes,useLocation,useMatch,useNavigate,useParams} from "react-router-dom";
import {Alert,Button,ConfigProvider,Spin,Space} from "@openvietgis/ui-react/arco";
import {enUS,viVN} from "@openvietgis/ui-react/arco-theme";
import {type Preferences} from "@openvietgis/ui-react/preferences/model";

import {Brand} from "./Brand";
import {RouteMetadata} from "./RouteMetadata";
import {SessionProvider,useSession} from "./session";
import {finishAuthPopup,isAuthPath,legacyDevPath,publicRoutes,loginPath,isProtectedPath} from "./route-policy";
import "../../../packages/design-tokens/generated/arco-foundations.css";
import "./styles.css";
import "./pages.css";

import {entryRoute,desktopEntry,detachedEntry,registerOfflineShell} from "../../web-next/src/entry-route";
import {useUITheme} from "../../web-next/src/ui/theme";
const LandingPage=lazy(()=>import("./LandingPage"));
const Desktop=lazy(()=>import("../../web-next/src/desktop/DesktopEntry"));
const Detached=lazy(()=>import("../../web-next/src/desktop/DesktopDetachedEntry"));
const ProtectedPages=lazy(()=>import("./ProtectedPages"));
const UnifiedWorkspace=lazy(()=>import("./UnifiedWorkspace"));
const MobileConsent=lazy(()=>import("../../web-next/src/MobileConsentPage").then(m=>({default:m.MobileConsentPage})));
const MobileCallback=lazy(()=>import("../../web-next/src/MobileConsentPage").then(m=>({default:m.MobileCallbackPage})));
const DesktopConsent=lazy(()=>import("../../web-next/src/MobileConsentPage").then(m=>({default:m.DesktopConsentPage})));
const DesktopCallback=lazy(()=>import("../../web-next/src/MobileConsentPage").then(m=>({default:m.DesktopCallbackPage})));
const Qgis=lazy(()=>import("../../web-next/src/QgisConnectPage").then(m=>({default:m.QgisConnectPage})));
const Publisher=lazy(()=>import("../../web-next/src/plugins/PublisherPortal").then(m=>({default:m.PublisherPortal})));
const Offline=lazy(()=>import("../../web-next/src/offline-entry"));
const NativeStyles=lazy(()=>import("./NativeStyles"));

const AuthCallback=lazy(()=>import("./AuthFlow").then(m=>({default:m.AuthCallback})));
const loading=<div className="lab-loading"><Spin tip="OpenVietGIS"/></div>;
function InteropPage({entry}:{entry:ReturnType<typeof entryRoute>}){
 if(entry==="offline")return <Routes>
   <Route path="/offline-field/:organizationId/:projectId" element={<Offline/>}/>
   <Route path="/devui/offline-field/:organizationId/:projectId" element={<Offline/>}/>
 </Routes>;
 const pages={mobileConsent:MobileConsent,mobileCallback:MobileCallback,desktopConsent:DesktopConsent,desktopCallback:DesktopCallback,qgis:Qgis,developer:Publisher};
 if(!(entry in pages))return null;
 if(entry==="qgis"&&(!window.isSecureContext||window.location.protocol!=="https:"||window.top!==window.self)){
   return <main className="lab-auth-standalone"><Brand/><Alert type="warning" content="Mở kết nối QGIS tại địa chỉ HTTPS đã cấu hình."/></main>;
 }
 const Page=pages[entry as keyof typeof pages];
 return <><NativeStyles/><Page/></>;
}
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
 return <main className="lab-auth-standalone"><Brand/><h1>{state.status==="disabled"?"Không có quyền truy cập":"Chưa kết nối dịch vụ"}</h1><Alert type="warning" content={state.status==="disabled"?"Tài khoản bị từ chối hoặc vô hiệu hóa.": "Không xác nhận được phiên đăng nhập. Dữ liệu dự án vẫn được khóa."}/><Space wrap><Button type="primary" onClick={()=>void refresh()}>Thử lại</Button><Button onClick={()=>navigate(loginPath(location.pathname+location.search+location.hash))}>Đăng nhập</Button><Button href="/">Trang chủ</Button></Space></main>;
}
function ProjectAlias(){
 const {id}=useParams(),location=useLocation();
 const params=new URLSearchParams(location.search),org=params.get("organization");
 params.delete("organization");
 if(!org||!id)return <main className="lab-auth-standalone"><Alert type="warning" title="Thiếu phạm vi tổ chức và dự án"/><Button href="/app/projects">Chọn dự án</Button></main>;
 return <Navigate replace to={"/app/organizations/"+encodeURIComponent(org)+"/projects/"+encodeURIComponent(id)+"/spatial"+(params.size?"?"+params:"")+location.hash}/>;
}
function RoutedApp({preferences,onPreferences}:{preferences:Preferences;onPreferences:(p:Preferences)=>void}){
 const location=useLocation(),navigate=useNavigate(),{refresh}=useSession();
 const entry=location.pathname==="/auth/callback"?"auth":entryRoute(location.pathname,location.search);
 const catalog=useMatch("/app/organizations/:org/projects");
 const dashboard=!!catalog||["/app/home","/app/projects","/app/organizations","/app/settings","/app/admin"].includes(location.pathname.replace(/\/$/,""));
 const cancelled=new URLSearchParams(location.search).get("auth_cancelled")==="1";
 const inviteParams=new URLSearchParams(location.hash.slice(1));
 const invitePending=(inviteParams.has("secret")||inviteParams.has("invitation_id"));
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
 const workspaceSurface=isProtectedPath(location.pathname)&&!dashboard||nativePage||location.pathname==="/app/admin";
 // The prior Workbench CSS is still needed by its reusable domain components.
 // In source-dev only, isolate their Vite styles from the Arco public pages.
 useLayoutEffect(()=>{
  if(!import.meta.env.DEV)return;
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
 useEffect(()=>{if(window.top===window.self&&(entry==="workspace"||entry==="public")&&!cancelled)void refresh();},[entry,cancelled,refresh]);
 useEffect(()=>{if(cancelled)finishAuthPopup("cancelled");},[cancelled]);
 // Retain accessible native anchor behavior for external URLs, new tabs and downloads.
 const handleLink=(event:MouseEvent<HTMLDivElement>)=>{
   if(event.defaultPrevented||event.button!==0||event.metaKey||event.ctrlKey||event.shiftKey||event.altKey)return;
   const a=(event.target as Element).closest<HTMLAnchorElement>("a[href]");
   if(!a||a.hasAttribute("download")||(a.target&&a.target!=="_self"))return;
   const url=new URL(a.href,window.location.href);
   if(url.origin!==window.location.origin||url.pathname.startsWith("/api/")||url.pathname.startsWith("/brand/")||url.pathname.startsWith("/src/")||url.pathname.startsWith("/assets/")||url.pathname==="/popout.html"||url.pathname.startsWith("/ovg084/"))return;
   const path=url.pathname+url.search+url.hash;
   if(url.pathname===location.pathname&&url.search===location.search&&url.hash&&!isProtectedPath(location.pathname))return;
   event.preventDefault();

   navigate(path,{state:isAuthPath(url.pathname)?{publicFrom:publicRoutes.some(p=>p===location.pathname)?location.pathname:"/"}:undefined});
 };
 const publicElement=<Suspense fallback={loading}><LandingPage preferences={preferences} onPreferences={onPreferences} onOpenWorkspace={()=>navigate("/app")}/></Suspense>;
 return <div className="ovg-arco-theme" data-router-owner="spec084" onClick={handleLink}>
  <RouteScroll/>
  <RouteMetadata locale={lang} publicPage={!cancelled&&!invitePending&&(entry==="public"||entry==="workspace")}/>

  {invitePending?loading:cancelled?<main className="lab-auth-standalone"><Brand/><h1>{lang==="vi"?"Đã hủy đăng nhập":"Sign-in cancelled"}</h1><Alert type="info" content={lang==="vi"?"Bạn có thể đăng nhập lại khi sẵn sàng.":"You can sign in again when ready."}/><Space><Button type="primary" href="/login">{lang==="vi"?"Đăng nhập lại":"Try again"}</Button><Button href="/">{lang==="vi"?"Trang chủ":"Home"}</Button></Space></main>:
   entry==="auth"?<Suspense fallback={loading}><AuthCallback lang={lang}/></Suspense>:
   entry==="marketplace"?<Navigate replace to={"/plugins"+location.hash}/>:
   nativePage?<Suspense fallback={loading}><InteropPage entry={entry}/></Suspense>:

   <Routes>
    {publicRoutes.map(path=><Route key={path} path={path} element={publicElement}/>)}
    {["/login","/register","/forgot-password"].map(path=><Route key={path} path={path} element={publicElement}/>)}
    <Route path="/preview" element={<Navigate replace to={"/app"+location.search+location.hash}/>}/>
    <Route path="/app/projects/:id" element={<ProtectedBoundary><ProjectAlias/></ProtectedBoundary>}/>
    <Route path="/app/*" element={<ProtectedBoundary><Suspense fallback={loading}>{dashboard?<ProtectedPages preferences={preferences} onPreferences={onPreferences}/>:<UnifiedWorkspace/>}</Suspense></ProtectedBoundary>}/>
    <Route path="/rewrite" element={<Navigate replace to={"/app"+location.search+location.hash}/>}/>
    <Route path="/rewrite/copilot.html" element={<Navigate replace to={"/app"+location.search+location.hash}/>}/>
    <Route path="/index.html" element={<Navigate replace to={"/"+location.search+location.hash}/>}/>
    <Route path="/devui/*" element={<Navigate replace to={legacyDevPath(location.pathname,location.search,location.hash)}/>}/>
    <Route path="/organizations/*" element={<Navigate replace to={"/app"+location.pathname+location.search+location.hash}/>}/>
    <Route path="/identity" element={<Navigate replace to="/app/account"/>}/>
    <Route path="*" element={<main className="lab-auth-standalone"><Brand/><h1>Không tìm thấy trang</h1><Button href="/">Trang chủ</Button></main>}/>
   </Routes>}
 </div>;
}
function WebApplication(){
 const {state}=useSession();
 const {settings,changeSettings}=useUITheme(state.account?.id??"frontend-lab",true);
 return <ConfigProvider locale={settings.locale==="vi"?viVN:enUS} size="default"><RoutedApp preferences={settings} onPreferences={changeSettings}/></ConfigProvider>;
}
const url=new URL(window.location.href);
const nativeMarker=(window as Window & {__OVG_NATIVE_DETACHED__?:boolean}).__OVG_NATIVE_DETACHED__===true;
const RootPage=detachedEntry(url,nativeMarker)?Detached:desktopEntry(url,import.meta.env.VITE_OVG_DESKTOP==="1")?Desktop:null;
if(RootPage)document.body.classList.add("ovg-arco-theme");
else registerOfflineShell(entryRoute(url.pathname,url.search));
const router=createBrowserRouter([{path:"*",element:RootPage?
 <ConfigProvider locale={viVN}><Suspense fallback={loading}><NativeStyles/><RootPage/></Suspense></ConfigProvider>:
 <StrictMode><SessionProvider><WebApplication/></SessionProvider></StrictMode>}]);
createRoot(document.getElementById("root")!).render(<RouterProvider router={router}/>);
