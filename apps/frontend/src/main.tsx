import {lazy, StrictMode, Suspense, useEffect, useState, useSyncExternalStore, type ReactNode} from "react";
import {createRoot} from "react-dom/client";
import {ConfigProvider} from "@openvietgis/ui-react/arco";
import {WorkbenchPanelBoundary} from "@openvietgis/ui-react/panel-boundary";
import {enUS, viVN} from "@openvietgis/ui-react/arco-theme";
import {useUITheme} from "./theme";
import {googleReturnPath} from "./account-api";
import {GoogleReturn} from "./GoogleReturn";
import {isRecoveryPath, RecoveryPage} from "./RecoveryPage";
import "../../../packages/design-tokens/generated/arco-foundations.css";
import "./styles.css";
import LandingPage from "./LandingPage";
import {useAccountSession} from "./AccountActions";
import {handoffReturn, handoffRoute, isInvitationFragment, openPath, readWorkspace} from "./workspace-route";
import {captureQgisRequest} from "./features/collaboration/connectors/handoff-protocol";
import {observeOnlineActor} from "../../web-next/src/workbenches/features/offline/offline-store";
import type {Preferences} from "@openvietgis/ui-react/preferences/model";

const LegacyWorkspace=lazy(()=>import("../../frontend-lab/src/LegacyRestoreWorkspace"));
const Invitation = lazy(() => import("./features/collaboration/handoffs").then(m => ({default: m.InvitationEntry})));
const Native = lazy(() => import("./features/collaboration/handoffs").then(m => ({default: m.NativeEntry})));
const Qgis = lazy(() => import("./features/collaboration/connectors").then(m => ({default: m.QgisHandoff})));
const Field = lazy(() => import("./features/collaboration/field-entry").then(m => ({default: m.FieldEntry})));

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
function subscribe(listener: () => void) {
  window.addEventListener("popstate", listener);
  return () => window.removeEventListener("popstate", listener);
}

function WebEntry({settings, changeSettings}: {settings: Preferences; changeSettings: (patch: Partial<Preferences>) => void}) {
  const account = useAccountSession();
  const url = useSyncExternalStore(subscribe, currentUrl);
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
    if (activeId || kind === "guest") observeOnlineActor(activeId);
  }, [activeId, kind]);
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
  if (handoff?.kind === "field") return <HandoffFrame key={url} lang={lang} waiting={waiting}><Field {...handoff} lang={lang}/></HandoffFrame>;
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
  return <LandingPage account={account} preferences={settings} onPreferences={changeSettings} />;
}

function Home() {
  const {settings, changeSettings} = useUITheme("landing", true);
  const pathname = window.location.pathname;
  return (
    <ConfigProvider locale={settings.locale === "vi" ? viVN : enUS}>
      {pathname === googleReturnPath ? <GoogleReturn lang={settings.locale} /> :
        isRecoveryPath(pathname) ? <RecoveryPage lang={settings.locale} /> :
        readWorkspace(pathname) && !handoffRoute(currentUrl()) ?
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
  createRoot(document.getElementById("root")!).render(<StrictMode><Home /></StrictMode>);
}
void start();
