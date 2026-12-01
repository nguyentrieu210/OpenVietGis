import React, {lazy, Suspense} from "react";
import {createRoot} from "react-dom/client";
import {resolveFrontendRuntime} from "./host/frontend-runtime";
import {FrontendRuntimeProvider} from "./host/frontend-context";
import "./style.css";
import "./design-system.css";

const Workspace = lazy(() => import("./SessionEntry").then(m => ({default:m.LiveApp})));
const Offline = lazy(() => import("./offline-entry"));
const Auth = lazy(() => import("./Landing").then(m => ({default: m.AuthComplete})));
const Qgis = lazy(() => import("./QgisConnectPage").then(m => ({default: m.QgisConnectPage})));
const Publisher = lazy(() => import("./plugins/PublisherPortal").then(m => ({default: m.PublisherPortal})));
const MobileConsent = lazy(() => import('./MobileConsentPage').then(m=>({default:m.MobileConsentPage})));
const MobileCallback = lazy(() => import('./MobileConsentPage').then(m=>({default:m.MobileCallbackPage})));
const DesktopConsent = lazy(() => import("./MobileConsentPage").then(m=>({default:m.DesktopConsentPage})));
const DesktopCallback = lazy(() => import("./MobileConsentPage").then(m=>({default:m.DesktopCallbackPage})));
const routes = {mobileConsent:MobileConsent,mobileCallback:MobileCallback,desktopConsent:DesktopConsent,desktopCallback:DesktopCallback,public: Workspace, workspace: Workspace, offline: Offline, auth: Auth, marketplace: Workspace, qgis: Qgis, developer: Publisher};
const runtime=resolveFrontendRuntime(new URL(location.href),{
 desktopBuild:import.meta.env.VITE_OVG_DESKTOP==="1",
 detachedMarker:Boolean((window as Window & {__OVG_NATIVE_DETACHED__?:boolean}).__OVG_NATIVE_DETACHED__),
});
const route=runtime.route;
const Detached=runtime.view==="detached"?lazy(()=>import("./desktop/DesktopDetachedEntry")):null;
const Desktop=runtime.view==="desktop"?lazy(()=>import("./desktop/DesktopEntry")):null;
if (!Detached && !Desktop && route === "marketplace") history.replaceState(history.state,"","/plugins"+location.hash);
const Page = Detached ?? Desktop ?? routes[route];
if (!Detached && !Desktop && route !== "mobileConsent" && route !== "mobileCallback" && route !== "desktopConsent" && route !== "desktopCallback" && import.meta.env.PROD && import.meta.env.BASE_URL === "/" && "serviceWorker" in navigator && window.isSecureContext) {
  const register = () => void navigator.serviceWorker.register("/offline-shell-sw.js").catch(error => console.warn("Offline shell unavailable", error));
  // Offline users explicitly need readiness; other routes should not contend with
  // their critical entry request. Registration remains automatic after page load.
  if (route === "offline" || document.readyState === "complete") register();
  else window.addEventListener("load", register, {once:true});
}
createRoot(document.getElementById("root")!).render(
  <FrontendRuntimeProvider runtime={runtime}><Suspense fallback={<p role="status" style={{padding:24}}>Đang mở OpenVietGIS…</p>}><Page/></Suspense></FrontendRuntimeProvider>
);
