import {isPublicPath} from "./public-site/release";
// Preserve entry precedence independently of the heavyweight application graph.
export type EntryRoute = "mobileConsent" | "mobileCallback" | "desktopConsent" | "desktopCallback" | "offline" | "qgis" | "auth" | "marketplace" | "developer" | "public" | "workspace";
export function entryRoute(pathname: string, search: string): EntryRoute {
  const path = pathname.replace(/^\/devui(?=\/)/, "");
  if (path === "/mobile/authorize") return "mobileConsent";
  if (path === "/mobile/callback") return "mobileCallback";
  if (path === "/desktop/authorize") return "desktopConsent";
  if (path === "/desktop/callback") return "desktopCallback";
  if (/^\/offline-field\/[^/]+\/[^/]+\/?$/.test(path)) return "offline";
  const params = new URLSearchParams(search);
  if (params.get("qgis_connect") === "1") return "qgis";
  if (params.get("auth_complete") === "1") return "auth";
  if (params.get("marketplace") === "1") return "marketplace";
  if (params.get("developer") === "1") return "developer";
  if (isPublicPath(path)) return "public";
  return "workspace";
}

// Native packaged origins match the Rust Host allowlist. Never let a packaged
// window fall through to the public website, even if Vite was built without
// the desktop flag or the IPC bridge fails to initialize.
export function desktopEntry(location: Pick<URL,"protocol"|"hostname"|"port"|"username"|"password">,desktopBuild=false):boolean {
  if(desktopBuild)return true;
  if(location.port||location.username||location.password)return false;
  return (location.protocol==="tauri:"&&location.hostname==="localhost")||
    ((location.protocol==="http:"||location.protocol==="https:")&&location.hostname==="tauri.localhost");
}

// Only the packaged host may select the detached read-only entry.
export function detachedEntry(location: Pick<URL,"protocol"|"hostname"|"port"|"username"|"password">,nativeMarker:boolean):boolean {
  return nativeMarker&&desktopEntry(location);
}

export function registerOfflineShell(route: EntryRoute): void {
  if (!import.meta.env.PROD || import.meta.env.BASE_URL !== "/" ||
      desktopEntry(new URL(window.location.href), import.meta.env.VITE_OVG_DESKTOP === "1") ||
      !window.isSecureContext || !("serviceWorker" in navigator) ||
      route === "mobileConsent" || route === "mobileCallback" ||
      route === "desktopConsent" || route === "desktopCallback") return;
  const register = () => void navigator.serviceWorker.register("/offline-shell-sw.js")
    .catch(error => console.warn("Offline shell unavailable", error));
  if (route === "offline" || document.readyState === "complete") register();
  else window.addEventListener("load", register, {once:true});
}
