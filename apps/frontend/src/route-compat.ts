import type {WorkbenchId} from "./workbench-contract";
const workspaceRoutePattern=/^\/(?:app\/)?organizations\/([^/]+)(?:\/projects\/([^/]+)(?:\/([^/]+))?)?(?:\/|$)/;
const tools:Record<string,WorkbenchId>={catalog:"spatial",transfers:"transfers",editing:"editing",queries:"queries",processing:"processing",cartography:"cartography","platform-hub":"ops",cad:"cad",external:"external",collab:"collab"};
export function readWorkspaceRoute(path:string){
 const clean=path.replace(/^\/devui(?=\/)/,"");
 const match=workspaceRoutePattern.exec(clean);
 if(!match)return {org:"",project:"",tool:null as WorkbenchId|null,account:clean==="/identity"||clean==="/app/account"};
 try{return {org:decodeURIComponent(match[1]!),project:match[2]?decodeURIComponent(match[2]):"",tool:Object.hasOwn(tools,match[3]??"")?tools[match[3]!]!:null,account:false}}catch{return {org:"",project:"",tool:null,account:false}}
}
// Keep the frozen E17 route object contract intact. Map entry is a separate predicate.
export function isWorkspaceMapRoute(path:string):boolean {
 const match=workspaceRoutePattern.exec(path.replace(/^\/devui(?=\/)/,""));
 const route=readWorkspaceRoute(path);
 return !!route.org&&!!route.project&&(match?.[3]==="spatial"||match?.[3]==="map");
}
const initialPath=typeof location==="undefined"?"/":location.pathname;
export const initialWorkspaceRoute=readWorkspaceRoute(initialPath);
export const initialWorkspaceMap=isWorkspaceMapRoute(initialPath);

// Resolve the current path, not a snapshot taken before login or navigation.
export function workspaceEntryPath(path:string):string {
 if(path==="/rewrite/copilot.html")return path;
 if(path.startsWith("/devui/"))return "/devui/";
 if(path==="/app"||path.startsWith("/app/")||readWorkspaceRoute(path).org)return path;
 return "/app";
}

// Explicit URL scope must fail closed; resume preferences are only fallbacks
// for an unscoped entry, never for a missing or unauthorized explicit ID.
export function selectWorkspaceId(explicit:string,eligible:readonly string[],preferences:readonly (string|undefined)[]):string {
 if(explicit)return eligible.includes(explicit)?explicit:"";
 return preferences.find((id):id is string=>!!id&&eligible.includes(id))??eligible[0]??"";
}

const projectReferenceUuid = /^[a-f\d]{8}(?:-[a-f\d]{4}){3}-[a-f\d]{12}$/i;

export function erpSurveyLink(
 origin: string | undefined,
 organizationId: string,
 projectId: string,
 authorizedCatalog: {organization_id: string; project_id: string} | null
): string | null {
 if (!origin || !authorizedCatalog) return null;
 if (authorizedCatalog.organization_id !== organizationId || authorizedCatalog.project_id !== projectId) return null;
 if (!projectReferenceUuid.test(organizationId) || !projectReferenceUuid.test(projectId)) return null;

 let destination: URL;
 try {
  destination = new URL(origin);
 } catch {
  return null;
 }
 if (destination.protocol !== "https:" || (origin !== destination.origin && origin !== `${destination.origin}/`)) return null;

 destination.searchParams.set("ovg_org", organizationId);
 destination.searchParams.set("ovg_project", projectId);
 return destination.href;
}
