import {parseNativeConsent, type NativeConsent} from "../../web-next/src/native-consent.ts";

const uuid = "[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}";
const projectRoute = new RegExp("^/app/organizations/(" + uuid + ")/projects/(" + uuid + ")(?:/(?:spatial|map|catalog|transfers|editing|queries|processing|cartography|platform-hub|cad|external|collab))?/?$", "i");
const catalogRoute = new RegExp("^/app/organizations/(" + uuid + ")(?:/projects)?/?$", "i");
const workspaceEntries=new Set(["/workbench","/app","/app/home","/app/projects","/app/organizations","/app/settings","/app/account","/app/admin"]);
const fieldRoute = new RegExp("^/offline-field/(" + uuid + ")/(" + uuid + ")/?$", "i");

type Handoff =
  | {kind: "qgis" | "invitation" | "invalid"}
  | {kind: "native"; request: NativeConsent}
  | {kind: "callback"; target: "mobile" | "desktop"}
  | {kind: "field"; org: string; project: string};

export function handoffRoute(url: string): Handoff | null {
  const path = url.split("?", 1)[0];
  if (url === "/app?qgis_connect=1") return {kind: "qgis"};
  if (url === "/app?invitation=1") return {kind: "invitation"};
  if (url === "/app?invitation=invalid") return {kind: "invalid"};
  if (path === "/app") {
    const params = new URLSearchParams(url.slice(path.length));
    if (params.has("qgis_connect") || params.has("invitation")) return {kind: "invalid"};
  }
  if (path === "/desktop/callback" || path === "/mobile/callback") {
    return {kind: "callback", target: path === "/desktop/callback" ? "desktop" : "mobile"};
  }
  if (path === "/desktop/authorize" || path === "/mobile/authorize") {
    try {
      const target = path === "/desktop/authorize" ? "desktop" : "mobile";
      return {kind: "native", request: parseNativeConsent(target, url.slice(path.length))};
    } catch { return {kind: "invalid"}; }
  }
  const field = fieldRoute.exec(url);
  if (field) return {kind: "field", org: field[1], project: field[2]};
  if (path.startsWith("/offline-field/")) return {kind: "invalid"};
  return null;
}

export function isInvitationFragment(path: string, hash: string) {
  const params = new URLSearchParams(hash.slice(1));
  return ["/", "/app", "/workbench", "/rewrite/"].includes(path) &&
    (params.has("invitation_id") || params.has("secret"));
}

/** Only reviewed app entry paths may be returned to. Secrets stay out of next. */
export function handoffReturn(url: string | null) {
  if (!url || url.length > 2048 || /[#\\\s]/.test(url)) return null;
  const entry = handoffRoute(url);
  if(entry)return entry.kind !== "callback" && entry.kind !== "invalid" ? url : null;
  const [path,query]=url.split("?",2);
  if(readWorkspace(path)&&!query)return url;
  return null;
}

export function readWorkspace(path: string | null) {
  if (!path) return null;
  if (workspaceEntries.has(path.replace(/\/$/,""))) return {path, org: "", project: ""};
  const match = projectRoute.exec(path);
  if(match)return {path,org:match[1],project:match[2]};
  const catalog=catalogRoute.exec(path);
  return catalog?{path,org:catalog[1],project:""}:null;
}

let navigation:((path:string,replace:boolean)=>void)|undefined;
export function bindApplicationNavigation(run:(path:string,replace:boolean)=>void){navigation=run;}
export function openPath(path: string, replace = false) {
  if (location.pathname + location.search === path) return;
  if(navigation){navigation(path,replace);return;}
  if (replace) history.replaceState(history.state, "", path);
  else history.pushState({...history.state,idx:(history.state?.idx??0)+1}, "", path);
  window.dispatchEvent(new PopStateEvent("popstate",{state:history.state}));
}

export function projectPath(org: string, project: string) {
  return "/app/organizations/" + encodeURIComponent(org) + "/projects/" + encodeURIComponent(project) + "/spatial";
}
