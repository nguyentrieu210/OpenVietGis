import {lazy, StrictMode, Suspense, useEffect, useState, type ReactNode} from "react";
import {createBrowserRouter,RouterProvider,useLocation,Routes,Route} from "react-router-dom";
import {SessionProvider} from "../../frontend-lab/src/session";
import {desktopEntry,detachedEntry,entryRoute,registerOfflineShell} from "../../web-next/src/entry-route";
import {createRoot} from "react-dom/client";
import {ConfigProvider} from "@openvietgis/ui-react/arco";
import {WorkbenchPanelBoundary} from "@openvietgis/ui-react/panel-boundary";
import {enUS, viVN} from "@openvietgis/ui-react/arco-theme";
import {useUITheme} from "@openvietgis/ui-react/preferences/theme";
import {googleReturnPath} from "./account-api";
import {GoogleReturn} from "./GoogleReturn";
import {isRecoveryPath, RecoveryPage} from "./RecoveryPage";
import "../../../packages/design-tokens/generated/arco-foundations.css";
import "./styles.css";
const LandingPage=lazy(()=>import("./LandingPage"));
import {useAccountSession} from "./AccountActions";
import {bindApplicationNavigation, handoffReturn, handoffRoute, isInvitationFragment, openPath, readWorkspace} from "./workspace-route";
import {captureQgisRequest} from "./features/collaboration/connectors/handoff-protocol";
import type {Preferences} from "@openvietgis/ui-react/preferences/model";

const Compat=lazy(()=>import("../../frontend-lab/src/CompatibilityRoutes").then(m=>({default:m.CompatibilityWebApplication})));
const NativeApp=lazy(()=>import("../../frontend-lab/src/CompatibilityRoutes").then(m=>({default:m.NativeApplication})));
const LegacyWorkspace=lazy(()=>import("../../frontend-lab/src/LegacyRestoreWorkspace"));
const Invitation = lazy(() => import("./features/collaboration/handoffs").then(m => ({default: m.InvitationEntry})));
const Native = lazy(() => import("./features/collaboration/handoffs").then(m => ({default: m.NativeEntry})));
const Qgis = lazy(() => import("./features/collaboration/connectors").then(m => ({default: m.QgisHandoff})));
const Offline = lazy(() => import("../../web-next/src/offline-entry"));

function QgisEntry({accountId, lang}: {accountId: string; lang: "vi" | "en"}) {
  const [request] = useState(captureQgisRequest);
  return <Qgis request={request} accountId={accountId} lang={lang}/>;
}
function HandoffFrame({lang, children, waiting}: {lang: "vi" | "en"; children: ReactNode; waiting: ReactNode}) {
  return <WorkbenchPanelBoundary renderFallback={() => <main className="lab-loading" role="alert">
    <button onClick={() => location.reload()}>{lang === "vi" ? "Tải lại trang bàn giao" : "Reload handoff"}</button>
  </main>}><Suspense fallback={waiting}>{children}</Suspense></WorkbenchPanelBoundary>;
}
const currentUrl = () => location.pathname + location.search;
function WebEntry({settings, changeSettings}: {settings: Preferences; changeSettings: (patch: Partial<Preferences>) => void}) {
  const account = useAccountSession();
  const route=useLocation();
  const url=route.pathname+route.search;
  const path = url.split("?", 1)[0];
  const handoff = handoffRoute(url);
  const workspace = readWorkspace(path);
  const authPage = path === "/login" || path === "/register";
  const kind = account.session.kind;
  const lang = settings.locale;
  const activeId = account.session.kind === "signed-in" ? account.session.id : null;
  const secure = location.protocol === "https:" && window.isSecureContext && window.top === window.self;
  const protectedPath = workspace?.path ?? (secure && handoff?.kind !== "field" ? handoffReturn(url) : null);
  useEffect(() => {
    if (protectedPath && kind === "guest") openPath("/login?next=" + encodeURIComponent(protectedPath), true);
    else if (kind === "signed-in" && (location.pathname === "/login" || location.pathname === "/register")) {
      location.replace(handoffReturn(new URLSearchParams(location.search).get("next")) ?? "/workbench");
    } else if (kind === "signed-in" && workspace && !handoff) {
      location.replace(workspace.path);
    }
  }, [kind, url, protectedPath]);
  const waiting = <main className="lab-loading" role="status">{lang === "vi" ? "Đang mở không gian làm việc…" : "Opening workspace…"}</main>;
  if (handoff?.kind === "callback") return <main className="lab-loading" role="status">
    {lang === "vi" ? "Ứng dụng chưa nhận được liên kết xác thực. Hãy bắt đầu lại từ ứng dụng." : "The application did not receive its sign-in link. Restart sign-in from the application."}
  </main>;
  if (handoff && (!secure || handoff.kind === "invalid")) return <main className="lab-loading" role="alert">
    {lang === "vi" ? "Liên kết bàn giao không hợp lệ. Mở lại từ ứng dụng qua HTTPS." : "Invalid handoff. Reopen the HTTPS link from the application."}
  </main>;

  if (activeId && handoff) {
    const key = activeId + ":" + url;
    return <HandoffFrame key={key} lang={lang} waiting={waiting}>
      {handoff.kind === "native" && <Native key={key} request={handoff.request} accountId={activeId} lang={lang}/>}
      {handoff.kind === "qgis" && <QgisEntry key={key} accountId={activeId} lang={lang}/>}
      {handoff.kind === "invitation" && <Invitation key={key} accountId={activeId} lang={lang} switchAccount={account.signOut}/>}
    </HandoffFrame>;
  }
  if (activeId && workspace) return waiting;
  if (protectedPath || (authPage && activeId)) return kind === "unavailable"
    ? <main className="lab-loading"><button onClick={() => void account.refresh()}>{lang === "vi" ? "Thử lại kết nối" : "Retry connection"}</button></main>
    : waiting;
  return <Suspense fallback={waiting}><LandingPage account={account} preferences={settings} onPreferences={changeSettings}/></Suspense>;
}

function Home({workspace,compat,native,detached}:{workspace:boolean;compat:boolean;native:boolean;detached:boolean}) {
  const {settings, changeSettings} = useUITheme("landing", true);
  const route=useLocation(),pathname=route.pathname;
  const handoff=handoffRoute(pathname+route.search);
  const field=handoff?.kind==="field";
  const secureField=field&&window.top===window.self&&window.isSecureContext&&location.protocol==="https:";
  const waiting=<main className="lab-loading" role="status">OpenVietGIS…</main>;
  return (
    <ConfigProvider locale={settings.locale === "vi" ? viVN : enUS}>
      {native?<Suspense fallback={<main className="lab-loading" role="status">OpenVietGIS…</main>}><NativeApp detached={detached}/></Suspense>:
        compat?<Suspense fallback={<main className="lab-loading" role="status">OpenVietGIS…</main>}><Compat/></Suspense>:
        pathname === googleReturnPath ? <GoogleReturn lang={settings.locale} /> :
        isRecoveryPath(pathname) ? <RecoveryPage lang={settings.locale} /> :
        field ? (secureField?<HandoffFrame key={pathname} lang={settings.locale} waiting={waiting}><Routes><Route path="/offline-field/:organizationId/:projectId" element={<Offline/>}/></Routes></HandoffFrame>:<main className="lab-loading" role="alert">Liên kết ngoại tuyến yêu cầu HTTPS trong cửa sổ chính.</main>) :
        workspace ?
          <Suspense fallback={<main className="lab-loading" role="status">OpenVietGIS…</main>}><LegacyWorkspace preferences={settings} onPreferences={changeSettings}/></Suspense> :
        <WebEntry settings={settings} changeSettings={changeSettings} />}
    </ConfigProvider>
  );
}

async function start() {
  // Capture only the initial tab handoff before a guest can be sent to /login.
  // Native one-use codes and invitation secrets must never be copied into next.
  const entry = handoffRoute(currentUrl());
  if (entry?.kind === "callback") history.replaceState(null, "", location.pathname);
  else if (entry?.kind === "qgis") {
    if (!captureQgisRequest()) history.replaceState(null, "", "/app?qgis_connect=invalid");
  }
  else if (isInvitationFragment(location.pathname, location.hash)) {
    const params = new URLSearchParams(location.hash.slice(1));
    let valid = false;
    try {
      const {readInvitation, clearInvitation} = await import("../../web-next/src/InviteFlow");
      if (window.top === window.self && window.isSecureContext && location.protocol === "https:" &&
          params.size === 3 && ["organization_id","invitation_id","secret"].every(k => params.getAll(k).length === 1)) valid = !!readInvitation();
      else clearInvitation();
    } catch { /* Missing storage or UI chunk: discard the secret and show a terminal error. */ }
    history.replaceState(null, "", valid ? "/app?invitation=1" : "/app?invitation=invalid");
  }
  const url=new URL(window.location.href);
  const marker=(window as Window & {__OVG_NATIVE_DETACHED__?:boolean}).__OVG_NATIVE_DETACHED__===true;
  const detached=detachedEntry(url,marker),native=detached||desktopEntry(url,import.meta.env.VITE_OVG_DESKTOP==="1");
  const route=entryRoute(url.pathname,url.search);
  const workspace=!!readWorkspace(url.pathname)&&!handoffRoute(currentUrl());
  const compat=!native&&!handoffRoute(currentUrl())&&(url.pathname==="/auth/callback"||route==="auth"||route==="developer"||route==="marketplace"||/^\/(?:devui|rewrite|organizations)(?:\/|$)/.test(url.pathname)||url.pathname==="/identity"||/^\/app\/projects\/[^/]+$/.test(url.pathname));
  if(native)document.body.classList.add("ovg-arco-theme");
  else if(import.meta.env.VITE_OVG_PREVIEW!=="1")registerOfflineShell(route);
  const router=createBrowserRouter([{path:"*",element:<StrictMode><SessionProvider><Home workspace={workspace&&!compat} compat={compat} native={native} detached={detached}/></SessionProvider></StrictMode>}]);
  bindApplicationNavigation((path,replace)=>{void router.navigate(path,{replace});});
  createRoot(document.getElementById("root")!).render(<RouterProvider router={router}/>);
}
void start();
