import {executeHostCommand} from "@openvietgis/ui-react/commands/discovery";
import {useGeometryEditController} from "@openvietgis/spatial-workspace/use-geometry-edit-controller";
import {ReadLifetime} from "./platform/read-lifecycle";
import {attachSpacePanController} from "../../../packages/spatial-workspace/src/space-pan";
import {WorkbenchHeaderAction} from "@openvietgis/ui-react/workbench/frame";
import {IconLink,IconLayout,IconList,IconTool,IconFullscreen,IconFullscreenExit,IconScan,IconApps,IconRobot} from "@openvietgis/ui-react/arco-icons";
import {WorkbenchStatusRegion} from "@openvietgis/ui-react/statusbar";
import {visibleModal} from "@openvietgis/ui-react";
import {observeMapSize,isLayoutResize} from "@openvietgis/spatial-workspace/map-resize";
import {beginJournal,finishJournal,journalEntries,matchJournalReceipt,type JournalCallbacks} from "./platform/transaction-journal";
import {listChangesets} from "@openvietgis/client-sdk";
import {sameEditPin,definitiveFirstRejection,type EditBody} from "./platform/edit-transaction";
import {commitVerifiedEdit} from "./platform/web";
import {readPointCheckpoint,writePointCheckpoint,clearPointCheckpoint,checkpointMatches} from "./platform/edit-recovery";
import {applyMapSelection,mapSelectionMode} from "@openvietgis/spatial-workspace/map-selection";
import {attachSelectionDrag} from "./selection-drag";
import {pluginUICommands} from "./plugins/plugin-ui-registry";
import {dataDefinedPaint} from "./symbology/data-defined-style";
import {SecondaryMapView} from "./SecondaryMapView";
import {TemporalMapView} from "./TemporalMapView";
import {SelectionSketch} from "./SelectionSketch";
import {exportSelectedGeoJSON,GEOJSON_PAGE_LIMIT} from "./selected-geojson";
import {MultiIdentify,MapTips} from "./MapInspectPanel";
import {identifyHits,type IdentifyHit} from "./identify-plan";
import {enforceExclusive,changeVisibility,equalVisibility,type VisibilityPolicy} from "./layer-visibility";
import {activePartner,partnerCommands} from "./plugins/plugin-lifecycle";
import {GeoreferenceWorkbench} from "./georeference/GeoreferenceWorkbench";
import {verifyFeaturePage,completeSnapshot} from "./platform/snapshot-guard";
import {sameKeys,selectionLayerCurrent} from "./query-selection";
import {layerRanges,layerRangeKey,renderPlan,rankMap,groupByLayer,readCamera,type LayerRange} from "./map-render-plan";
import {ruleFor,ruleLegend} from "./symbology/rule-style";
import {uiConfirm} from "./ui-dialog";
import {EXCHANGE_CRS} from "./crs-display";

import React,{lazy,Suspense,useEffect,useRef,useState,useMemo,useCallback,type FormEvent,type ReactNode} from "react";
import * as ml from "./map-surface";
import type {FeatureCollection,Geometry,Position} from "geojson";
import {renameSpatialLayer,ApiError,projectApiPath,loadCsrfToken,listMyOrganizations,listProjects,createOrganization,createProject,updateProject,updateOrganization,listOrganizationMembers,readSpatialFeatures,getSpatialFeature,executeLayerQuery,listSpatialSources,createSpatialLayer,retireSpatialLayer,listProjectActivations,registerOfficialExtension,listExtensionManifests,activateProjectExtension,getEffectivePermissions,uploadImportAsset,inspectImportAsset,confirmImport,type ImportInspectionResponse,type CurrentUser,type MyOrganization,type Project,type SpatialLayer,type SpatialFeature,type SpatialFeatureDetail,type SpatialSource} from "@openvietgis/client-sdk";
import "./live.css";
import {CoreCommandBar,CoreRibbon} from "./CoreCommandBar";
import {semanticByAlias} from "./workbench-command-aliases";
import {bindCatalogCommands,useHostCommands,commandDisabledReason} from "@openvietgis/ui-react/commands/host";
import {commandSpec} from "@openvietgis/ui-react/commands";
import {SpatialWorkspace} from "./SpatialWorkspace";
import type {SourceFeatureRef} from "./TileFeaturePanel";
import {ProcessingToolbox} from "./processing/ProcessingToolbox";

import type {RasterMethod} from "./raster/RasterWorkbench";

import {useProjectRaster} from "./raster/ProjectRaster";

import {CoreWorkbench} from "./CoreWorkbench";
import {useAdvancedEditor} from "./editing/AdvancedEditor";
import {useProfessionalTools} from "./ProfessionalTools";
import {useProfessionalTiles,tileEligible} from "./ProfessionalTiles";
import {useViewportPreview} from "./viewport-preview";
import {useCoreMapTools} from "./CoreMapTools";
import "@openvietgis/ui-react/workbench/styles/core-toolkit.css";
import {QgisTools,QgisLayerDock,QgisAttributeTable,QgisMapStatus} from "./QgisWorkspace";
import "@openvietgis/ui-react/workbench/styles/qgis-workspace.css";
import "@openvietgis/ui-react/workbench/styles/qgis-theme.css";
import {COMMENT_LAYER,LEASE_SOURCE,syncPointLabels,removePointLabels} from "./collaboration/gpu-collaboration";
import {taskPinData, TASK_PIN_LAYER, syncTaskPins} from "./collaboration/gpu-task-pins";
import {LayerLabels,categoryColor,categoryKey,matchesLayerView,snapCoordinate,snapLabel,categoriesFor,gradColor,gradClassIndex,gradLegend,type WorkspacePrefs,type LayerView} from "./LayerProperties";
import {installSymbolImages} from "./symbology/symbols";
import {symbolProperties,heatMaximum,layerDash,clusterPoints} from "./symbology/layer-symbols";
import {useWorkspacePresentation} from "./workspace-presentation";
import "./layer-properties.css";
import "@openvietgis/ui-react/workbench/styles/studio-shell.css";
import {Brand} from "./WorkbenchBrand";
import {ProjectStorageMode,ProjectWorkbenchFrame,projectModePath} from "./ProjectWorkbenchFrame";
import {isMapArea,type MapArea} from "./adaptive-workbench";
// Pulse the point a search result jumps to, so it is easy to spot among thousands of labels.
let searchFlash:{marker:ml.Marker;timer:number}|undefined;
function flashPoint(map:ml.Map,at:[number,number]){
 if(searchFlash){window.clearTimeout(searchFlash.timer);searchFlash.marker.remove();}
 const el=document.createElement("div");el.className="ovg-search-flash";el.setAttribute("aria-hidden","true");el.append(document.createElement("span"));
 const marker=new ml.Marker({element:el}).setLngLat(at).addTo(map);
 searchFlash={marker,timer:window.setTimeout(()=>{marker.remove();searchFlash=undefined},4200)};
}
import {AccountMenu} from "./AccountMenu";
import {ExternalPluginHub} from "./plugins/ExternalPluginHub";
import {AiCopilotPanel} from "./AiCopilotPanel";
import {createPortal} from "react-dom";
import {Splitter} from "@openvietgis/ui-react/workbench/splitter";
import {LivePresence,type Peer} from "./collaboration/LivePresence";
import {useFeatureLeases} from "./collaboration/useFeatureLeases";
import {MapChat} from "./collaboration/MapChat";
import {FeatureInfo} from "./FeatureInfo";
import {RelationInspector} from "./attributes/RelationInspector";
import {TeamCollaboration} from "./collaboration/TeamCollaboration";
import {TaskReminder} from "./collaboration/TaskReminder";
import {ExportDialog} from "./transfer/ExportDialog";
import {ImportLayerSelect} from "./transfer/ImportLayerSelect";
import {useProjectTasks,newTask,taskLayerId,isLate,type ProjectTask} from "./collaboration/project-tasks";
import {ArcgisPane,CsvPane,WfsPane} from "./DsmPanes";
import {HOTKEYS,FIXED_KEYS,findHotkey,hotkeysEnabled,setHotkeysEnabled} from "./hotkeys";
import {useGeometryMetrics} from "./geometry/use-geometry-metrics";
import {fmtArea,fmtLength} from "./geometry/geom-measure";
import {useDockLayout} from "@openvietgis/ui-react/workbench/chrome-preferences";
const StudioDockview=lazy(()=>import("./StudioDockview"));
const CadReferencePane=lazy(()=>import("./cad/CadReferencePane").then(m=>({default:m.CadReferencePane})));
import {preferenceKey} from "@openvietgis/ui-react/workbench/preferences";
import {parseLocator,locatorMatches,locatorLayerAllowed,matchesLocatorPin} from "./navigation/locator";
import {getSpatialLayer,searchProjectLocator,type ProjectLocatorHit} from "@openvietgis/client-sdk";
import type {NavigationIntent} from "./navigation/NavigationPanel";
import type {IsochroneAreas} from "./navigation/network-analysis";
import {placeTarget,validPoint,type Place,type Places,type Point} from "./navigation/navigation";
import {readWorkbenchLayers,WORKBENCH_EAGER_LAYER_LIMIT} from "./layer-catalog";
import {selectionScopePin} from "./attributes/table-columns";
type LocatorResult=StudioSearchResult&{kind?:"layer"|"coordinate"|"place";point?:[number,number];place?:Place;remote?:ProjectLocatorHit};
import {executeWorkspace} from "./ai-copilot/workspace-actions";
import {renderAiLayout} from "./ai-copilot/layout-export";
import {shareGeometry,partnerOverlay,type PartnerMapBridge,type PartnerOverlay,type PartnerTool} from "./plugins/partner-map-bridge";
import {listPartnerContributions,type SavedPartnerContribution} from "@openvietgis/client-sdk";
import {WorkspacePicker} from "./WorkspacePicker";
import {TeamAccess} from "./collaboration/TeamAccess";
import type {ScopeDraft} from "./AccessRules";
import "./collaboration/team-access.css";
import "@openvietgis/ui-react/workbench/styles/workspace-picker.css";
import "@openvietgis/ui-react/workbench/styles/header-status.css";
import "@openvietgis/ui-react/workbench/styles/ui-density.css";

import {InviteTeam} from "./InviteFlow";
import {readHouseQrFocus,clearHouseQrFocus} from "./HouseQrLink";
import {isWorkspaceMapRoute,readWorkspaceRoute,selectWorkspaceId} from "./route-compat";
import {resolveResumeMode} from "./workspace-resume";
import {projectAccessFlight,invalidateProjectAccess} from "./project-access-flight";
import {publishProjectAccessInvalidation,subscribeProjectAccessInvalidation} from "./project-access-sync";
import {apiClient as client} from "./platform/web";
import {lazyPanel} from "./workbenches/ui/lazy-panel";
const TerrainEngineering=lazyPanel<React.ComponentProps<typeof import("./TerrainEngineering").TerrainEngineering>>(()=>import("./TerrainEngineering").then(m=>({default:m.TerrainEngineering})));
const ProcessingModeler=lazyPanel<React.ComponentProps<typeof import("./processing/ProcessingModeler").ProcessingModeler>>(()=>import("./processing/ProcessingModeler").then(m=>({default:m.ProcessingModeler})));
const SentinelWorkbench=lazyPanel<React.ComponentProps<typeof import("./SentinelWorkbench").SentinelWorkbench>>(()=>import("./SentinelWorkbench").then(m=>({default:m.SentinelWorkbench})));
const SurveyWorkbench=lazyPanel<React.ComponentProps<typeof import("./SurveyWorkbench").SurveyWorkbench>>(()=>import("./SurveyWorkbench").then(m=>({default:m.SurveyWorkbench})));
const RasterWorkbench=lazyPanel<React.ComponentProps<typeof import("./raster/RasterWorkbench").RasterWorkbench>>(()=>import("./raster/RasterWorkbench").then(m=>({default:m.RasterWorkbench})));
const IntegrationCatalog=lazyPanel<React.ComponentProps<typeof import("./IntegrationCatalog").IntegrationCatalog>>(()=>import("./IntegrationCatalog").then(m=>({default:m.IntegrationCatalog})));
const AppMarket=lazyPanel<React.ComponentProps<typeof import("./AppMarket").AppMarket>>(()=>import("./AppMarket").then(m=>({default:m.AppMarket})));
const DeveloperPortal=lazyPanel<React.ComponentProps<typeof import("./plugins/DeveloperPortal").DeveloperPortal>>(()=>import("./plugins/DeveloperPortal").then(m=>({default:m.DeveloperPortal})));
const NavigationPanel=lazyPanel<React.ComponentProps<typeof import("./navigation/NavigationPanel").NavigationPanel>>(()=>import("./navigation/NavigationPanel").then(m=>({default:m.NavigationPanel})));
const RasterReportWorkbench=lazyPanel<React.ComponentProps<typeof import("./raster/RasterReportWorkbench").RasterReportWorkbench<Row>>>(()=>import("./raster/RasterReportWorkbench").then(m=>({default:m.RasterReportWorkbench<Row>})));
import {msg} from "./api-error-message";
const slug=(name:string)=>[name.normalize("NFD").replace(/[\u0300-\u036f]/g,"").replace(/đ/g,"d").toLowerCase().replace(/[^a-z0-9]+/g,"-").slice(0,40).replace(/^-+|-+$/g,""),crypto.randomUUID().slice(0,6)].filter(Boolean).join("-");
const colors=["#7253cc","#2879d2","#24a48c","#e6a13b","#cc6a96","#72a6a2"];
const empty:FeatureCollection={type:"FeatureCollection",features:[]};

function readResume(key:string):string{try{return localStorage.getItem(key)??""}catch{return ""}}
function writeResume(key:string,value:string){try{if(value)localStorage.setItem(key,value)}catch{/* storage unavailable */}}
export function Tenant({user,expire,preferredOrg,preferredProject,signOut,signOutEverywhere,routeNavigate,routePath,navigationGuard}:{user:CurrentUser;expire:()=>void;preferredOrg:string;preferredProject:string;signOut:()=>Promise<void>;signOutEverywhere?:()=>Promise<void>;routeNavigate?:(to:string,replace?:boolean)=>void;routePath?:string;navigationGuard?:React.RefObject<(()=>boolean)|null>}){
 const [initialWorkspaceRoute]=useState(()=>readWorkspaceRoute(location.pathname));
 const go=(to:string,replace=false)=>{if(routeNavigate)routeNavigate(to,replace);else if(replace)history.replaceState(null,"",to);else history.pushState(null,"",to);};
 const [orgs,setOrgs]=useState<MyOrganization[]>([]),[projects,setProjects]=useState<Project[]>([]),[org,setOrg]=useState(""),[project,setProject]=useState(""),[dialog,setDialog]=useState<"org"|"project"|"team"|"developer"|"integrations"|"delete-project"|"delete-org"|null>(null),[name,setName]=useState(""),[members,setMembers]=useState<Awaited<ReturnType<typeof listOrganizationMembers>>>([]),[busy,setBusy]=useState(false),[error,setError]=useState("");
 const fail=(e:unknown)=>{if(e instanceof ApiError&&e.status===401)expire();setError(msg(e))};
 // First load: one loading screen instead of an empty org/project picker.
 const [boot,setBoot]=useState({orgs:false,projectsOf:""});
 const resumeKey="ovg:resume:v1:"+user.id;
 const workspacePath=(organizationId:string,projectId?:string)=>"/app/organizations/"+encodeURIComponent(organizationId)+"/projects"+(projectId?"/"+encodeURIComponent(projectId)+"/spatial":"");
 const navigateWorkspace=(organizationId:string,projectId?:string)=>go(workspacePath(organizationId,projectId));
 const ownGuard=useRef<(()=>boolean)|null>(null);
 const leaveProject=navigationGuard??ownGuard;
 const [pickingProject,setPickingProject]=useState(false);
 const selectWorkspace=(organizationId:string,projectId="")=>{
   if(organizationId===org&&projectId===project)return;
   if(navigationGuard){navigateWorkspace(organizationId,projectId);return;}
   if(leaveProject.current&&!leaveProject.current())return;
   navigateWorkspace(organizationId,projectId);setOrg(organizationId);setProject(projectId);
 };
 const previewProjects=useCallback(async(id:string)=>(await listProjects(client,id)).filter(p=>p.organization_id===id&&p.status==="active"),[]);
 useEffect(()=>{
   const restore=()=>{
     const route=readWorkspaceRoute(routePath??location.pathname);
     if(!route.org)return;
     const eligible=orgs.some(o=>o.id===route.org&&(!o.status||o.status==="active"));
     setOrg(eligible?route.org:"");
     setProject(eligible?route.project:"");
   };
   if(routePath!==undefined){if(boot.orgs)restore();return;}
   window.addEventListener("popstate",restore);
   return()=>window.removeEventListener("popstate",restore);
 },[routePath,boot.orgs,orgs]);
 useEffect(()=>{let alive=true;listMyOrganizations(client).then(v=>{if(alive){setOrgs(v);setOrg(selectWorkspaceId(readWorkspaceRoute(location.pathname).org,v.filter(x=>!x.status||x.status==="active").map(x=>x.id),[readHouseQrFocus()?.organizationId,preferredOrg,readResume(resumeKey+":org")]))}}).catch(fail).finally(()=>{if(alive)setBoot(b=>({...b,orgs:true}))});return()=>{alive=false}},[]);
 useEffect(()=>{setProjects([]);setProject("");setDialog(null);if(!org)return;let alive=true;listProjects(client,org).then(v=>{if(alive){setProjects(v);const route=readWorkspaceRoute(location.pathname);setProject(selectWorkspaceId(route.org===org?route.project:"",v.filter(x=>x.organization_id===org&&x.status==="active").map(x=>x.id),[readHouseQrFocus()?.projectId,preferredProject,readResume(resumeKey+":"+org+":project")]))}}).catch(fail).finally(()=>{if(alive)setBoot(b=>({...b,projectsOf:org}))});return()=>{alive=false}},[org]);
 useEffect(()=>{if(orgs.some(o=>o.id===org&&(!o.status||o.status==="active")))writeResume(resumeKey+":org",org)},[resumeKey,org,orgs]);
 useEffect(()=>{if(projects.some(p=>p.id===project&&p.organization_id===org&&p.status==="active"))writeResume(resumeKey+":"+org+":project",project)},[resumeKey,org,project,projects]);
 const doCreate=async(e:FormEvent)=>{e.preventDefault();if(!name.trim()||busy)return;setBusy(true);setError("");try{await loadCsrfToken(client);if(dialog==="org"){const r=await createOrganization(client,{name:name.trim(),slug:slug(name)});setOrgs(await listMyOrganizations(client));if(!navigationGuard)setOrg(r.organization.id);navigateWorkspace(r.organization.id)}else if(dialog==="project"){const r=await createProject(client,org,{name:name.trim(),slug:slug(name)});setProjects(await listProjects(client,org));if(!navigationGuard)setProject(r.id);navigateWorkspace(org,r.id)}setDialog(null);setName("")}catch(e){fail(e)}finally{setBusy(false)}};
 // Spec 055: soft delete (status "deleted") after typing the exact name; the server re-checks project.delete / organization.delete.
 const role=orgs.find(o=>o.id===org)?.role??"",deleting=dialog==="delete-project"?projects.find(p=>p.id===project)?.name??"":dialog==="delete-org"?orgs.find(o=>o.id===org)?.name??"":"";
 const sameName=(a:string,b:string)=>a.normalize("NFC").trim()===b.normalize("NFC").trim();
 const doDelete=async(e:FormEvent)=>{e.preventDefault();if(busy||!deleting||!sameName(name,deleting))return;setBusy(true);setError("");try{await loadCsrfToken(client);if(dialog==="delete-project"){await updateProject(client,org,project,{status:"deleted"});const v=await listProjects(client,org);setProjects(v);setProject(v.find(x=>x.status==="active")?.id??"")}else{await updateOrganization(client,org,{status:"deleted"});const v=await listMyOrganizations(client);setOrgs(v);setOrg(v.find(x=>!x.status||x.status==="active")?.id??"")}setDialog(null);setName("")}catch(e){fail(e)}finally{setBusy(false)}};
 const [accessDraft,setAccessDraft]=useState<ScopeDraft|undefined>();
 const openTeam=(scope?:ScopeDraft)=>{setAccessDraft(scope);setMembers([]);setError("");setDialog("team");if(["owner","admin"].includes(orgs.find(o=>o.id===org)?.role??""))listOrganizationMembers(client,org).then(setMembers).catch(fail)};
 const requestedRoute=readWorkspaceRoute(routePath??location.pathname);
 const matchesScope=(!requestedRoute.org||requestedRoute.org===org)&&(!requestedRoute.project||requestedRoute.project===project);
 const active=matchesScope?projects.find(p=>p.id===project&&p.organization_id===org&&p.status==="active"):undefined;
 const deniedScope=!!requestedRoute.org&&(requestedRoute.org!==org||!!requestedRoute.project&&requestedRoute.project!==active?.id);
 if(!boot.orgs||(org&&boot.projectsOf!==org&&!project))return <div className="auth-complete ovg-boot" role="status" aria-live="polite"><Brand/><span className="ovg-spinner" aria-hidden="true"/><p>Đang tải dự án…</p></div>;
 return <ProjectWorkbenchFrame as="main" className="studio live-studio qgis-studio" adaptive compactHeader onHome={()=>setPickingProject(true)} project={<WorkspacePicker openPage={routeNavigate?to=>{if(navigationGuard||!leaveProject.current||leaveProject.current())go(to)}:undefined} orgs={orgs.filter(x=>!x.status||x.status==="active")} projects={projects.filter(x=>x.organization_id===org&&x.status==="active")} org={org} project={project} loadProjects={previewProjects} select={selectWorkspace} open={pickingProject} setOpen={setPickingProject} createOrg={()=>{setName("");setDialog("org")}} createProject={()=>{setName("");setDialog("project")}} permissions={openTeam}/>} tools={active&&<WorkbenchHeaderAction className="top-integration-hub-btn" icon={<IconLink/>} label="Kết nối phần mềm" onClick={()=>{setError("");setDialog("integrations")}} title="Kết nối phần mềm · QGIS, PostGIS, AutoCAD, Địa chính, 3D"/>} storage={<ProjectStorageMode mode="online" switchHref={active?projectModePath("offline",org,project):undefined} reason="Chọn dự án để mở gói khảo sát trên thiết bị."/>} actions={<AccountMenu initialOpen={routePath?readWorkspaceRoute(routePath).account:initialWorkspaceRoute.account} client={client} user={user} org={orgs.find(o=>o.id===org)} project={active} team={openTeam} developer={["owner","admin"].includes(orgs.find(o=>o.id===org)?.role??"")?()=>{setError("");setDialog("developer")}:undefined} createOrg={()=>{setName("");setDialog("org")}} createProject={()=>{setName("");setDialog("project")}} deleteProject={["owner","admin"].includes(role)?()=>{setName("");setError("");setDialog("delete-project")}:undefined} deleteOrg={role==="owner"?()=>{setName("");setError("");setDialog("delete-org")}:undefined} logout={()=>{void signOut().catch(fail)}} logoutEverywhere={signOutEverywhere}/>}>{active?<ProjectStudio key={org+":"+project} accountId={user.id} leaveProject={leaveProject} openProject={()=>setPickingProject(true)} org={org} project={active} expire={expire} openIntegrations={()=>{setError("");setDialog("integrations")}} openAccess={["owner","admin"].includes(orgs.find(o=>o.id===org)?.role??"")?openTeam:undefined}/>:<div className="live-empty-page"><div className="panel"><span className="login-eyebrow">BẮT ĐẦU LÀM VIỆC</span><h1>{org?"Chưa chọn dự án":"Chưa chọn tổ chức"}</h1>{deniedScope?<p role="alert">Không thể tải quyền truy cập dự án hiện tại</p>:<p>Tạo hoặc chọn một không gian làm việc thật. Không có dữ liệu mẫu trong phiên này.</p>}<button className="primary" onClick={()=>{setName("");setDialog(org?"project":"org")}}>{org?"Tạo dự án":"Tạo tổ chức"}</button>{error&&<p className="error">{error}</p>}</div></div>}{dialog&&<Modal size={dialog==="team"||dialog==="integrations"?"workbench":dialog==="developer"?"xl":"md"} title={dialog==="delete-project"?"Xóa dự án":dialog==="delete-org"?"Xóa tổ chức":dialog==="org"?"Tạo tổ chức":dialog==="project"?"Tạo dự án":dialog==="developer"?"Tích hợp API · Developer Portal":dialog==="integrations"?"Kết nối phần mềm":"Phân quyền tổ chức & dự án"} close={()=>{setDialog(null);setError("")}}>{dialog==="integrations"&&active?<IntegrationCatalog client={client} org={org} projectId={active.id}/>:dialog==="developer"?<DeveloperPortal key={org} client={client} organizationId={org} projects={projects} projectId={project}/>:dialog==="team"?<>{orgs.find(o=>o.id===org)&&<TeamAccess key={org+":"+project} client={client} user={user} org={orgs.find(o=>o.id===org)!} projects={projects} projectId={project} members={members} draft={accessDraft} onAuthError={expire} reloadMembers={()=>listOrganizationMembers(client,org).then(setMembers).catch(fail)}/>}</>:dialog==="delete-project"||dialog==="delete-org"?<form className="delete-confirm" onSubmit={doDelete}><p className="error">{dialog==="delete-org"?<>Tổ chức <b>{deleting}</b> và toàn bộ dự án bên trong sẽ bị xóa; mọi thành viên mất quyền truy cập.</>:<>Dự án <b>{deleting}</b> cùng các lớp, bản đồ và dữ liệu bên trong sẽ bị xóa khỏi danh sách của mọi thành viên.</>}</p><label>Gõ đúng tên <b>{deleting}</b> để xác nhận<input autoFocus value={name} onChange={e=>setName(e.target.value)} placeholder={deleting} autoComplete="off"/></label><button className="danger" disabled={busy||!deleting||!sameName(name,deleting)}>{busy?"Đang xóa…":dialog==="delete-org"?"Xóa tổ chức":"Xóa dự án"}</button></form>:<form onSubmit={doCreate}><label>Tên<input required value={name} onChange={e=>setName(e.target.value)} placeholder={dialog==="org"?"Tên tổ chức":"Tên dự án"}/></label><button className="primary" disabled={busy||!name.trim()}> {busy?"Đang tạo…":"Tạo và mở"}</button></form>}{error&&<p className="error" role="alert">{error}</p>}</Modal>}</ProjectWorkbenchFrame>;
}
import {featureKey,useEmptyStudio,type StudioPlugin,type StudioData as Data,type StudioRow as Row,type StudioSearchResult} from "./studio-contract";
import {Modal,SimpleForm} from "./studio-ui";
import {disableProjectExtension,type ExtensionActivation} from "@openvietgis/client-sdk";
const layerColor=(_name:string,i:number)=>colors[i%colors.length]!;
const fresh=():Data=>({layers:[],rows:[],warnings:[],permissions:[]});
import {installed,loadPlugin,compatibleActivation,compatibleRegistration,type Manifest} from "./official-module-registry";
function ProjectStudio({org,project,expire,accountId,openAccess,openIntegrations,openProject,leaveProject}:{leaveProject:React.RefObject<(()=>boolean)|null>;openProject:()=>void;org:string;project:Project;expire:()=>void;accountId:string;openAccess?:(scope:ScopeDraft)=>void;openIntegrations:()=>void}){
 const [activations,setActivations]=useState<ExtensionActivation[]>([]),[choice,setChoice]=useState<string|undefined>(undefined),[plugin,setPlugin]=useState<StudioPlugin|null>(null),[loading,setLoading]=useState(true),[pluginReady,setPluginReady]=useState(false),[manager,setManager]=useState(false),[busy,setBusy]=useState(false),[error,setError]=useState(""),[permissions,setPermissions]=useState<string[]>([]),[scopedProject,setScopedProject]=useState(true);
 const coreGeoref=useRef<(()=>boolean)|null>(null);
 const pid=project.id,partnerBridge=useRef<PartnerMapBridge|null>(null),[partnerDocked,setPartnerDocked]=useState(false),[partnerTools,setPartnerTools]=useState<PartnerTool[]>([]),[savedContributions,setSavedContributions]=useState<SavedPartnerContribution[]>([]);
 const moduleGeneration=useRef(0),accessState=useRef<"unknown"|"allowed"|"denied">("unknown");
 const refreshModules=async(publish=true)=>{const generation=++moduleGeneration.current;try{const [a,{permissions:p,access}]=await Promise.all([listProjectActivations(client,org,pid),projectAccessFlight(client,{account:accountId,org,project:pid})]);if(generation!==moduleGeneration.current)return;const state=access.restricted||!p.permissions.includes("project.read")?"denied":"allowed";if(publish&&accessState.current==="allowed"&&state==="denied")publishProjectAccessInvalidation({account:accountId,org,project:pid});accessState.current=state;setScopedProject(access.restricted);setActivations(a.items);setPermissions(p.permissions);if(access.restricted||!p.permissions.includes("project.read")){setSavedContributions([]);setPartnerTools([]);if(!p.permissions.includes("project.read"))setChoice("")}else{const saved=await listPartnerContributions(client,org,pid).catch(()=>({items:[]}));if(generation!==moduleGeneration.current)return;setSavedContributions(saved.items.filter(c=>a.items.some(x=>x.manifest_id===c.manifest_id&&x.status==="active")))}setChoice(old=>!p.permissions.includes("project.read")?"":old===undefined?a.items.find(x=>installed.some(m=>compatibleActivation(m,x)))?.extension_key??"":old&&a.items.some(x=>installed.some(m=>m.extension_key===old&&compatibleActivation(m,x)))?old:"");}catch(e){if(generation===moduleGeneration.current){setSavedContributions([]);setPartnerTools([]);setScopedProject(true);setPermissions([])}throw e}};
 useEffect(()=>{let live=true;refreshModules().catch(e=>{if(live){setChoice("");setError(msg(e));if(e instanceof ApiError&&e.status===401)expire()}}).finally(()=>{if(live)setLoading(false)});const timer=window.setInterval(()=>{if(live)void refreshModules().catch(()=>{})},30000);const focus=()=>{if(live)void refreshModules().catch(()=>{})};window.addEventListener("focus",focus);return()=>{live=false;moduleGeneration.current++;clearInterval(timer);window.removeEventListener("focus",focus)}},[org,pid]);
 useEffect(()=>subscribeProjectAccessInvalidation(scope=>{if(scope.account!==accountId||scope.org!==org||scope.project!==pid)return;invalidateProjectAccess(client);accessState.current="unknown";setScopedProject(true);setPermissions([]);setSavedContributions([]);setPartnerTools([]);void refreshModules(false).catch(e=>{setError(msg(e));if(e instanceof ApiError&&e.status===401)expire()})}),[accountId,org,pid]);
 useEffect(()=>{let live=true;setPlugin(null);setPluginReady(false);if(choice===undefined)return;if(!choice){setPluginReady(true);return}if(!installed.some(m=>m.extension_key===choice&&activations.some(a=>compatibleActivation(m,a)))){setChoice("");setPluginReady(true);return}const task=loadPlugin(choice);if(!task){setPluginReady(true);return}task.then(p=>{if(live){if(p.id!==choice)throw Error("Plugin không khớp manifest");setPlugin(p);setPluginReady(true)}}).catch(e=>{if(live){setError(msg(e));setChoice("");setPluginReady(true)}});return()=>{live=false}},[choice]);
 const change=async(m:Manifest,enable:boolean)=>{setBusy(true);setError("");try{const csrf=await loadCsrfToken(client);if(enable){const list=await listExtensionManifests(client,org);const registered=list.items.find(x=>compatibleRegistration(m,x))??await registerOfficialExtension(client,org,m.extension_key,csrf);if(!compatibleRegistration(m,registered))throw Error("Manifest không tương thích với runtime đang cài.");await activateProjectExtension(client,org,pid,registered.id,csrf);await refreshModules();setChoice(m.extension_key)}else{await disableProjectExtension(client,org,pid,m.extension_key,csrf);await refreshModules();setChoice(current=>current===m.extension_key?"":current)}}catch(e){setError(msg(e));if(e instanceof ApiError&&e.status===401)expire()}finally{setBusy(false)}};
 const active=installed.find(m=>m.extension_key===choice);
 return <>{loading||!pluginReady||(choice?plugin?.id!==choice:!!plugin)?<div className="live-empty-page"><div className="panel"><p>Đang tải không gian GIS…</p></div></div>:<LiveStudio key={JSON.stringify([accountId,org,project.id,plugin?.id??"core",scopedProject,[...permissions].sort()])} accountId={accountId} org={org} project={project} expire={expire} extension={plugin} openManager={()=>{setError("");setManager(true)}} openIntegrations={openIntegrations} openProject={openProject} leaveProject={leaveProject} coreGeoref={coreGeoref} moduleName={active?.display_name} openAccess={openAccess} partnerBridge={partnerBridge} partnerTools={scopedProject||!manager?[]:partnerTools} savedContributions={scopedProject?[]:savedContributions}/>}
 {manager&&<Modal title="Chợ ứng dụng" size="xl" resizeScope={JSON.stringify(["ovg:plugin-manager",accountId,org,pid])} docked={partnerDocked} close={()=>{if(!busy)setManager(false)}}><AppMarket installed={installed} activations={activations} choice={choice??""} busy={busy} canManage={!scopedProject&&permissions.includes("project.manage")} open={k=>{setChoice(k);setManager(false)}} toggle={(m,on)=>{if(on)void change(m,true);else void (async()=>{if(await uiConfirm(`Gỡ “${m.display_name}” khỏi dự án “${project.name}”? Dữ liệu vẫn được giữ.`,{danger:true,okLabel:"Gỡ"}))void change(m,false)})()}} openIntegrations={()=>{setManager(false);openIntegrations()}}>{filter=><ExternalPluginHub filter={filter} key={JSON.stringify([accountId,org,pid,scopedProject])} client={client} org={org} projectId={pid} canRegister={!!openAccess} canManage={permissions.includes("project.manage")} restricted={scopedProject} expire={expire} onChange={refreshModules} bridge={partnerBridge} onDockChange={setPartnerDocked} onToolsChange={setPartnerTools} savedContributions={savedContributions} onOpenGeoreference={()=>{if(scopedProject||busy||!coreGeoref.current?.())return false;setManager(false);return true}}/>}</AppMarket>{error&&<p className="error" role="alert">{error}</p>}</Modal>}
 </>;
}
import {getBasemap,findSentinelScene,sentinelTiles} from "./Basemaps";
import {incrementalLayerRows,parallelBounded,isPermissionError} from "./SpatialIncremental";
import {renderDiff,createCoalescedWake} from "./SpatialSyncCore";
import {SpatialPerformance} from "./SpatialPerformance";
import {cacheAuthorized,cacheMatches,cacheScopeMatches,restoreRows,readAuthorizedCache,writeCache,clearSpatialCache} from "./SpatialCache";
const style:ml.StyleSpecification={version:8,sources:{basemap:{type:"raster",tiles:["https://mt0.google.com/vt/lyrs=y&x={x}&y={y}&z={z}"],tileSize:256,maxzoom:20,attribution:'© Google'},core:{type:"geojson",data:empty},"edit-vertices":{type:"geojson",data:empty}},layers:[{id:"bg",type:"background",paint:{"background-color":"#e9eff3"}},{id:"basemap",type:"raster",source:"basemap",paint:{"raster-opacity":.85}},{id:"polygon",type:"fill",source:"core",filter:["==",["geometry-type"],"Polygon"],paint:{"fill-color":["case",["boolean",["feature-state","selected"],["boolean",["get","selected"],false]],"#ffe600",["get","color"]],"fill-opacity":["case",["boolean",["feature-state","selected"],["boolean",["get","selected"],false]],.42,["to-boolean",["get","fillStyle"]],0,["get","opacity"]]}},{id:"polygon-pattern",type:"fill",source:"core",filter:["all",["==",["geometry-type"],"Polygon"],["to-boolean",["get","patternImage"]]],paint:{"fill-pattern":["get","patternImage"],"fill-opacity":["get","opacity"]}},{id:"boundary",type:"line",source:"core",filter:["==",["geometry-type"],"Polygon"],paint:{"line-color":["case",["boolean",["feature-state","selected"],["boolean",["get","selected"],false]],"#ffd400",["get","color"]],"line-width":["case",["boolean",["feature-state","selected"],["boolean",["get","selected"],false]],["+",["get","strokeWidth"],2.5],["get","strokeWidth"]]}},{id:"line-casing",type:"line",source:"core",filter:["all",["==",["geometry-type"],"LineString"],["==",["get","lineCasing"],true]],layout:{"line-cap":"round","line-join":"round"},paint:{"line-color":["get","casingColor"],"line-width":["+",["get","width"],["get","casingExtra"]],"line-opacity":["get","opacity"]}},{id:"line",type:"line",source:"core",filter:["==",["geometry-type"],"LineString"],layout:{"line-cap":"round","line-join":"round"},paint:{"line-color":["case",["boolean",["feature-state","selected"],["boolean",["get","selected"],false]],"#ffd400",["get","color"]],"line-width":["case",["boolean",["feature-state","selected"],["boolean",["get","selected"],false]],["+",["get","width"],3],["get","width"]],"line-opacity":["case",["boolean",["feature-state","selected"],["boolean",["get","selected"],false]],1,["get","opacity"]]}},{id:"heatmap",type:"heatmap",source:"core",filter:["all",["==",["geometry-type"],"Point"],["==",["get","heat"],true]],paint:{"heatmap-weight":["coalesce",["get","heatWeight"],1],"heatmap-radius":20,"heatmap-intensity":1,"heatmap-opacity":.85,"heatmap-color":["interpolate",["linear"],["heatmap-density"],0,"rgba(33,102,172,0)",.2,"#2166ac",.4,"#67a9cf",.6,"#fddbc7",.8,"#ef8a62",1,"#b2182b"]}},{id:"point",type:"circle",source:"core",filter:["all",["==",["geometry-type"],"Point"],["!",["to-boolean",["get","pointHidden"]]]],paint:{"circle-opacity":["case",["boolean",["feature-state","selected"],["boolean",["get","selected"],false]],1,["to-boolean",["get","markerImage"]],0,1],"circle-stroke-opacity":["case",["boolean",["feature-state","selected"],["boolean",["get","selected"],false]],1,["to-boolean",["get","markerImage"]],0,1],"circle-color":["case",["boolean",["feature-state","selected"],["boolean",["get","selected"],false]],"#ffd400",["get","color"]],"circle-radius":["interpolate",["linear"],["zoom"],10,["case",["boolean",["feature-state","selected"],["boolean",["get","selected"],false]],8,["*",["get","radius"],0.4]],16,["case",["boolean",["feature-state","selected"],["boolean",["get","selected"],false]],10,["get","radius"]],20,["case",["boolean",["feature-state","selected"],["boolean",["get","selected"],false]],12,["+",["get","radius"],2]]],"circle-stroke-color":["case",["boolean",["feature-state","selected"],["boolean",["get","selected"],false]],"#1f2a30","#ffffff"],"circle-stroke-width":["case",["boolean",["feature-state","selected"],["boolean",["get","selected"],false]],1.6,0.7]}},{id:"marker",type:"symbol",source:"core",filter:["all",["==",["geometry-type"],"Point"],["to-boolean",["get","markerImage"]],["!",["to-boolean",["get","pointHidden"]]]],layout:{"icon-image":["case",["boolean",["get","selected"],false],["get","markerSelected"],["get","markerImage"]],"icon-size":["interpolate",["linear"],["zoom"],10,["*",["get","radius"],0.05],16,["/",["get","radius"],8],20,["/",["+",["get","radius"],2],8]],"icon-allow-overlap":true,"icon-ignore-placement":true}},
 // vertices of every feature on the layer being edited (MapInfo/QGIS show the editable layer's nodes)
 {id:"edit-vertex",type:"circle",source:"edit-vertices",paint:{"circle-radius":["case",["get","sel"],4.5,3],"circle-color":["case",["get","sel"],"#ff2d2d","#ffffff"],"circle-stroke-color":"#d0021b","circle-stroke-width":1.4}}]};
type Draft={row:Row;point:[number,number];operationId:string;locked:boolean;pending?:EditBody};
function LiveStudio({org,project,expire,extension,openProject,leaveProject,openManager,openIntegrations,coreGeoref,moduleName,accountId,openAccess,partnerBridge,partnerTools,savedContributions}:{leaveProject:React.RefObject<(()=>boolean)|null>;openProject:()=>void;accountId:string;org:string;project:Project;expire:()=>void;extension:StudioPlugin|null;openManager:()=>void;openIntegrations:()=>void;coreGeoref:React.RefObject<(()=>boolean)|null>;moduleName?:string;openAccess?:(scope:ScopeDraft)=>void;partnerBridge:React.RefObject<PartnerMapBridge|null>;partnerTools:PartnerTool[];savedContributions:SavedPartnerContribution[]}){
 const [initialWorkspaceRoute]=useState(()=>readWorkspaceRoute(location.pathname));
 const [initialWorkspaceMap]=useState(()=>isWorkspaceMapRoute(location.pathname));
 const {controller:pointEdit,state:pointState}=useGeometryEditController<"move-point",Draft|null>(null);
 const draft=pointState.history.present;
 const setDraft=(next:Draft|null|((previous:Draft|null)=>Draft|null))=>{
  const value=typeof next==="function"?next(pointEdit.valueRef.current):next;
  if(value!==pointEdit.valueRef.current)pointEdit.reset(value,value?"move-point":null);
 };
 const pid=project.id,[data,setData]=useState<Data>(fresh),[loading,setLoading]=useState(true),[error,setError]=useState(""),[notice,setNotice]=useState(""),[busy,setBusy]=useState(false),[reload,setReload]=useState(0),[fullReload,setFullReload]=useState(0),[hidden,setHiddenRaw]=useState<Set<string>>(new Set()),[selected,setSelected]=useState(""),[drawer,setDrawer]=useState(""),[dsmTab,setDsmTab]=useState<DsmTab>("file"),[dsmFile,setDsmFile]=useState<File|null>(null),[back,setBack]=useState(""),[table,setTable]=useState(false),[query,setQuery]=useState(""),[results,setResults]=useState<LocatorResult[]>([]),[sources,setSources]=useState<SpatialSource[]>([]),[ready,setReady]=useState(false),[tableScope,setTableScope]=useState(""),[mouseMode,setMouseMode]=useState<"select"|"pan">(()=>readResume("ovg:mouse-mode:v1:"+accountId+":"+org+":"+project.id)==="pan"?"pan":"select");
 const [responsiveMode,setResponsiveMode]=useState<"desktop"|"tablet"|"mobile">(()=>window.innerWidth<=600?"mobile":window.innerWidth<1200?"tablet":"desktop");
 useEffect(()=>{const resize=()=>setResponsiveMode(window.innerWidth<=600?"mobile":window.innerWidth<1200?"tablet":"desktop");window.addEventListener("resize",resize);return()=>window.removeEventListener("resize",resize)},[]);
 const mouseModeKey="ovg:mouse-mode:v1:"+accountId+":"+org+":"+project.id;
 useEffect(()=>{writeResume(mouseModeKey,mouseMode)},[mouseModeKey,mouseMode]);
 const uiKey=(section:string)=>preferenceKey(accountId,org,pid,section);
 const [dock,setDock]=useDockLayout(uiKey("docks"));
 const tableContext=useRef({scope:tableScope,open:table,data});tableContext.current={scope:tableScope,open:table,data};
 // Layout / Plugin / AI Copilot live in the dark page header (slot rendered by Tenant).
 const [headerSlot,setHeaderSlot]=useState<HTMLElement|null>(null);
 const [layoutControlsHost,setLayoutControlsHost]=useState<HTMLDivElement|null>(null);
 useEffect(()=>{setHeaderSlot(document.getElementById("ovg-workspace-topbar"))},[]);
 const [initialMode]=useState(()=>resolveResumeMode({accountId,organizationId:org,projectId:pid},
   !!((initialWorkspaceRoute.tool||initialWorkspaceMap)&&initialWorkspaceRoute.org===org&&initialWorkspaceRoute.project===pid)||!!readHouseQrFocus(),key=>localStorage.getItem(key)));
 const [workspaceMode,setWorkspaceMode]=useState(initialMode);
 const [workArea,setWorkArea]=useState<MapArea>(()=>{try{const value=localStorage.getItem(uiKey("adaptive-area"));return isMapArea(value)?value:"gis"}catch{return "gis"}});
 useEffect(()=>{try{localStorage.setItem(uiKey("adaptive-area"),workArea)}catch{}},[workArea,accountId,org,pid]);

 // Cold CAD starts with authorization only. Once GIS is explicitly entered,
 // retain the existing map lifecycle for linked navigation and draft safety.
 const [gisStarted,setGisStarted]=useState(initialMode!=="cad");
 const pendingLinkedCenter=useRef<[number,number]|null>(null);
 const pendingLinkedIdentity=useRef<SourceFeatureRef|null>(null);
 const onWorkspaceMode=useCallback((mode:"gis"|"cad"|"3d")=>{setWorkspaceMode(mode);if(mode!=="cad")setGisStarted(true)},[]);
 const workspaceModeRef=useRef(workspaceMode);workspaceModeRef.current=workspaceMode;
 const spatialRead=data.restricted===false&&data.permissions.includes("project.read"),spatialEdit=spatialRead&&data.permissions.includes("project.edit");
 useEffect(()=>{if(!loading&&!spatialRead){pendingLinkedIdentity.current=null;pendingLinkedCenter.current=null}},[loading,spatialRead]);
 const cacheScope=useMemo(()=>({account:accountId,org,project:pid}),[accountId,org,pid]);
 useEffect(()=>subscribeProjectAccessInvalidation(scope=>{if(scope.account!==cacheScope.account||scope.org!==cacheScope.org||scope.project!==cacheScope.project)return;invalidateProjectAccess(client);void clearSpatialCache(accountId,cacheScope);setData(fresh());setFullReload(x=>x+1);setNotice("Quyền truy cập vừa thay đổi · đang xác minh lại…")}),[accountId,cacheScope]);
 const perf=useRef(new SpatialPerformance());
 const [perfOpen,setPerfOpen]=useState(false);
 const syncRequest=useRef<()=>void>(()=>{});
 const tileDataRef=useRef({data,spatialRead,loading});tileDataRef.current={data,spatialRead,loading};
 const [toolbarHost,setToolbarHost]=useState<HTMLDivElement|null>(null);

 const [partnerOverlayData,setPartnerOverlayData]=useState<PartnerOverlay|null>(null);
 const [selection,setSelection]=useState<Set<string>>(new Set()),[performance,setPerformance]=useState(false),[autoMode,setAutoMode]=useState(true),[ortho,setOrtho]=useState(false);
 const visibilityPolicy=useRef<VisibilityPolicy>({layers:[],exclusive:[]});
 const setHidden=useCallback<React.Dispatch<React.SetStateAction<Set<string>>>>(value=>setHiddenRaw(prev=>{
  const desired=typeof value==="function"?value(prev):value;
  const prefer=visibilityPolicy.current.layers.filter(l=>prev.has(l.id)&&!desired.has(l.id)).map(l=>l.id);
  const next=enforceExclusive(desired,visibilityPolicy.current,prefer);
  return equalVisibility(prev,next)?prev:next;
 }),[]);
 const {workspaceKey,workspace,setWorkspace,updatePrefs}=useWorkspacePresentation(accountId,org,pid);const resumedCamera=useRef(false);const snapPrefsRef=useRef(workspace.snap);snapPrefsRef.current=workspace.snap;const geometryLookup=useMemo(()=>new Map(data.rows.filter(r=>r.geometry).map(r=>[r.key,r.geometry!])),[data.rows]),geometryLookupRef=useRef(geometryLookup);geometryLookupRef.current=geometryLookup;
  const map=useRef<ml.Map|null>(null),container=useRef<HTMLDivElement>(null),marker=useRef<ml.Marker|null>(null),fit=useRef<"none"|"partial"|"full">("none"),alive=useRef(true),running=useRef(false),draftRef=pointEdit.valueRef,renderLayers=useRef<string[]>([]),mouseModeRef=useRef(mouseMode);mouseModeRef.current=mouseMode;
  const fail=(e:unknown)=>{if(e instanceof ApiError&&e.status===401){publishProjectAccessInvalidation(cacheScope);setData(fresh());expire()}else if(e instanceof ApiError&&e.status===403){invalidateProjectAccess(client);publishProjectAccessInvalidation(cacheScope);void clearSpatialCache(accountId,cacheScope);setData(fresh());setError(msg(e))}else setError(msg(e))};
  useEffect(()=>{alive.current=true;return()=>{alive.current=false}},[]);
 useEffect(()=>{if(!gisStarted){
  let live=true;setLoading(true);
  projectAccessFlight(client,cacheScope)
   .then(({permissions,access})=>{if(live){setData({...fresh(),permissions:permissions.permissions,restricted:access.restricted});if(access.restricted||!permissions.permissions.includes("project.read"))void clearSpatialCache(accountId,cacheScope)}})
   .catch(e=>{if(live){setData(fresh());fail(e)}}).finally(()=>{if(live)setLoading(false)});
  return()=>{live=false};
 }
 const lifetime=new ReadLifetime();let live=true;const measurement=perf.current.start("open");let succeeded=false;let publishTimer:number|undefined;setLoading(true);setError("");(async()=>{const next=fresh();const publish=()=>{if(live&&publishTimer===undefined)publishTimer=window.setTimeout(()=>{publishTimer=undefined;if(live)setData({...next,rows:[...next.rows],warnings:[...next.warnings]})},400)};const [layers,{permissions,access}]=await Promise.all([readWorkbenchLayers(client,org,pid,()=>live),projectAccessFlight(client,cacheScope)]);next.restricted=access.restricted;next.layers=layers.items.filter(x=>x.lifecycle==="active");if(layers.next_after_id)next.warnings.push("Danh mục lớp đã đạt giới hạn của phiên hiện tại.");
  if(next.layers.length>WORKBENCH_EAGER_LAYER_LIMIT)next.warnings.push("Bản đồ tự tải "+WORKBENCH_EAGER_LAYER_LIMIT+" lớp đầu. Mở bảng thuộc tính để đọc các lớp còn lại theo trang.");
  next.permissions=permissions.permissions;if(access.restricted||!permissions.permissions.includes("project.read"))void clearSpatialCache(accountId,cacheScope);
  if(live&&autoMode&&!extension&&!access.restricted&&!performance&&next.layers.slice(0,WORKBENCH_EAGER_LAYER_LIMIT).some(l=>tileEligible(l)&&(l.source.feature_count??0)>50000)){setPerformance(true);return;}
  if(live)setData({...next,rows:[...next.rows],warnings:[...next.warnings]});
  await parallelBounded(next.layers.slice(0,WORKBENCH_EAGER_LAYER_LIMIT),3,async(l,i)=>{if(!l.capabilities.some(x=>x.name==="feature_read"&&x.available&&x.actor_authorized))return;if(performance&&tileEligible(l)){measurement.counters.tiles++;next.warnings.push(l.name+": vector tiles · thuộc tính tải theo lựa chọn");return}let cursor:string|undefined;const pageLimit=Math.min(50,Math.max(1,Math.ceil((l.source.feature_count??10000)/1000)));try{
    const useCache=cacheAuthorized(access.restricted,permissions.permissions,l);
    const cached=useCache?await readAuthorizedCache(cacheScope,l,access.restricted,permissions.permissions,()=>live):null;
    if(useCache){if(cached)measurement.counters.cacheBytes+=cached.bytes;else measurement.counters.cacheMisses++;}
    if(!live)return;
    if(cached&&cacheScopeMatches(cached,l,cacheScope,permissions.permissions)){
      let rows:Row[]|null=null;
      if(cacheMatches(cached,l,cacheScope,permissions.permissions))rows=restoreRows(cached,l,layerColor(l.name,i));
      else try{rows=await incrementalLayerRows(client,org,pid,cached.layer,l,restoreRows(cached,cached.layer,layerColor(l.name,i)),layerColor(l.name,i),()=>live)}catch(e){if(isPermissionError(e))throw e;}
      if(rows!==null&&live){measurement.counters.cacheHits++;if(!cacheMatches(cached,l,cacheScope,permissions.permissions))measurement.counters.deltaLayers++;next.rows.push(...rows);publish();if(!cacheMatches(cached,l,cacheScope,permissions.permissions))void writeCache(cacheScope,l,rows,permissions.permissions);return;}
      measurement.counters.cacheMisses++;measurement.counters.invalidations++;
    }else if(cached){measurement.counters.cacheMisses++;measurement.counters.invalidations++;}
    const localRows:Row[]=[],seen=new Set<string>(),cursors=new Set<string>();
for(let page=0;page<pageLimit&&live;page++){ measurement.counters.pages++;const r=await readSpatialFeatures(client,org,pid,l.id,{content_revision:l.source.content_revision,schema_revision:l.source.schema_revision,include_geometry:true,response_crs:4326,limit:1000,...(cursor?{after_feature_id:cursor}:{})},lifetime.signal);if(!live)return;const ids=verifyFeaturePage(r,l,org,pid,1000,seen,cursors);for(const id of ids)seen.add(id);if(r.next_after_feature_id)cursors.add(r.next_after_feature_id);for(const f of r.items){const g=f.geometry_state==="present"&&f.geometry?.coordinate_reference.code===4326?{type:f.geometry.type,coordinates:f.geometry.coordinates} as Geometry:null;const r0={key:featureKey(l.source_id,f.feature_id),layer:l,feature:f,geometry:g,color:layerColor(l.name,i)};next.rows.push(r0);localRows.push(r0)}cursor=r.next_after_feature_id??undefined;if(live)publish();if(!cursor)break}if(cursor&&live)next.warnings.push(l.name+": chỉ tải tối đa "+(pageLimit*1000)+" đối tượng.");else if(live){if(l.source.feature_count!==null&&!completeSnapshot(localRows,l.source.feature_count))throw Error("Ảnh chụp nguồn chưa đầy đủ.");if(useCache)void writeCache(cacheScope,l,localRows,permissions.permissions)}}catch(e){if(e instanceof ApiError&&(e.status===401||e.status===403))throw e;next.failedLayerRead=true;next.rows=next.rows.filter(r=>r.layer.id!==l.id);next.warnings.push(l.name+": "+msg(e));if(live)publish()}});
  if(publishTimer!==undefined)window.clearTimeout(publishTimer);if(live){setData(next);succeeded=true}})().catch(e=>{if(live){setData(fresh());if(isPermissionError(e))void clearSpatialCache(accountId,cacheScope);fail(e)}}).finally(()=>{if(live){measurement.finish(succeeded);setLoading(false)}});return()=>{live=false;lifetime.close();if(publishTimer!==undefined)window.clearTimeout(publishTimer)}},[accountId,org,pid,fullReload,performance,gisStarted]);
  const selectionPin=useMemo(()=>selectionScopePin(data.layers,data.permissions,data.restricted),[data.layers,data.permissions,data.restricted]);
  const lastSelectionPin=useRef(selectionPin);
  useEffect(()=>{if(lastSelectionPin.current!==selectionPin){lastSelectionPin.current=selectionPin;setSelection(new Set());setSelected("")}},[selectionPin]);
  const currentSelection=useRef(selection);currentSelection.current=selection;
  useEffect(()=>{if(!gisStarted||!container.current||!toolbarHost)return;setReady(false);let m:ml.Map;try{let camera={center:[106.4,14.7] as [number,number],zoom:5,bearing:0,pitch:0};try{const c=readCamera(JSON.parse(localStorage.getItem(workspaceKey+":camera")??"null"));if(c){camera=c;resumedCamera.current=true;fit.current="full"}}catch{}if(pendingLinkedCenter.current){camera={...camera,center:pendingLinkedCenter.current,zoom:Math.max(17,camera.zoom)};fit.current="full"}m=new ml.Map({container:container.current,style,...camera,trackResize:false,attributionControl:{compact:true}});installSymbolImages(m);pendingLinkedCenter.current=null}catch{setNotice("Thiết bị không hỗ trợ WebGL2. Vẫn có thể quản lý lớp và bảng thuộc tính.");return}map.current=m;m.getCanvas().style.cursor=mouseModeRef.current==="pan"?"grab":"default";m.on("moveend",e=>{if(isLayoutResize(e))return;try{const c=m.getCenter().wrap();const saved=readCamera({center:[c.lng,c.lat],zoom:m.getZoom(),bearing:m.getBearing(),pitch:m.getPitch()});if(saved)localStorage.setItem(workspaceKey+":camera",JSON.stringify(saved))}catch{}});m.once("idle",()=>container.current?.querySelector(".maplibregl-compact-show")?.classList.remove("maplibregl-compact-show"));m.addControl(new ml.NavigationControl(),"top-right");m.addControl(new ml.ScaleControl({maxWidth:120,unit:"metric"}),"bottom-left");const stopResize=observeMapSize(container.current,m);m.on("style.load",()=>setReady(true));m.on("load",()=>setReady(true));m.on("dragstart",()=>{if(fit.current!=="none")fit.current="full"});m.on("zoomstart",e=>{if(e.originalEvent&&fit.current!=="none")fit.current="full"});let pick:{x:number;y:number;keys:string[];idx:number}|null=null;m.on("click",e=>{if(suppressClick.current){suppressClick.current=false;return}if(draftRef.current||toolkit.modeRef.current||advanced.activeRef.current||pro.activeRef.current||mouseModeRef.current==="pan")return;if(document.body.dataset.ovgSpacePan)return;if([TASK_PIN_LAYER,COMMENT_LAYER].some(id=>m.getLayer(id)&&m.queryRenderedFeatures(e.point,{layers:[id]}).length))return;if(identifyRef.current){try{const ids=renderLayers.current.filter(id=>!!m.getLayer(id));setIdentifyResults(ids.length?identifyHits(m.queryRenderedFeatures(e.point,{layers:ids})):[])}catch{setIdentifyResults([])}return}if(!selectionAllowedRef.current)return;const oe=e.originalEvent as MouseEvent,mode=mapSelectionMode(oe),layers=(renderLayers.current.length?renderLayers.current:["point","line","polygon"]).filter(id=>!!m.getLayer(id));let keys:string[];try{keys=[...new Set((layers.length?m.queryRenderedFeatures(e.point,{layers}):[]).filter(f=>f.properties?.selectable!==false).map(f=>String(f.properties?.key??"")).filter(Boolean))]}catch(e){setNotice("Không thể chọn đối tượng: "+msg(e));return}
   if(!keys.length){if(mode==="replace"){const next=new Set<string>();currentSelection.current=next;setSelected("");setSelection(next)}pick=null;return}
   const same=pick&&Math.abs(pick.x-e.point.x)<4&&Math.abs(pick.y-e.point.y)<4&&pick.keys.join()===keys.join(),idx=same&&mode==="replace"?(pick!.idx+1)%keys.length:0,k=keys[idx]!;pick={x:e.point.x,y:e.point.y,keys,idx};
   const next=applyMapSelection(currentSelection.current,[k],mode);currentSelection.current=next;setSelection(next);setSelected(next.has(k)?k:next.values().next().value??"")
   if(keys.length>1&&mode==="replace")setNotice("Đối tượng "+(idx+1)+"/"+keys.length+" tại điểm này · bấm lại để chọn đối tượng bên dưới · Ctrl+bấm để chọn thêm")});let hoverFrame=0;m.on("mousemove",e=>{if(hoverFrame)return;hoverFrame=requestAnimationFrame(()=>{hoverFrame=0;if(m.isStyleLoaded())m.getCanvas().style.cursor=document.body.dataset.ovgSpacePan?"grab":advanced.activeRef.current||pro.activeRef.current||toolkit.modeRef.current?"crosshair":mouseModeRef.current==="pan"?"grab":"default"})});return()=>{cancelAnimationFrame(hoverFrame);stopResize();m.remove();map.current=null}},[gisStarted,toolbarHost]);
 // Select drag: Ctrl/Shift adds, Alt removes; only a completed map gesture commits.
 const [navigation,setNavigation]=useState<NavigationIntent|null>(null);
 const [routeOverlay,setRouteOverlay]=useState<{points:Point[];stops:Point[]}|null>(null);
 const [networkAreas,setNetworkAreas]=useState<IsochroneAreas|null>(null);
 const [navigationPin,setNavigationPin]=useState<Point|null>(null);
 const [navigationImport,setNavigationImport]=useState<File|null>(null);
 useEffect(()=>{
  if(!spatialEdit||workspaceMode==="cad")setNavigationImport(null);
 },[spatialEdit,workspaceMode]);
 const closeNavigation=()=>{setNavigation(null);setRouteOverlay(null);setNetworkAreas(null);setNavigationPin(null)};
 useEffect(()=>{if(workspaceMode!=="gis"||!spatialRead)closeNavigation()},[workspaceMode,spatialRead]);
 useEffect(()=>{
  const m=map.current;
  if(!ready||!m)return;
  const pins:ml.Marker[]=[];
  const add=(point:Point,color:string,label:string)=>{
   const element=document.createElement("div");
   element.className="ovg-navigation-pin";
   element.style.background=color;
   element.textContent=label;
   element.setAttribute("aria-hidden","true");
   pins.push(new ml.Marker({element}).setLngLat(point).addTo(m));
  };
  if(routeOverlay){
   add(routeOverlay.points[0]!,"#176b43","A");
   routeOverlay.stops.forEach((stop,index)=>add(stop,"#1e40af",String(index+1)));
   add(routeOverlay.points.at(-1)!,"#b91c1c","B");
  }else if(navigationPin)add(navigationPin,"#b91c1c","●");
  return()=>{pins.forEach(pin=>pin.remove())};
 },[ready,routeOverlay,navigationPin]);
 const navigationCenter=()=>{const c=map.current?.getCenter().wrap();const point=c?[c.lng,c.lat]:null;return validPoint(point)?point:null};
 const navigationFly=(p:Place,mark=true)=>{
  const m=map.current,target=placeTarget(p);
  if(!m||!target)return;
  fit.current="full";
  if(target.extent){
   const [west,south,east,north]=target.extent;
   m.fitBounds([[west,south],[east<west?east+360:east,north]],{padding:80,maxZoom:18,duration:500});
  }else m.flyTo({center:target.point,zoom:Math.max(15,m.getZoom())});
  flashPoint(m,target.point);
  if(mark)setNavigationPin(target.point);
 };
 useEffect(()=>{const m=map.current;if(!ready||!m)return;const id="ovg-navigation-route",sync=()=>{if(!m.isStyleLoaded())return;const fc:FeatureCollection={type:"FeatureCollection",features:routeOverlay?[{type:"Feature",properties:{},geometry:{type:"LineString",coordinates:routeOverlay.points}}]:[]};const source=m.getSource(id) as ml.GeoJSONSource|undefined;if(source)source.setData(fc);else if(routeOverlay){m.addSource(id,{type:"geojson",data:fc});m.addLayer({id,type:"line",source:id,paint:{"line-color":"#2563eb","line-width":5,"line-opacity":0.9}})}};sync();const restore=()=>{if(!m.getSource(id))sync()};m.on("styledata",restore);m.once("idle",sync);return()=>{m.off("styledata",restore);m.off("idle",sync)}},[ready,routeOverlay]);
 const navigationRoute=(points:Point[],stops:Point[])=>{setRouteOverlay({points,stops});const m=map.current;if(m){fit.current="full";const b=new ml.LngLatBounds();points.forEach(p=>b.extend(p));stops.forEach(p=>b.extend(p));m.fitBounds(b,{padding:{left:m.getContainer().clientWidth>720?360:36,right:36,top:36,bottom:m.getContainer().clientWidth>720?36:Math.round(m.getContainer().clientHeight*.45)},maxZoom:17,duration:500})}};
 useEffect(()=>{
  const m=map.current;
  if(!ready||!m)return;
  const id="ovg-navigation-isochrone";
  const sync=()=>{
   if(!m.isStyleLoaded())return;
   const source=m.getSource(id) as ml.GeoJSONSource|undefined;
   if(source){source.setData(networkAreas??{type:"FeatureCollection",features:[]});return}
   if(!networkAreas?.features.length)return;
   m.addSource(id,{type:"geojson",data:networkAreas});
   const before=m.getLayer("ovg-navigation-route")?"ovg-navigation-route":undefined;
   m.addLayer({id,type:"fill",source:id,paint:{
    "fill-color":["interpolate",["linear"],["get","minutes"],1,"#0f6d61",60,"#41a895"],
    "fill-opacity":0.26,"fill-outline-color":"#0d665c",
   }},before);
  };
  const restore=()=>{if(!m.getSource(id))sync()};
  sync();m.on("styledata",restore);m.once("idle",sync);
  return()=>{m.off("styledata",restore);m.off("idle",sync)};
 },[ready,networkAreas]);
 const navigationAreas=(areas:IsochroneAreas|null,origin?:Point)=>{
  setNetworkAreas(areas);
  const m=map.current;
  if(!m||!origin||!areas?.features.length)return;
  const bounds=new ml.LngLatBounds(origin,origin);
  for(const feature of areas.features){
   const geometry=feature.geometry;
   const points=geometry.type==="Polygon"?geometry.coordinates.flat():geometry.coordinates.flat(2);
   for(const [lon,lat] of points)bounds.extend([origin[0]+(lon!-origin[0]+540)%360-180,lat!]);
  }
  fit.current="full";
  const narrow=m.getContainer().clientWidth<=720;
  m.fitBounds(bounds,{padding:{left:narrow?36:360,right:36,top:36,bottom:narrow?Math.round(m.getContainer().clientHeight*.45):36},maxZoom:17,duration:500});
 };
 const [mapMenu,setMapMenu]=useState<{x:number;y:number;key:string;lng:number;lat:number}|null>(null);
 const selectionDragRef=useRef<ReturnType<typeof attachSelectionDrag>|null>(null),selectionAllowedRef=useRef(false);
 useEffect(()=>{const m=map.current;if(!ready||!m)return;const busyTool=()=>!!(draftRef.current||toolkit.modeRef.current||advanced.activeRef.current||pro.activeRef.current);
  const layersFor=()=>(renderLayers.current.length?renderLayers.current:["point","line","polygon"]).filter(id=>!!m.getLayer(id));
  const allowed=()=>map.current===m&&selectionAllowedRef.current&&!identifyRef.current&&!busyTool()&&mouseModeRef.current==="select"&&!document.body.dataset.ovgSpacePan&&!visibleModal();
  const canvas=m.getCanvas(),host=m.getCanvasContainer();let el:HTMLDivElement|null=null;
  const point=(e:MouseEvent)=>{const r=canvas.getBoundingClientRect();if(!r.width||!r.height)return null;return {x:Math.max(0,Math.min(r.width,e.clientX-r.left)),y:Math.max(0,Math.min(r.height,e.clientY-r.top))}};
  const drag=attachSelectionDrag(window,document,{allowed,point,inside:e=>{const r=canvas.getBoundingClientRect();return e.target instanceof Node&&canvas.contains(e.target)&&e.clientX>=r.left&&e.clientX<=r.right&&e.clientY>=r.top&&e.clientY<=r.bottom},preview:(a,b)=>{if(!el){el=document.createElement("div");el.className="ovg-select-box";host.appendChild(el)}Object.assign(el.style,{left:Math.min(a.x,b.x)+"px",top:Math.min(a.y,b.y)+"px",width:Math.abs(b.x-a.x)+"px",height:Math.abs(b.y-a.y)+"px"})},clear:()=>{el?.remove();el=null},suppressClick:()=>{suppressClick.current=true},error:e=>setNotice("Không thể quét chọn: "+msg(e)),commit:({start:a,end:b,add,remove})=>{const layers=layersFor();const keys=new Set((layers.length?m.queryRenderedFeatures([[Math.min(a.x,b.x),Math.min(a.y,b.y)],[Math.max(a.x,b.x),Math.max(a.y,b.y)]],{layers}):[]).filter(f=>f.properties?.selectable!==false).map(f=>String(f.properties?.key??"")).filter(Boolean));const next=applyMapSelection(currentSelection.current,keys,remove?"remove":add?"add":"replace");currentSelection.current=next;setSelection(next);setSelected("");setNotice("Đã chọn "+next.size.toLocaleString("vi-VN")+" đối tượng")}});
  selectionDragRef.current=drag;
  const down=(e:ml.MapMouseEvent)=>{if(e.originalEvent.button!==0)return;drag.cancel();suppressClick.current=false;if(drag.start(e.point,e.originalEvent))e.preventDefault()};
  const context=(e:ml.MapMouseEvent)=>{drag.cancel();if(busyTool())return;const layers=layersFor(),f=(layers.length?m.queryRenderedFeatures(e.point,{layers}):[]).find(f=>f.properties?.selectable!==false);e.preventDefault();const r=m.getContainer().getBoundingClientRect();setMapMenu({x:Math.min(r.left+e.point.x,innerWidth-250),y:Math.min(r.top+e.point.y,innerHeight-260),key:String(f?.properties?.key??""),lng:e.lngLat.lng,lat:e.lngLat.lat})};
  const close=()=>setMapMenu(null);const abort=()=>{drag.cancel();close()};
  window.addEventListener("ovg:space-pan-start",close);m.on("mousedown",down);m.on("contextmenu",context);m.on("movestart",abort);m.on("resize",abort);
  return()=>{window.removeEventListener("ovg:space-pan-start",close);drag.dispose();if(selectionDragRef.current===drag)selectionDragRef.current=null;m.off("mousedown",down);m.off("contextmenu",context);m.off("movestart",abort);m.off("resize",abort)}},[ready,gisStarted,toolbarHost]);
 const suppressClick=useRef(false);
 // QGIS-style shortcuts (hotkeys.ts); the header switch turns them off.
 const [fullscreen,setFullscreen]=useState(!!document.fullscreenElement),[mapFocus,setMapFocus]=useState(false);
 useEffect(()=>{const on=()=>setFullscreen(!!document.fullscreenElement);document.addEventListener("fullscreenchange",on);const out=(e:PointerEvent)=>document.querySelectorAll("details.ovg-hotkey-switch[open]").forEach(d=>{if(!d.contains(e.target as Node))d.removeAttribute("open")});document.addEventListener("pointerdown",out);return()=>{document.removeEventListener("fullscreenchange",on);document.removeEventListener("pointerdown",out)}},[]);
 const [hotkeysOn,setHotkeysOn]=useState(()=>hotkeysEnabled(uiKey("hotkeys"))),[hotkeyHelp,setHotkeyHelp]=useState(false);
 useEffect(()=>{const sync=()=>setHotkeysOn(hotkeysEnabled(uiKey("hotkeys")));window.addEventListener("ovg:hotkeys-changed",sync);return()=>window.removeEventListener("ovg:hotkeys-changed",sync)},[]);
 useEffect(()=>{const key=(e:KeyboardEvent)=>{if(workspaceModeRef.current!=="gis"||!hotkeysEnabled(uiKey("hotkeys"))||e.defaultPrevented||e.isComposing)return;const t=e.target as HTMLElement|null;if(t?.closest?.("input,textarea,select,[contenteditable=true]"))return;if(visibleModal())return;const h=findHotkey(e);if(!h||(e.repeat&&["@DELETE","SAVE","@PAN_TOGGLE","@DSM","@HELP","@CHAT"].includes(h.action))||t?.closest(".qgis-context,.dock-menu-pop"))return;e.preventDefault();
  if(h.action==="@PAN_TOGGLE")setMouseMode(m=>{const next=m==="pan"?"select":"pan";setNotice(next==="pan"?"Bàn tay · kéo để di chuyển bản đồ (A để trở lại con trỏ)":"Con trỏ chọn · kéo để quét chọn (A để dùng bàn tay)");return next});
  else if(h.action==="@DSM"){setError("");setDrawer("layer")}
  else if(h.action==="@HELP")setHotkeyHelp(true);
  else if(h.action==="@CHAT")window.dispatchEvent(new Event("ovg:chat"));
  else if(h.action==="@DELETE")window.dispatchEvent(new CustomEvent("ovg:menu-command",{detail:selectionRef.current>1?"DELSEL":"ERASE"}));
  else window.dispatchEvent(new CustomEvent("ovg:menu-command",{detail:h.action}))};window.addEventListener("keydown",key);return()=>window.removeEventListener("keydown",key)},[]);

 // Same gesture controller is used by Web and local Desktop.
 useEffect(()=>attachSpacePanController({
  map:()=>map.current,enabled:()=>workspaceModeRef.current==="gis",modalOpen:()=>!!visibleModal(),
  target:(m,target)=>!!m.getContainer().closest(".qgis-map-region")?.contains(target)&&!target.closest(".maplibregl-ctrl"),
  canStart:()=>true,preserveView:()=>{fit.current="full"},
  cursor:()=>advanced.activeRef.current||pro.activeRef.current||toolkit.modeRef.current?"crosshair":mouseModeRef.current==="pan"?"grab":"default"
 }),[]);
 const selectionRef=useRef(0);selectionRef.current=selection.size||(selected?1:0);

 useEffect(()=>{if(!mapMenu)return;const shut=(e:Event)=>{if(!(e.target as HTMLElement)?.closest?.(".ovg-map-menu"))setMapMenu(null)};const key=(e:KeyboardEvent)=>{if(e.key==="Escape")setMapMenu(null)};document.addEventListener("pointerdown",shut);document.addEventListener("keydown",key);return()=>{document.removeEventListener("pointerdown",shut);document.removeEventListener("keydown",key)}},[mapMenu]);
 const row=data.rows.find(r=>r.key===selected);const derivedMetrics=useGeometryMetrics(row?.geometry);
  const hasAction=(l:SpatialLayer|undefined,a:string)=>!data.restricted||!!(l as (SpatialLayer&{access_actions?:string[]})|undefined)?.access_actions?.includes(a);
  const canEdit=!!row&&hasAction(row.layer,"geometry")&&row.layer.source.stored_crs?.code===4326&&row.geometry?.type==="Point"&&row.layer.capabilities.some(x=>x.name==="edit"&&x.available&&x.actor_authorized);
  const focusLocatorGeometry=(geometry:Geometry|null)=>{
   const currentMap=map.current;
   if(!geometry||!currentMap)return;
   if(geometry.type==="Point"){
    const point=geometry.coordinates as Point;
    currentMap.easeTo({center:point,zoom:Math.max(15,currentMap.getZoom())});
    flashPoint(currentMap,point);
    return;
   }
   if("coordinates" in geometry){
    const bounds=new ml.LngLatBounds();
    const visit=(value:unknown)=>{
     if(!Array.isArray(value))return;
     if(typeof value[0]==="number"&&typeof value[1]==="number"&&Number.isFinite(value[0])&&Number.isFinite(value[1]))bounds.extend([value[0],value[1]]);
     else value.forEach(visit);
    };
    visit(geometry.coordinates);
    if(!bounds.isEmpty())currentMap.fitBounds(bounds,{padding:80,maxZoom:19,duration:450});
   }
  };
  const goto=(key:string)=>{if(draft)return;setSelected(key);focusLocatorGeometry(data.rows.find(r=>r.key===key)?.geometry??null)};
  useEffect(()=>{if(!draft||!map.current){marker.current?.remove();marker.current=null;return}if(!marker.current){const m=new ml.Marker({draggable:!draft.locked,color:"#ef973d"}).setLngLat(draft.point).addTo(map.current);m.on("dragend",()=>{const p=m.getLngLat(),raw:[number,number]=[p.lng,p.lat],snapped=map.current?snapCoordinate(map.current,raw,snapPrefsRef.current,draftRef.current?.row.key,key=>geometryLookupRef.current.get(key),undefined,draftRef.current?.row.layer.id):null;if(snapped)setNotice("Snapping · "+snapLabel[snapped.kind]);setDraft(d=>d&&!d.locked?{...d,point:snapped?.point??raw}:d)});marker.current=m}else{marker.current.setLngLat(draft.point);marker.current.setDraggable(!draft.locked)}},[draft]);
  useEffect(()=>()=>{marker.current?.remove()},[]);
  const action=async(fn:()=>Promise<void>)=>{if(running.current)return;running.current=true;setBusy(true);setError("");try{await loadCsrfToken(client);await fn()}catch(e){fail(e)}finally{running.current=false;setBusy(false)}};
  const refresh=()=>{setSelection(new Set());setReload(x=>x+1);syncRequest.current()};
 const requestAccess=(layerId:string,ids?:string[])=>{const b=map.current?.getBounds(),bounds=b?[b.getWest(),b.getSouth(),b.getEast(),b.getNorth()] as [number,number,number,number]:undefined;openAccess?.({layerId,ids,bounds})};
 const exportScoped=async(l:SpatialLayer)=>{try{const r=await client.requestRaw(projectApiPath(org,pid)+"/access/export/"+encodeURIComponent(l.id)+"?format=geojson",{cache:"no-store"});const object=URL.createObjectURL(await r.blob()),a=document.createElement("a");a.href=object;a.download="features.geojson";a.click();setTimeout(()=>URL.revokeObjectURL(object),1000)}catch(e){fail(e)}};
 const removeLayer=(l:SpatialLayer)=>{if(data.restricted||!data.permissions.includes("project.edit")||busy||draft||advanced.activeRef.current||pro.activeRef.current)return;void action(async()=>{await retireSpatialLayer(client,org,pid,l.id,{expected_revision:l.layer_revision});setSelected("");setNotice("Đã gỡ layer · nguồn dữ liệu được giữ nguyên");refresh()})};
 const journalScope={account:accountId,org,project:pid};
 const [journalCount,setJournalCount]=useState(0),[journalMessage,setJournalMessage]=useState("");const [online,setOnline]=useState(()=>navigator.onLine);
 const journalRefresh=()=>{try{setJournalCount(journalEntries(localStorage,journalScope).length)}catch{setJournalMessage("Không đọc được nhật ký giao dịch cục bộ.")}};
 const journal:JournalCallbacks={begin:(source,operation,base,count,target)=>{beginJournal(localStorage,{...journalScope,source,operation,base,count,target,saved:Date.now()});journalRefresh()},finish:(source,operation)=>{try{const e=journalEntries(localStorage,journalScope).find(x=>x.source===source&&x.operation===operation);if(e)finishJournal(localStorage,e);journalRefresh()}catch{setJournalMessage("Đã nhận kết quả nhưng chưa dọn được nhật ký; hãy đối soát.")}}};
 useEffect(()=>{journalRefresh();const network=()=>setOnline(navigator.onLine);const storage=()=>journalRefresh();window.addEventListener("online",network);window.addEventListener("offline",network);window.addEventListener("storage",storage);return()=>{window.removeEventListener("online",network);window.removeEventListener("offline",network);window.removeEventListener("storage",storage)}},[accountId,org,pid]);
 const reconcileJournal=()=>{if(!spatialRead||busy||!online||editingNow)return;void action(async()=>{const entries=journalEntries(localStorage,journalScope);let verified=0;for(const e of entries){const layer=data.layers.find(l=>l.source_id===e.source&&l.lifecycle==="active");if(!layer)continue;const result=await listChangesets(client,org,pid,e.source);if(result.items.some(r=>matchJournalReceipt(e,r))){finishJournal(localStorage,e);verified++}}journalRefresh();setJournalMessage("Đã xác minh "+verified+" giao dịch; "+(entries.length-verified)+" chưa xác định. Không tìm thấy không có nghĩa là chưa ghi.");if(verified)refresh()})};
  const save=()=>{if(!draft||busy)return;const d=draft;if(!d.locked&&spatialRead&&(!online||featureLeases.status!=="held"||featureLeases.held?.source_id!==d.row.layer.source_id||featureLeases.held?.feature_id!==d.row.feature.feature_id)){setNotice("Chưa giữ được khóa biên tập · kiểm tra lại kết nối hoặc mở lại công cụ.");return}void action(async()=>{const layer=d.row.layer,latest=data.layers.find(l=>l.id===layer.id);if(data.restricted===undefined||!latest||!hasAction(latest,"geometry")||!latest.capabilities.some(c=>c.name==="edit"&&c.available&&c.actor_authorized)||workspace.layerViews[layer.id]?.locked||(!d.locked&&!sameEditPin(latest,layer)))throw Error("Quyền hoặc phiên bản layer đã thay đổi. Giữ bản nháp; không ghi đè.");if(!d.point.every(Number.isFinite)||Math.abs(d.point[0])>180||Math.abs(d.point[1])>85.05112878)throw Error("Tọa độ không hợp lệ.");const pending:EditBody=d.pending??{base_content_revision:layer.source.content_revision,base_schema_revision:layer.source.schema_revision,operation_id:d.operationId,summary:"Điều chỉnh tọa độ từ Studio",operations:[{op_type:"update",feature_id:d.row.feature.feature_id,geometry:{type:"Point",coordinates:d.point}}]};journal.begin(layer.source_id,pending.operation_id,pending.base_content_revision,pending.operations.length);clearPointCheckpoint(sessionStorage,accountId,org,pid);setDraft({...d,locked:true,pending});try{const csrf=await loadCsrfToken(client);const r=await commitVerifiedEdit(client,org,pid,layer.source_id,pending,csrf);journal.finish(layer.source_id,pending.operation_id);setDraft(null);setNotice("Đã lưu tọa độ trên máy chủ · "+r.id.slice(0,8));refresh()}catch(e){if(e instanceof ApiError&&definitiveFirstRejection(e.status,d.locked)){journal.finish(layer.source_id,pending.operation_id);setDraft({...d,locked:false,pending:undefined,operationId:"studio-"+crypto.randomUUID()})}throw e}})};

  const open=(s:string)=>{if(data.restricted){setNotice("Tài khoản đang giới hạn phạm vi GIS; chỉ thao tác trong layer được cấp.");return}if(advanced.activeRef.current||pro.activeRef.current)return;setError("");setDrawer(s);if(s==="layer"){setSources([]);listSpatialSources(client,org,pid,{limit:100}).then(x=>setSources(x.items.filter(r=>r.lifecycle==="active"))).catch(fail)}};
 const pointRecoveryChecked=useRef(false);
 useEffect(()=>{if(loading||pointRecoveryChecked.current||data.restricted===undefined)return;pointRecoveryChecked.current=true;if(!spatialEdit){clearPointCheckpoint(sessionStorage,accountId,org,pid);return}const saved=readPointCheckpoint(sessionStorage,accountId,org,pid);if(!saved)return;const r=data.rows.find(r=>checkpointMatches(saved,r.layer,r.feature.feature_id)&&r.geometry?.type==="Point");if(!r||!sameEditPin(data.layers.find(l=>l.id===r.layer.id),r.layer)||workspace.layerViews[r.layer.id]?.locked||!hasAction(r.layer,"geometry")){clearPointCheckpoint(sessionStorage,accountId,org,pid);setNotice("Không phục hồi bản nháp điểm: layer, quyền hoặc phiên bản đã đổi.");return}if(!draft){setSelected(r.key);setDraft({row:r,point:saved.point,operationId:saved.operation,locked:false});setNotice("Đã phục hồi bản nháp điểm chưa gửi · kiểm tra và xác nhận lưu.")}},[loading,data,spatialEdit,workspace.layerViews,draft]);
 const pointRecoveryActive=useRef(false);
 useEffect(()=>{if(!pointRecoveryChecked.current)return;if(draft&&!draft.locked&&spatialEdit){pointRecoveryActive.current=true;const l=draft.row.layer;if(!writePointCheckpoint(sessionStorage,{account:accountId,org,project:pid,layer:l.id,source:l.source_id,feature:draft.row.feature.feature_id,content:l.source.content_revision,schema:l.source.schema_revision,point:draft.point,operation:draft.operationId,saved:Date.now()}))setNotice("Không lưu được bản nháp cục bộ; tránh tải lại trang.")}else if(pointRecoveryActive.current||data.restricted===true){clearPointCheckpoint(sessionStorage,accountId,org,pid);pointRecoveryActive.current=false}},[draft,spatialEdit,data.restricted,accountId,org,pid]);
 useEffect(()=>{if(!draft)return;const warn=(e:BeforeUnloadEvent)=>{e.preventDefault();e.returnValue=""};window.addEventListener("beforeunload",warn);return()=>window.removeEventListener("beforeunload",warn)},[draft]);
 const toolkit=useCoreMapTools({journal,formScope:workspaceKey,client,org,pid,data,row,map,ready,enabled:gisStarted,busy,editing:!!draft,hidden,setHidden,select:setSelected,goto,action,fail,notify:setNotice,refresh,openLayer:()=>open("layer"),toggleTable:()=>setTable(t=>!t),openManager,fallbackColor:l=>layerColor(l.name,data.layers.indexOf(l)),preserveView:()=>{fit.current="full"},hasLocalCamera:()=>resumedCamera.current,workspace,updatePrefs,ortho,geometryLookup:key=>geometryLookupRef.current.get(key),startMove:()=>{if(canEdit&&row&&row.geometry?.type==="Point")setDraft({row,point:row.geometry.coordinates.slice(0,2) as [number,number],operationId:"studio-"+crypto.randomUUID(),locked:false})}});
 const routeOpened=useRef(false);
 useEffect(()=>{if(routeOpened.current||!ready||!initialWorkspaceRoute.tool||initialWorkspaceRoute.org!==org||initialWorkspaceRoute.project!==pid||data.restricted!==false||!data.permissions.includes("project.read"))return;routeOpened.current=true;toolkit.open(initialWorkspaceRoute.tool)},[ready,org,pid,data.restricted,data.permissions]);
 const openPinnedFeature=async(l:SpatialLayer,id:string,isCurrent:()=>boolean,locator?:{hit:ProjectLocatorHit;signal:AbortSignal})=>{
  const r=await getSpatialFeature(client,org,pid,l.id,id,{content_revision:l.source.content_revision,schema_revision:l.source.schema_revision,include_geometry:true,response_crs:4326},locator?.signal);
  const c=r.context,t=tableContext.current,existing=t.data.layers.find(x=>x.id===l.id);
  const current=existing??(locator?l:undefined);
  const authorized=locator?current&&matchesLocatorPin(current,locator.hit,org,pid):
   t.data.restricted===false&&current&&selectionLayerCurrent(current,l);
  if(!isCurrent()||!alive.current||!t.data.permissions.includes("project.read")||!current||!authorized||
   c.organization_id!==org||c.project_id!==pid||c.layer_id!==l.id||c.source_id!==l.source_id||
   c.content_revision!==l.source.content_revision||c.schema_revision!==l.source.schema_revision||
   c.response_crs?.code!==4326||!c.geometry_included||r.feature.feature_id!==id)throw Error("Đối tượng hoặc phạm vi đã thay đổi.");
  const f=r.feature,entry:Row={key:featureKey(l.source_id,f.feature_id),layer:current,feature:f,
   geometry:f.geometry_state==="present"&&f.geometry?.coordinate_reference.code===4326?{type:f.geometry.type,coordinates:f.geometry.coordinates} as Geometry:null,color:toolkit.styleFor(current).color};
  if(locator&&!existing){
   // Keep this selection through the catalog change caused by inserting its verified layer.
   lastSelectionPin.current=selectionScopePin([...t.data.layers,current],t.data.permissions,t.data.restricted);
  }
  setData(d=>({...d,layers:d.layers.some(x=>x.id===current.id)?d.layers:[...d.layers,current],rows:[...d.rows.filter(x=>x.key!==entry.key),entry]}));
  setSelected(entry.key);setSelection(new Set([entry.key]));toolkit.setLayerId(l.id);
  if(locator){
   setHidden(old=>{const next=new Set(old);next.delete(l.id);return next});
   fit.current="full";focusLocatorGeometry(entry.geometry);
  }else if(entry.geometry?.type==="Point")map.current?.easeTo({center:entry.geometry.coordinates as Point,zoom:Math.max(17,map.current.getZoom())});
 };
 const advanced=useAdvancedEditor({accountId,online,journal,formScope:workspaceKey,client,org,pid,data,row,layer:toolkit.activeLayer,map,ready,loading,busy,editing:!!draft||toolkit.editingTool,isLocked:id=>!!workspace.layerViews[id]?.locked,snap:workspace.snap,geometryLookup:key=>geometryLookupRef.current.get(key),action,refresh,notify:setNotice,select:setSelected,setLayer:toolkit.setLayerId});
 const pro=useProfessionalTools({journal,views:workspace.layerViews,client,org,pid,data,row,layer:toolkit.activeLayer,map,ready,loading,busy,editing:!!draft||toolkit.editingTool||!!advanced.mode,hidden,selection,setSelection:next=>{setSelection(next);if(selected&&!next.has(selected))setSelected("")},select:setSelected,setLayer:toolkit.setLayerId,action,refresh,notify:setNotice,styleFor:toolkit.styleFor,performance,togglePerformance:()=>{if(extension){setNotice("Chế độ tiles trung lập chỉ dùng trong GIS Core; tắt plugin để không mất ký hiệu nghiệp vụ.");return}fit.current="full";setAutoMode(false);setPerformance(p=>!p);setNotice(performance?"Đã về chế độ chỉnh sửa toàn bộ":"Đã bật vector tiles · dữ liệu lớn tải theo vùng nhìn")},ortho,toggleOrtho:()=>{setOrtho(v=>!v);setNotice(ortho?"Đã tắt ORTHO":"ORTHO · vẽ theo trục Đông / Bắc")},toggleSnap:()=>executeRegistered("SNAP")});
 // Spec 058: Google-Sheets-like collaboration — who is here, who is editing what (server edit leases).
 const [peers,setPeers]=useState<Peer[]>([]);
 const [exporting,setExporting]=useState<string[]|null>(null);
 useEffect(()=>{const on=(e:Event)=>setExporting(((e as CustomEvent).detail as string[]|undefined)??[]);window.addEventListener("ovg:export",on);return()=>window.removeEventListener("ovg:export",on)},[]);
 // Layer editing mode (QGIS "Toggle editing"): the layer shows its vertices and the digitizing tools act on it.
 const [editOn,setEditOn]=useState<string|null>(null);
 useEffect(()=>{const on=(e:Event)=>{const id=String((e as CustomEvent).detail??"");const l=data.layers.find(x=>x.id===id);if(!l)return;setEditOn(cur=>{if(cur===id){toolkit.cancelSketch();setNotice("Đã thôi chỉnh sửa "+l.name);return null}if(!data.permissions.includes("project.edit")||!l.capabilities.some(c=>c.name==="edit"&&c.available&&c.actor_authorized&&c.technical_supported!==false)){setNotice("Lớp chỉ đọc · không có quyền chỉnh sửa.");return cur}if(workspace.layerViews[id]?.locked){setNotice("Lớp «"+l.name+"» đang khóa · bấm ổ khóa cạnh lớp để mở");return cur}toolkit.setLayerId(id);setNotice("✎ Đang chỉnh sửa "+l.name+" · dùng công cụ Thêm điểm/đường/vùng, Sửa đỉnh, Di chuyển trên thanh Số hóa");return id})};window.addEventListener("ovg:edit-toggle",on);return()=>window.removeEventListener("ovg:edit-toggle",on)},[data.layers,data.permissions,workspace.layerViews]);
 useEffect(()=>{if(editOn&&!data.layers.some(l=>l.id===editOn))setEditOn(null)},[data.layers,editOn]);
 // zoom for "out of scale" dimming and the set of layers drawn in the current view (legend filter)
 const [mapZoom,setMapZoom]=useState(0),[inView,setInView]=useState<Set<string>|null>(null);
 useEffect(()=>{const m=map.current;if(!ready||!m)return;const on=()=>{setMapZoom(m.getZoom());try{setInView(new Set(m.queryRenderedFeatures().map(f=>String((f.properties as {layerId?:string})?.layerId??"")).filter(Boolean)))}catch{setInView(null)}};on();m.on("moveend",on);m.on("idle",on);return()=>{m.off("moveend",on);m.off("idle",on)}},[ready]);
 // a locked layer can't be edited, even by people who may edit it
 useEffect(()=>{const l=toolkit.activeLayer;if((!!draft||toolkit.editingTool||!!advanced.mode)&&l&&workspace.layerViews[l.id]?.locked){setNotice("Lớp «"+l.name+"» đang khóa · mở khóa trong menu chuột phải để sửa");toolkit.cancelSketch();advanced.close();setDraft(d=>d?.locked?d:null)}},[draft,toolkit.editingTool,advanced.mode,toolkit.activeLayer?.id]);
 const tasks=useProjectTasks(client,org,pid,!data.restricted&&data.permissions.includes("project.read"));
 const canTask=!data.restricted&&data.permissions.includes("project.edit");
 const openTask=(t:ProjectTask)=>{window.dispatchEvent(new Event("ovg:open-tasks"));if(t.longitude!==null&&t.latitude!==null)map.current?.flyTo({center:[t.longitude,t.latitude],zoom:Math.max(map.current.getZoom(),17)});const r=t.feature_id?data.rows.find(x=>x.layer.source_id===t.source_id&&x.feature.feature_id===t.feature_id):undefined;if(r)setSelected(r.key)};
 const layerTasks=useMemo(()=>{const out:Record<string,number>={};for(const t of tasks){if(t.status==="done")continue;const id=taskLayerId(t)??data.layers.find(l=>l.source.id===t.source_id)?.id;if(id)out[id]=(out[id]??0)+1}return out},[tasks,data.layers]);
 // task pins on the map (open tasks with a position); click opens the task list and selects the feature
 const openTaskRef=useRef(openTask);openTaskRef.current=openTask;
 useEffect(()=>{const m=map.current;if(!ready||!m)return;syncTaskPins(m,taskPinData(tasks));const click=(e:ml.MapMouseEvent)=>{if(document.body.dataset.ovgSpacePan||draftRef.current||toolkit.modeRef.current||advanced.activeRef.current||pro.activeRef.current||mouseModeRef.current==="pan")return;if(m.getLayer(COMMENT_LAYER)&&m.queryRenderedFeatures(e.point,{layers:[COMMENT_LAYER]}).length)return;const hit=m.queryRenderedFeatures(e.point,{layers:[TASK_PIN_LAYER]})[0];const task=tasks.find(t=>t.id===hit?.properties?.taskId);if(task)openTaskRef.current(task)};m.on("click",TASK_PIN_LAYER,click);return()=>{m.off("click",TASK_PIN_LAYER,click)}},[ready,tasks]);
 const featureLeases=useFeatureLeases(client,org,pid,!data.restricted&&data.permissions.includes("project.read"),setNotice);
 const editingNow=!!draft||toolkit.editingTool||!!advanced.mode;
 const editLeaseTarget=draft?.row??row;
 useEffect(()=>{if(!editingNow||!editLeaseTarget){featureLeases.release();return}const target=editLeaseTarget;featureLeases.release();featureLeases.claim(target,()=>{},()=>{setNotice("Chưa xác minh được khóa biên tập · giữ bản nháp; kiểm tra kết nối và quyền trước khi lưu.")});return()=>featureLeases.release()},[editingNow,editLeaseTarget?.key,spatialRead]);
 useEffect(()=>{const t=setInterval(()=>void featureLeases.refresh(),10000);return()=>clearInterval(t)},[featureLeases.refresh]);
 const deferredLayerIds=useMemo(()=>new Set(data.layers.slice(WORKBENCH_EAGER_LAYER_LIMIT).map(layer=>layer.id)),[data.layers]);
 const rendererLayers=useMemo(()=>toolkit.ordered.filter(layer=>!deferredLayerIds.has(layer.id)),[toolkit.ordered,deferredLayerIds]);
 const remoteTableLayers=useMemo(()=>new Set([...deferredLayerIds,...(performance?data.layers.filter(tileEligible).map(layer=>layer.id):[])]),[deferredLayerIds,data.layers,performance]);
 const colorOf=(actor:string)=>peers.find(p=>p.actor===actor)?.color??"#e8590c";
 const layerEditors=useMemo(()=>{const out:Record<string,{name:string;color:string}[]>={};for(const l of featureLeases.leases){if(l.actor_id===accountId)continue;const layer=data.layers.find(x=>x.source.id===l.source_id);if(!layer)continue;const list=out[layer.id]??=[];if(!list.some(x=>x.name===l.actor_name))list.push({name:l.actor_name,color:colorOf(l.actor_id)})}return out},[featureLeases.leases,data.layers,peers]);
 useEffect(()=>{const m=map.current;if(!ready||!m)return;
  const feats=featureLeases.leases.filter(l=>l.actor_id!==accountId).flatMap(l=>{const r=data.rows.find(x=>x.layer.source_id===l.source_id&&x.feature.feature_id===l.feature_id);return r?.geometry?[{type:"Feature" as const,geometry:r.geometry,properties:{color:colorOf(l.actor_id),name:l.actor_name}}]:[]});
  const fc={type:"FeatureCollection" as const,features:feats};const src=m.getSource("ovg-leases") as ml.GeoJSONSource|undefined;
  if(src)src.setData(fc as never);else{m.addSource("ovg-leases",{type:"geojson",data:fc as never});m.addLayer({id:"ovg-leases-line",type:"line",source:"ovg-leases",paint:{"line-color":["get","color"],"line-width":3,"line-dasharray":[2,1]}});m.addLayer({id:"ovg-leases-point",type:"circle",source:"ovg-leases",filter:["==",["geometry-type"],"Point"],paint:{"circle-radius":9,"circle-color":"transparent","circle-stroke-color":["get","color"],"circle-stroke-width":3}})}
  const tags=feats.flatMap((f,i)=>{const pts:number[][]=[];const walk=(a:unknown):void=>{if(Array.isArray(a)&&typeof a[0]==="number")pts.push(a as number[]);else if(Array.isArray(a))a.forEach(walk)};walk((f.geometry as {coordinates?:unknown}).coordinates);return pts.length?[{id:String(i),point:[pts.reduce((a,p)=>a+p[0],0)/pts.length,pts.reduce((a,p)=>a+p[1],0)/pts.length] as [number,number],color:f.properties.color,label:f.properties.name+" · đang sửa"}]:[]});
  syncPointLabels(m,LEASE_SOURCE,tags,false);
  return()=>removePointLabels(m,LEASE_SOURCE)},[ready,featureLeases.leases,data.rows,peers]);
 useProfessionalTiles({client,org,pid,map,ready,enabled:performance,layers:rendererLayers,hidden,views:workspace.layerViews,renderOrder:workspace.renderOrder,selected,selection,styleFor:toolkit.styleFor,blocked:()=>!!draftRef.current||!!toolkit.modeRef.current||advanced.activeRef.current||pro.activeRef.current||mouseModeRef.current==="pan",onRow:r=>{setData(d=>({...d,rows:[...d.rows.filter(x=>x.key!==r.key),r]}));setSelected(r.key);toolkit.setLayerId(r.layer.id)},notify:setNotice,fail});
 useViewportPreview({client,org,pid,map,ready,enabled:loading&&!performance&&spatialRead&&!extension,layers:rendererLayers,rows:data.rows,hidden,views:workspace.layerViews,styleFor:toolkit.styleFor});
  useEffect(()=>{
    if(!org||!pid||!gisStarted)return;
    let stopped=false;
    let wake:ReturnType<typeof createCoalescedWake>;
    const schedule=(delay=250)=>wake.trigger(delay);
    const sync=async()=>{
      if(stopped)return;
      if(tileDataRef.current.loading||running.current||draftRef.current||toolkit.modeRef.current||advanced.activeRef.current||pro.activeRef.current){schedule(500);return;}
      const measurement=perf.current.start("sync");let succeeded=false;
      const active=()=>!stopped&&alive.current;
      try{
        const snapshot=tileDataRef.current.data;
        // Scoped access needs the original permission-filtered complete refresh.
        if(snapshot.restricted!==false){setFullReload(x=>x+1);return;}
        const [res,{permissions,access}]=await Promise.all([
          readWorkbenchLayers(client,org,pid,active),
          projectAccessFlight(client,cacheScope),
        ]);
        if(!active())return;
        const layers=res.items.filter(x=>x.lifecycle==="active");
        const prevById=new Map(snapshot.layers.map(l=>[l.id,l]));
        const permissionsChanged=access.restricted!==snapshot.restricted||[...permissions.permissions].sort().join("|")!==[...snapshot.permissions].sort().join("|");
        if(permissionsChanged){if(snapshot.restricted===false&&snapshot.permissions.includes("project.read")&&(access.restricted||!permissions.permissions.includes("project.read")))publishProjectAccessInvalidation(cacheScope);void clearSpatialCache(accountId,cacheScope);setData(fresh());}
        const previousEager=new Set(snapshot.layers.slice(0,WORKBENCH_EAGER_LAYER_LIMIT).map(layer=>layer.id));
        const eagerChanged=layers.slice(0,WORKBENCH_EAGER_LAYER_LIMIT).some(layer=>!previousEager.has(layer.id));
        if(permissionsChanged||eagerChanged||layers.length!==prevById.size||layers.some(l=>!prevById.has(l.id))){
          setFullReload(x=>x+1);return;
        }
        const changed=layers.filter(l=>{
          const prev=prevById.get(l.id)!;
          return prev.source.content_revision!==l.source.content_revision||prev.source.schema_revision!==l.source.schema_revision||prev.layer_revision!==l.layer_revision||JSON.stringify(prev.capabilities)!==JSON.stringify(l.capabilities);
        });
        if(!changed.length){if(snapshot.failedLayerRead&&snapshot.rows.length===0)setFullReload(x=>x+1);succeeded=true;return;}
        const updates=new Map<string,Row[]>();
        await parallelBounded(changed,2,async(l)=>{
          if(!active())return;
          const idx=layers.findIndex(x=>x.id===l.id),color=layerColor(l.name,idx);
          const rows:Row[]=[];
          if(idx<WORKBENCH_EAGER_LAYER_LIMIT&&l.capabilities.some(x=>x.name==="feature_read"&&x.available&&x.actor_authorized)&&!(performance&&tileEligible(l))){
            const oldRows=snapshot.rows.filter(r=>r.layer.id===l.id);
            let delta:Row[]|null=null;
            try{if(JSON.stringify(prevById.get(l.id)!.capabilities)===JSON.stringify(l.capabilities))delta=await incrementalLayerRows(client,org,pid,prevById.get(l.id)!,l,oldRows,color,active)}catch(e){if(isPermissionError(e))throw e;}
            if(delta!==null){measurement.counters.deltaLayers++;updates.set(l.id,delta);return;}
            let cursor:string|undefined;
            for(let page=0;page<20&&active();page++){
              measurement.counters.pages++;const r=await readSpatialFeatures(client,org,pid,l.id,{content_revision:l.source.content_revision,schema_revision:l.source.schema_revision,include_geometry:true,response_crs:4326,limit:1000,...(cursor?{after_feature_id:cursor}:{})});
              if(r.context.source_id!==l.source_id||r.context.project_id!==pid||r.context.response_crs?.code!==4326)throw Error("Phạm vi dữ liệu không khớp.");
              for(const f of r.items){const g=f.geometry_state==="present"&&f.geometry?.coordinate_reference.code===4326?{type:f.geometry.type,coordinates:f.geometry.coordinates} as Geometry:null;rows.push({key:featureKey(l.source_id,f.feature_id),layer:l,feature:f,geometry:g,color});}
              cursor=r.next_after_feature_id??undefined;if(!cursor)break;
            }
          }
          updates.set(l.id,rows);
        });
        if(!active())return;
        if(tileDataRef.current.loading||running.current||draftRef.current||toolkit.modeRef.current||advanced.activeRef.current||pro.activeRef.current){schedule(500);return;}
        const eagerIds=new Set(layers.slice(0,WORKBENCH_EAGER_LAYER_LIMIT).map(layer=>layer.id));
        for(const l of changed){const rows=updates.get(l.id);if(rows&&eagerIds.has(l.id)&&cacheAuthorized(access.restricted,permissions.permissions,l))void writeCache(cacheScope,l,rows,permissions.permissions);}
        fit.current="full";
        setData(prev=>({...prev,layers:layers.map(l=>updates.has(l.id)?l:prevById.get(l.id)!),rows:[...prev.rows.filter(r=>!updates.has(r.layer.id)),...Array.from(updates.values()).flat()]}));
        setNotice("Đã nhận cập nhật: "+changed.map(l=>l.name).join(", "));succeeded=true;
      }catch(e){
        if(active()){
          if(isPermissionError(e)){invalidateProjectAccess(client);publishProjectAccessInvalidation(cacheScope);void clearSpatialCache(accountId,cacheScope);setData(fresh());setFullReload(x=>x+1);}
          else {setNotice("Đang chờ đồng bộ lại…");schedule(2000);}
        }
      }finally{if(!stopped)measurement.finish(succeeded);}
    };
    wake=createCoalescedWake(sync);
    const trigger=()=>schedule();
    syncRequest.current=trigger;
    const es=new EventSource(client.url(projectApiPath(org,pid)+"/integration-hub/events"),{withCredentials:true});
    es.addEventListener("spatial_change",trigger);
    es.addEventListener("ready",()=>{if(tileDataRef.current.data.restricted===false)trigger()});
    const fallback=window.setInterval(()=>{if(tileDataRef.current.data.restricted===false)trigger()},15000);
    const onFocus=()=>{if(tileDataRef.current.data.restricted===false)trigger()};
    window.addEventListener("focus",onFocus);
    return()=>{stopped=true;wake.stop();es.close();window.clearInterval(fallback);window.removeEventListener("focus",onFocus);syncRequest.current=()=>{};};
  },[org,pid,performance,gisStarted]);
 const [aiDockOpen,setAiDockOpen]=useState(false);
 const [sceneDockHost,setSceneDockHost]=useState<HTMLDivElement|null>(null);
 const [spatialLayoutLock,setSpatialLayoutLock]=useState(false);
 const [toolbox,setToolbox]=useState(false),[special,setSpecial]=useState<RasterMethod|"survey"|"zonal"|"contour"|"profile"|"streams"|"polygonize"|"sentinel"|"modeler"|"terrain-engineering"|"georeference"|null>(null),[rasterBusy,setRasterBusy]=useState(false);
 const raster=useProjectRaster({client,org,pid,map,ready,allowed:gisStarted&&!data.restricted&&data.permissions.includes("project.read"),canWrite:gisStarted&&!data.restricted&&data.permissions.includes("project.edit"),storageKey:workspaceKey,notify:setNotice});
 useEffect(()=>{if(reload)void raster.refresh()},[reload]);
 useEffect(()=>{if(ready&&!loading&&!data.rows.length&&raster.items.length&&fit.current==="none"){fit.current="full";raster.zoom(raster.items[0])}},[ready,loading,data.rows.length,raster.items.length]);
 const localCommands=new Set(["MAPPAN","MAPSELECT","TOOLBOX","SURVEY","LAYER","LABEL","PLUGIN","UP","DOWN","HIDE","SHOW","LAYERS","ATTR","ZE","ZL","ZS","ZI","ZO","ZOOM","PAN","CLR","RELOAD","DIST","AREA","END","ESC","SNAP","WORKSPACE","BASE","SELRECT","SELPOLY","DESELECT","ORTHO","OSNAP","TILES"]);
 const scopeActions:Record<string,string[]>={MOVE:["geometry"],VERTEX:["geometry"],POINT:["create"],LINE:["create"],POLYGON:["create"],ERASE:["delete"],BULK:["attributes"],CALC:["attributes"],JOIN:["attributes"],SPLIT:["geometry","create"],MERGE:["geometry","delete"]};
 useEffect(()=>{if(!spatialRead&&special&&special!=="survey")setSpecial(null)},[spatialRead,special]);
 const [selectionSketch,setSelectionSketch]=useState<{layer:SpatialLayer;accept:(points:import("@openvietgis/spatial-workspace/digitizing").XY[])=>void}|null>(null);
 const cancelSketch=useCallback(()=>setSelectionSketch(null),[]);
 const [identifyOpen,setIdentifyOpen]=useState(false),[identifyResults,setIdentifyResults]=useState<IdentifyHit[]>([]);const identifyRef=useRef(false);identifyRef.current=identifyOpen&&spatialRead&&workspaceMode==="gis"&&!performance&&!loading&&!busy&&!draft&&!advanced.mode&&!pro.panel&&!toolkit.editingTool&&!special;
 useEffect(()=>{setIdentifyResults([]);if(!spatialRead||workspaceMode!=="gis"||performance)setIdentifyOpen(false)},[spatialRead,workspaceMode,performance,selectionPin]);
 const [comparisonOpen,setComparisonOpen]=useState(false),[temporalOpen,setTemporalOpen]=useState(false);
 const [cadPaneOpen,setCadPaneOpen]=useState(false);
 const [extraComparison,setExtraComparison]=useState<number[]>([]);
 const anyComparison=comparisonOpen||extraComparison.length>0;
 useEffect(()=>{if(!spatialRead||workspaceMode!=="gis"||performance){setComparisonOpen(false);setExtraComparison([]);setTemporalOpen(false)}},[spatialRead,workspaceMode,performance]);
 const editingProject=!!draft||!!advanced.mode||toolkit.editingTool;
 useEffect(()=>{
   leaveProject.current=()=>{
     if(busy||spatialLayoutLock||rasterBusy||running.current){setNotice("Hãy chờ tác vụ hoàn tất trước khi chuyển dự án.");return false}
     return !editingProject||window.confirm("Dự án đang được biên tập. Rời dự án và bỏ thao tác hiện tại?");
   };
   return ()=>{leaveProject.current=null};
 },[busy,spatialLayoutLock,rasterBusy,editingProject,leaveProject]);
 const specialDisabled=busy||loading||!!advanced.mode||!!pro.panel||!!draft||toolkit.editingTool||!!special||!!navigationImport;
 selectionAllowedRef.current=spatialRead&&workspaceMode==="gis"&&mouseMode==="select"&&!specialDisabled&&!selectionSketch;
 useEffect(()=>{selectionDragRef.current?.check()});
 useEffect(()=>{selectionDragRef.current?.cancel()},[selectionPin]);
 useEffect(()=>{if(selectionSketch&&(!table||tableScope!==selectionSketch.layer.id||!spatialRead||workspaceMode!=="gis"||performance||specialDisabled||!selectionLayerCurrent(data.layers.find(l=>l.id===selectionSketch.layer.id),selectionSketch.layer)))cancelSketch()},[selectionSketch,table,tableScope,spatialRead,workspaceMode,performance,specialDisabled,selectionPin,cancelSketch]);
 const importNavigationLayer=spatialEdit&&!specialDisabled&&!drawer&&!selectionSketch
  ? (file:File)=>{
   if(running.current)return;
   setError("");
   setNavigationImport(file);
  }
  : undefined;
 const launchSpecial=(value:NonNullable<typeof special>)=>{setToolbox(false);setSpecial(value)};
 // Trusted host navigation, not a plugin command or new permission.
 useEffect(()=>{
  const open=()=>{if(!spatialRead||specialDisabled||workspaceMode!=="gis"||performance)return false;setToolbox(false);setSpecial("georeference");return true};
  coreGeoref.current=open;return()=>{if(coreGeoref.current===open)coreGeoref.current=null};
 },[coreGeoref,spatialRead,specialDisabled,workspaceMode,performance]);
 const baseCommands=[
 {alias:"MAPPAN",label:"Di chuyển bản đồ",group:"Bản đồ",disabled:workspaceMode!=="gis"||busy||!!advanced.mode||!!pro.panel||!!draft||!!special||!!toolkit.editModal,run:()=>switchMouse("pan")},
 {alias:"MAPSELECT",label:"Chọn đối tượng",group:"Bản đồ",disabled:workspaceMode!=="gis"||busy||!!advanced.mode||!!pro.panel||!!draft||!!special||!!toolkit.editModal,run:()=>switchMouse("select")},
 {alias:"OPEN",label:commandSpec("project.open").labels.vi,group:"Dự án",run:openProject},{alias:"IDENTIFYALL",label:"Identify · thông tin nhiều lớp tại vị trí",group:"Bản đồ",disabled:!spatialRead||performance||workspaceMode!=="gis"||specialDisabled,run:()=>{setIdentifyResults([]);setIdentifyOpen(v=>!v)}},{alias:"MAPVIEW",label:"Bản đồ so sánh · khung phụ chỉ đọc",group:"Bản đồ",disabled:!spatialRead||performance||workspaceMode!=="gis"||specialDisabled,run:()=>{setTemporalOpen(false);setComparisonOpen(v=>!v)}},{alias:"TEMPORAL",label:"Temporal Controller · thời gian vector/raster",group:"Bản đồ",disabled:!spatialRead||performance||workspaceMode!=="gis"||specialDisabled,run:()=>{setComparisonOpen(false);setExtraComparison([]);setTemporalOpen(v=>!v)}},{alias:"TERRAIN",label:"Địa hình kỹ thuật · DEM, TIN, đào đắp, dòng chảy",group:"Phân tích",disabled:specialDisabled||!spatialRead,run:()=>launchSpecial("terrain-engineering")},{alias:"MODELER",label:"Processing Modeler · xây dựng quy trình GIS",group:"Phân tích",disabled:specialDisabled||!raster.canWrite,run:()=>launchSpecial("modeler")},{alias:"GEOREF",label:"Georeferencer · định vị ảnh TIFF bằng GCP",group:"Phân tích",disabled:specialDisabled||!spatialRead,run:()=>launchSpecial("georeference")},{alias:"RASTER",label:"Phân tích GeoTIFF / raster",group:"Phân tích",disabled:specialDisabled||!spatialRead,run:()=>launchSpecial("band")},{alias:"NDVI",label:"NDVI · thảm thực vật",group:"Phân tích",disabled:specialDisabled||!spatialRead,run:()=>launchSpecial("ndvi")},{alias:"NDWI",label:"NDWI · nước mặt",group:"Phân tích",disabled:specialDisabled||!spatialRead,run:()=>launchSpecial("ndwi")},{alias:"NDBI",label:"NDBI · khu xây dựng",group:"Phân tích",disabled:specialDisabled||!spatialRead,run:()=>launchSpecial("ndbi")},{alias:"HILLSHADE",label:"Đổ bóng địa hình DEM",group:"Phân tích",disabled:specialDisabled||!spatialRead,run:()=>launchSpecial("hillshade")},{alias:"RASTERCALC",label:"Raster Calculator",group:"Phân tích",disabled:specialDisabled||!raster.canWrite,run:()=>launchSpecial("calculator")},{alias:"RGB",label:"Tổ hợp màu RGB / đa phổ",group:"Phân tích",disabled:specialDisabled||!raster.canWrite,run:()=>launchSpecial("rgb")},{alias:"RASTERCLIP",label:"Cắt raster theo ranh giới",group:"Phân tích",disabled:specialDisabled||!raster.canWrite,run:()=>launchSpecial("clip")},{alias:"CHANGE",label:"Biến động raster hai thời điểm",group:"Phân tích",disabled:specialDisabled||!raster.canWrite,run:()=>launchSpecial("change")},{alias:"SLOPE",label:"Độ dốc địa hình",group:"Phân tích",disabled:specialDisabled||!raster.canWrite,run:()=>launchSpecial("slope")},{alias:"ASPECT",label:"Hướng dốc địa hình",group:"Phân tích",disabled:specialDisabled||!raster.canWrite,run:()=>launchSpecial("aspect")},{alias:"MOSAIC",label:"Ghép raster",group:"Phân tích",disabled:specialDisabled||!raster.canWrite,run:()=>launchSpecial("mosaic")},{alias:"RESAMPLE",label:"Đổi độ phân giải raster",group:"Phân tích",disabled:specialDisabled||!raster.canWrite,run:()=>launchSpecial("resample")},{alias:"RASTERWARP",label:"Chuyển hệ tọa độ raster (VN-2000, UTM…)",group:"Phân tích",disabled:specialDisabled||!raster.canWrite,run:()=>launchSpecial("reproject")},{alias:"CURVATURE",label:"Độ cong địa hình",group:"Phân tích",disabled:specialDisabled||!raster.canWrite,run:()=>launchSpecial("curvature")},{alias:"VIEWSHED",label:"Vùng nhìn thấy từ điểm quan sát",group:"Phân tích",disabled:specialDisabled||!raster.canWrite,run:()=>launchSpecial("viewshed")},{alias:"FLOWDIR",label:"Hướng dòng chảy D8",group:"Phân tích",disabled:specialDisabled||!raster.canWrite,run:()=>launchSpecial("flow_direction")},{alias:"FLOWACC",label:"Tích lũy dòng chảy",group:"Phân tích",disabled:specialDisabled||!raster.canWrite,run:()=>launchSpecial("flow_accumulation")},{alias:"WATERSHED",label:"Lưu vực từ DEM",group:"Phân tích",disabled:specialDisabled||!raster.canWrite,run:()=>launchSpecial("watershed")},{alias:"CUTFILL",label:"Khối lượng đào đắp từ DEM",group:"Phân tích",disabled:specialDisabled||!raster.canWrite,run:()=>launchSpecial("cut_fill")},{alias:"RECLASS",label:"Phân loại lại raster",group:"Phân tích",disabled:specialDisabled||!raster.canWrite,run:()=>launchSpecial("reclassify")},{alias:"RASTERIZE",label:"Vector sang raster",group:"Phân tích",disabled:specialDisabled||!raster.canWrite,run:()=>launchSpecial("rasterize")},{alias:"DEMPOINTS",label:"DEM từ điểm cao độ (IDW, TIN)",group:"Phân tích",disabled:specialDisabled||!raster.canWrite,run:()=>launchSpecial("interpolate")},{alias:"PROFILE",label:"Mặt cắt địa hình theo đường chọn",group:"Phân tích",disabled:specialDisabled||!spatialRead,run:()=>launchSpecial("profile")},{alias:"STREAMS",label:"Mạng dòng chảy từ DEM",group:"Phân tích",disabled:specialDisabled||!spatialRead,run:()=>launchSpecial("streams")},{alias:"POLYGONIZE",label:"Raster sang vùng vector",group:"Phân tích",disabled:specialDisabled||!spatialRead,run:()=>launchSpecial("polygonize")},{alias:"ZONAL",label:"Thống kê raster theo vùng",group:"Phân tích",disabled:specialDisabled||!spatialRead,run:()=>launchSpecial("zonal")},{alias:"CONTOUR",label:"Tạo đường đồng mức",group:"Phân tích",disabled:specialDisabled||!spatialRead,run:()=>launchSpecial("contour")},{alias:"SENTINEL",label:"Sentinel-2 · tìm ảnh và phân tích đa phổ",group:"Phân tích",disabled:specialDisabled||!raster.canWrite,run:()=>launchSpecial("sentinel")},{alias:"SURVEY",label:"Trắc địa · tọa độ phẳng VN-2000",group:"CAD",disabled:specialDisabled,run:()=>launchSpecial("survey")},{alias:"TOOLBOX",label:"Hộp công cụ xử lý",group:"Phân tích",disabled:busy||!!advanced.mode||!!pro.panel||!!draft||toolkit.editingTool,run:()=>setToolbox(v=>!v)},...toolkit.commands.map(c=>advanced.mode&&(advanced.mode==="vertex"||advanced.mode==="split")&&["UNDO","REDO"].includes(c.alias)?{...c,disabled:busy,run:()=>setNotice(c.alias==="UNDO"?advanced.undoDraft():advanced.redoDraft())}:(advanced.mode||pro.panel)&&!["ZI","ZO","ZE","ZL","ZS","ZOOM","PAN","HELP"].includes(c.alias)?{...c,disabled:true}:c),...advanced.commands.map(c=>pro.panel?{...c,disabled:true}:c),...pro.commands.map(c=>advanced.mode?{...c,disabled:true}:c)].map(c=>c.alias==="RELOAD"?{...c,disabled:specialDisabled,run:()=>{contribution.reset?.();setHidden(new Set());fit.current="none";refresh()}}:c.alias==="ATTR"?{...c,run:()=>{setTableScope("");setTable(t=>!t)}}:c).map(c=>c.alias==="PLOT"?{...c,disabled:!!pro.commands.find(x=>x.alias==="LAYOUT")?.disabled,run:()=>executeRegistered("LAYOUT")}:c).map(c=>special&&!["ZI","ZO","ZE","ZL","ZS","ZOOM","PAN","HELP",...(special!=="survey"?["LAYOUT"]:[])].includes(c.alias)?{...c,disabled:true}:c).map(c=>data.restricted&&!localCommands.has(c.alias)&&!(["UNDO","REDO"].includes(c.alias)&&(!!toolkit.mode||advanced.mode==="vertex"||advanced.mode==="split"))&&!(scopeActions[c.alias]?.every(a=>hasAction(["MOVE","VERTEX","ERASE","SPLIT","MERGE"].includes(c.alias)?row?.layer:toolkit.activeLayer,a)))?{...c,disabled:true}:c);

 const cancelCommand=()=>{if(busy||running.current||rasterBusy)return "Đang xử lý · không thể hủy";if(special){setSpecial(null);return "Đã đóng công cụ"}if(toolbox&&!advanced.mode&&!pro.panel&&!draft&&!toolkit.editingTool){setToolbox(false);return "Đã đóng hộp công cụ xử lý"}if(advanced.mode)return advanced.close()?"Đã hủy công cụ biên tập":"Chờ xác minh biên nhận · không thể hủy";if(pro.panel)return pro.close()?"Đã hủy công cụ":"Chờ xác minh biên nhận · không thể hủy";if(draft){if(draft.locked)return "Chờ xác minh biên nhận · không thể hủy";setDraft(null);return "Đã hủy di chuyển điểm"}const modal=visibleModal();if(modal&&!toolkit.layerModal&&!toolkit.editModal&&!drawer){(modal.querySelector('header button[aria-label="Đóng"]') as HTMLButtonElement|null)?.click();return "Đóng hộp thoại"}if(drawer){setDrawer("");setError("");return "Đã đóng hộp thoại"}const tool=toolkit.cancelInteraction();if(tool)return tool;setSelected("");setSelection(new Set());setMouseMode("select");if(map.current)map.current.getCanvas().style.cursor="";return "Command: sẵn sàng"};
 // The selected plugin is fixed for this keyed workspace mount. Its hook cannot
 // change until ProjectStudio remounts the workspace with a different plugin key.
 const useContribution=extension?.useStudio??useEmptyStudio;
 const contribution=useContribution({client,org,pid,uiScope:uiKey("plugin:"+ (extension?.id??"core")),data,row,selected,loading,busy,editing:!!draft||toolkit.editingTool||!!advanced.mode||!!pro.panel,revision:reload,action,refresh,fail,select:setSelected,goto,fit:()=>{fit.current="none"},resetLayers:()=>setHidden(new Set()),notify:setNotice});
 const commandDefinitions=bindCatalogCommands([...baseCommands,...pluginUICommands(extension?.id??"",contribution.actions??[],baseCommands,!spatialRead||workspaceMode!=="gis"||specialDisabled||rasterBusy,moduleName??extension?.id??"Plugin"),...partnerCommands(partnerTools,baseCommands,!spatialRead||workspaceMode!=="gis"||specialDisabled||rasterBusy)],semanticByAlias);
 const commands=useHostCommands(workspaceKey,commandDefinitions,setNotice);
 const commandsRef=useRef(commands);commandsRef.current=commands;
 const executeRegistered=(alias:string,args="")=>executeHostCommand(()=>commandsRef.current,alias,args,commandDisabledReason);
 const dispatchRegistered=(alias:string,args="")=>{void executeRegistered(alias,args).catch(e=>setNotice(e instanceof Error?e.message:String(e)))};
 const commandUnavailable=(alias:string)=>{const c=commands.find(x=>x.alias===alias);return !c||!!c.disabled};
 // QGIS display name: a meaningful attribute, else a short ordinal; never the internal UUID-like feature id.
 const label=(r:Row)=>contribution.label?.(r)??displayName(r,data.rows);
 const previewViews=useMemo(()=>toolkit.displayPreview?{...workspace.layerViews,[toolkit.displayPreview.id]:{...toolkit.displayPreview.view,selectable:workspace.layerViews[toolkit.displayPreview.id]?.selectable??true,locked:workspace.layerViews[toolkit.displayPreview.id]?.locked??false}}:workspace.layerViews,[workspace.layerViews,toolkit.displayPreview]);
 const visible=useMemo(()=>data.rows.filter(r=>!hidden.has(r.layer.id)&&matchesLayerView(r,previewViews[r.layer.id])&&(!contribution.filter||contribution.filter(r))),[data,hidden,contribution.mapRevision,previewViews]);
 const editingLayerId=editOn??(toolkit.mode&&toolkit.mode!=="distance"&&toolkit.mode!=="area"?toolkit.activeLayer?.id??null:null);
 useEffect(()=>{const src=map.current?.getSource("edit-vertices") as ml.GeoJSONSource|undefined;if(!ready||!src)return;const pts:{type:"Feature";geometry:{type:"Point";coordinates:number[]};properties:{sel:boolean}}[]=[];
  if(editingLayerId)for(const r of visible){if(r.layer.id!==editingLayerId||!r.geometry)continue;const sel=r.key===selected||selection.has(r.key);const walk=(a:unknown):void=>{if(pts.length>8000)return;if(Array.isArray(a)&&typeof a[0]==="number")pts.push({type:"Feature",geometry:{type:"Point",coordinates:(a as number[]).slice(0,2)},properties:{sel}});else if(Array.isArray(a))a.forEach(walk)};walk((r.geometry as {coordinates?:unknown}).coordinates)}
  src.setData({type:"FeatureCollection",features:pts} as never)},[ready,editingLayerId,visible,selected,selection]);
 useEffect(()=>{
   const getMap=()=>{if(!alive.current||!map.current||!ready||loading||busy||running.current||data.restricted!==false||!data.permissions.includes("project.read")||draftRef.current||toolkit.modeRef.current||advanced.activeRef.current||pro.activeRef.current)throw Error("Bản đồ hoặc quyền truy cập không sẵn sàng.");return map.current};
   const getPartnerMap=()=>{if(workspaceModeRef.current!=="gis")throw Error("Công cụ đối tác chỉ khả dụng trong GIS.");return getMap()};
   const bridge:PartnerMapBridge={
     snapshot:async()=>{
       const m=getPartnerMap();
       await new Promise<void>((resolve,reject)=>{
         const cleanup=()=>{clearTimeout(timer);m.off("render",check);m.off("moveend",check)};
         const check=()=>{
           try{
             if(getPartnerMap()!==m)throw Error("Bản đồ đã thay đổi.");
             if(m.isStyleLoaded()&&!m.isMoving()){cleanup();resolve()}
           }catch(error){cleanup();reject(error)}
         };
         const timer=setTimeout(()=>{cleanup();reject(Error("Chờ bản đồ tải và dừng di chuyển."))},5000);
         m.on("render",check);m.on("moveend",check);m.triggerRepaint();check();
       });
       // Read in the render callback, before WebGL discards its drawing buffer.
       // No preserveDrawingBuffer overhead and no capture of surrounding DOM.
       return new Promise<{data:string;width:number;height:number}>((resolve,reject)=>{
         const cleanup=()=>{clearTimeout(timer);m.off("render",capture)};
         const capture=()=>{
           cleanup();
           try{
             if(getPartnerMap()!==m||!m.isStyleLoaded()||m.isMoving())throw Error("Bản đồ đã thay đổi.");
             const src=m.getCanvas();if(!src.width||!src.height)throw Error("Canvas không khả dụng.");
             const cv=document.createElement("canvas");
             for(const limit of [1024,768,512,384]){
               const ratio=Math.min(1,limit/Math.max(src.width,src.height));
               cv.width=Math.round(src.width*ratio);cv.height=Math.round(src.height*ratio);
               if(cv.width<64||cv.height<64)continue;
               const ctx=cv.getContext("2d");if(!ctx)throw Error("Không thể đọc ảnh bản đồ.");
               ctx.fillStyle="#fff";ctx.fillRect(0,0,cv.width,cv.height);ctx.drawImage(src,0,0,cv.width,cv.height);
               const url=cv.toDataURL("image/jpeg",.72),prefix="data:image/jpeg;base64,";
               if(url.startsWith(prefix)&&url.length-prefix.length<=80000){resolve({data:url.slice(prefix.length),width:cv.width,height:cv.height});return}
             }
             throw Error("Ảnh bản đồ vượt giới hạn.");
           }catch(e){reject(e)}
         };
         const timer=setTimeout(()=>{cleanup();reject(Error("Không nhận được khung hình bản đồ."))},3000);
         m.on("render",capture);m.triggerRepaint();
       });
     },
     view:()=>{const m=getPartnerMap(),c=m.getCenter().wrap(),b=m.getBounds();return {crs:"EPSG:4326",center:[c.lng,c.lat],bbox:[b.getWest(),b.getSouth(),b.getEast(),b.getNorth()],zoom:m.getZoom()}},
     selection:()=>{const m=getPartnerMap();const layerView=row&&workspace.layerViews[row.layer.id];if(!row||!visible.some(r=>r.key===row.key)||!row.layer.capabilities.some(c=>c.name==="feature_read"&&c.actor_authorized&&c.available)||(layerView&&(m.getZoom()<layerView.minZoom||m.getZoom()>=layerView.maxZoom)))throw Error("Chọn một đối tượng đang hiển thị và có quyền đọc.");return {crs:"EPSG:4326",geometry:shareGeometry(row.geometry)}},
     navigate:target=>{const m=getPartnerMap();fit.current="full";m.easeTo({center:[target.longitude,target.latitude],zoom:target.zoom,duration:500});},
     overlay:input=>{getPartnerMap();setPartnerOverlayData(input)},clearOverlay:()=>setPartnerOverlayData(null),
     workspace:(method,args,checkSession)=>executeWorkspace({client,org,pid,guard:(minSeconds)=>{checkSession(minSeconds);getMap()},refresh,renderLayout:(document,format,guard)=>renderAiLayout(getMap(),document,format,toolkit.ordered.filter(l=>!hidden.has(l.id)).map(l=>({name:l.name,color:toolkit.styleFor(l).color})),guard),visibility:(id,show)=>setHidden(prev=>{const next=new Set(prev);if(show)next.delete(id);else next.add(id);return next}),select:(id,ids)=>{const selectedRows=visible.filter(r=>r.layer.id===id&&ids.includes(r.feature.feature_id));if(selectedRows.length!==ids.length)throw Error("Đối tượng chưa tải hoặc chưa hiển thị");toolkit.setLayerId(id);setSelection(new Set(selectedRows.map(r=>r.key)));setSelected(selectedRows[0]?.key??"")},overlay:input=>{const cleaned=partnerOverlay(input);if(!cleaned)throw Error("Hình học xem trước không hợp lệ");setPartnerOverlayData(cleaned)}},method,args)
   };partnerBridge.current=bridge;
   return()=>{if(partnerBridge.current===bridge)partnerBridge.current=null};
 },[partnerBridge,ready,loading,busy,data,row,visible,workspace.layerViews,toolkit.modeRef,toolkit.setLayerId,advanced.activeRef,pro.activeRef,org,pid]);
 useEffect(()=>{
   const m=map.current;if(!ready||!m)return;
   const entries:{key:string;overlay:PartnerOverlay}[]=[];
   if(data.restricted===false&&data.permissions.includes("project.read")){
     for(const c of savedContributions){const overlay=partnerOverlay(c.document.overlay);if(overlay&&/^[a-zA-Z0-9-]{1,80}$/.test(c.manifest_id))entries.push({key:"ovg-partner-saved-"+c.manifest_id,overlay})}
     if(partnerOverlayData)entries.push({key:"ovg-partner-overlay",overlay:partnerOverlayData});
   }
   const remove=()=>{for(const {key} of entries){for(const suffix of ["-fill","-line","-point"])if(m.getLayer(key+suffix))m.removeLayer(key+suffix);if(m.getSource(key))m.removeSource(key)}};
   const render=()=>{if(!m.getStyle())return;remove();for(const {key,overlay} of entries){m.addSource(key,{type:"geojson",data:overlay.geojson});
     m.addLayer({id:key+"-fill",type:"fill",source:key,filter:["==",["geometry-type"],"Polygon"],paint:{"fill-color":"#8b5cf6","fill-opacity":.26}});
     m.addLayer({id:key+"-line",type:"line",source:key,filter:["in",["geometry-type"],["literal",["LineString","Polygon"]]],paint:{"line-color":"#7c3aed","line-width":3,"line-dasharray":[2,1]}});
     m.addLayer({id:key+"-point",type:"circle",source:key,filter:["==",["geometry-type"],"Point"],paint:{"circle-color":"#7c3aed","circle-radius":8,"circle-stroke-color":"#fff","circle-stroke-width":2}});
   }};render();m.on("style.load",render);return()=>{m.off("style.load",render);if(map.current===m)remove()};
 },[partnerOverlayData,savedContributions,ready,data.restricted,data.permissions]);
 const orderedIds=useMemo(()=>{const ids=toolkit.ordered.map(l=>l.id),preferred=(workspace.renderOrder??[]).filter(id=>ids.includes(id));return [...preferred,...ids.filter(id=>!preferred.includes(id))]},[toolkit.ordered,workspace.renderOrder]);
 const countsByLayer=useMemo(()=>{const visibleCounts:Record<string,number>={},selectedCounts:Record<string,number>={};for(const r of visible){visibleCounts[r.layer.id]=(visibleCounts[r.layer.id]??0)+1}for(const r of data.rows)if(selection.has(r.key)||r.key===selected)selectedCounts[r.layer.id]=(selectedCounts[r.layer.id]??0)+1;return {visibleCounts,selectedCounts}},[visible,data.rows,selection,selected]);
 const renderLayerSignature=layerRangeKey(layerRanges(orderedIds,workspace.layerViews));
 const layerRank=useMemo(()=>rankMap(orderedIds),[orderedIds]);
 const comparisonLayers=useMemo(()=>toolkit.ordered.filter(l=>l.lifecycle==="active"&&l.capabilities.some(c=>c.name==="feature_read"&&c.available&&c.actor_authorized)).map(l=>({id:l.id,name:l.name,min:workspace.layerViews[l.id]?.minZoom??0,max:workspace.layerViews[l.id]?.maxZoom??24})),[toolkit.ordered,workspace.layerViews]);
 const comparisonTemplates=useMemo(()=>style.layers.filter(l=>["point","marker","heatmap","line","line-casing","polygon","polygon-pattern","boundary"].includes(l.id)),[]);
 const renderedRanges=useRef<{map:ml.Map|null;ranges:LayerRange[]}>({map:null,ranges:[]});
 const rowsByLayer=useMemo(()=>groupByLayer(data.rows),[data.rows]);
 const heatMaxima=useMemo(()=>{const out=new Map<string,number>(),p=toolkit.displayPreview;for(const [id,v] of Object.entries(workspace.layerViews))if(v.renderer==="heatmap")out.set(id,heatMaximum(v,rowsByLayer.get(id)??[]));if(p?.view.renderer==="heatmap")out.set(p.id,heatMaximum(p.view,rowsByLayer.get(p.id)??[]));return out},[workspace.layerViews,toolkit.displayPreview,rowsByLayer]);
 const withSymbols=(r:{layer:{id:string};geometry:Geometry|null;feature:{attributes:Record<string,unknown>}},v:LayerView|undefined,p:Record<string,unknown>)=>({...p,...symbolProperties(v,r.geometry?.type.replace("Multi",""),String(p.color),r.feature.attributes,heatMaxima.get(r.layer.id)??0)});
 const collection=useMemo<FeatureCollection>(()=>({type:"FeatureCollection",features:visible.filter(r=>r.geometry&&!(performance&&tileEligible(r.layer))).sort((a,b)=>toolkit.layerOrder.length?(layerRank.get(b.layer.id)??0)-(layerRank.get(a.layer.id)??0):(contribution.rank?.(a)??(a.geometry?.type==="Polygon"?0:a.geometry?.type==="LineString"?1:2))-(contribution.rank?.(b)??(b.geometry?.type==="Polygon"?0:b.geometry?.type==="LineString"?1:2))).map(r=>{const preview=toolkit.displayPreview?.id===r.layer.id?toolkit.displayPreview:null,style=preview?.style??toolkit.styleFor(r.layer),v=preview?{...preview.view,selectable:workspace.layerViews[r.layer.id]?.selectable??true}:workspace.layerViews[r.layer.id],custom=v?.renderer==="single"||v?.renderer==="categorized"||v?.renderer==="graduated"||v?.renderer==="rules";return {type:"Feature",id:r.layer.id+":"+r.key,geometry:r.geometry!,properties:withSymbols(r,v,{key:r.key,layerId:r.layer.id,color:style.color,selected:false,opacity:style.opacity*(v?.opacity??1),selectable:v?.selectable!==false,strokeWidth:style.width,width:style.width,radius:style.radius,lineCasing:v?.renderer==="single"&&!!v.lineCasing,casingColor:v?.lineCasing?.color??"#000000",casingExtra:v?.lineCasing?.extraWidth??0,...contribution.paint?.(r),...(custom?{color:v.renderer==="categorized"?categoryColor(categoryKey(r.feature.attributes[v.categoryField]),v):v.renderer==="graduated"?gradColor(gradClassIndex(r.feature.attributes[v.gradField],v.gradBreaks),v):v.renderer==="rules"?ruleFor(r.feature.attributes,v.rules??[],r.layer.source.schema.fields)?.color??style.color:style.color,opacity:style.opacity*(v?.opacity??1),selectable:v?.selectable!==false,strokeWidth:style.width,width:style.width,radius:style.radius}:{}),...dataDefinedPaint(v?.dataDefined,r.feature.attributes,r.layer.source.schema.fields,v?.opacity??1)})}})}),[visible,performance,contribution.mapRevision,toolkit.styles,toolkit.layerOrder,workspace.layerViews,toolkit.displayPreview,layerRank,heatMaxima]);
 // The comparison map has no cluster sources, so clustered points are unhidden there; heat points stay in its heatmap.
 const comparisonData=useMemo<FeatureCollection>(()=>{if(!anyComparison||!spatialRead||performance)return {type:"FeatureCollection",features:[]};const pins=new Map(data.layers.filter(l=>l.lifecycle==="active"&&l.capabilities.some(c=>c.name==="feature_read"&&c.available&&c.actor_authorized)).map(l=>[l.id,l]));const keys=new Set(visible.filter(r=>{const l=pins.get(r.layer.id);return !!l&&l.source_id===r.layer.source_id&&l.source.content_revision===r.layer.source.content_revision&&l.source.schema_revision===r.layer.source.schema_revision}).map(r=>r.layer.id+":"+r.key));return {type:"FeatureCollection",features:collection.features.filter(f=>typeof f.id==="string"&&keys.has(f.id)).map(f=>({...f,properties:{...f.properties,selected:f.properties?.key===selected||selection.has(String(f.properties?.key)),pointHidden:f.properties?.heat===true}}))}},[anyComparison,spatialRead,performance,data.layers,visible,collection,selected,selection]);
 useEffect(()=>{
  const m=map.current;if(!ready||!m)return;
  const templates=style.layers.filter(l=>["point","marker","heatmap","line","line-casing","polygon","polygon-pattern","boundary"].includes(l.id));
  const next=JSON.parse(renderLayerSignature) as LayerRange[];
  const key=(id:string,t:string)=>"data-layer-"+id+"-"+t;
  const previous=renderedRanges.current.map===m?renderedRanges.current.ranges:[];
  const plan=renderPlan(previous,next),before=m.getLayer("core-sketch-fill")?"core-sketch-fill":undefined;
  for(const t of templates)m.setLayoutProperty(t.id,"visibility",next.length?"none":"visible");
  for(const id of plan.remove)for(const t of templates)if(m.getLayer(key(id,t.id)))m.removeLayer(key(id,t.id));
  let repaired=false;
  for(const l of [...next].reverse())for(const t of templates){
   const id=key(l.id,t.id);
   if(!m.getLayer(id)){m.addLayer({...t,id,minzoom:l.min,maxzoom:l.max,filter:["all",(t as ml.FillLayerSpecification).filter,["==",["get","layerId"],l.id]]} as ml.LayerSpecification,before);repaired=true}
  }
  for(const l of plan.ranges)for(const t of templates)m.setLayerZoomRange(key(l.id,t.id),l.min,l.max);
  if(plan.reorder||repaired)for(const l of [...next].reverse())for(const t of templates)m.moveLayer(key(l.id,t.id),before);
  renderedRanges.current={map:m,ranges:next};
  // Clustered layers draw unclustered points from their own ovg-cluster-* layers; every consumer skips ids not on the map.
  renderLayers.current=[...next].reverse().flatMap(l=>[...templates.filter(t=>t.id!=="boundary"&&t.id!=="line-casing"&&t.id!=="heatmap").map(t=>key(l.id,t.id)),"ovg-cluster-"+l.id+"-point","ovg-cluster-"+l.id+"-marker"]);
 },[ready,renderLayerSignature]);
  // SPEC 093: per-layer dash and heatmap paint are layer constants, re-applied when the per-layer copies are rebuilt.
  const viewOf=(id:string)=>toolkit.displayPreview?.id===id?toolkit.displayPreview.view:workspace.layerViews[id];
  const symbolPaintKey=JSON.stringify(orderedIds.map(id=>{const v=viewOf(id);return [id,layerDash(v)??null,v?.heatmap?.radius??20,v?.heatmap?.intensity??1]}));
  useEffect(()=>{
   const m=map.current;if(!ready||!m)return;
   for(const [id,dash,radius,intensity] of JSON.parse(symbolPaintKey) as [string,number[]|null,number,number][]){
    for(const t of ["line","boundary"]){const l="data-layer-"+id+"-"+t;if(m.getLayer(l))m.setPaintProperty(l,"line-dasharray",dash??undefined)}
    const h="data-layer-"+id+"-heatmap";if(m.getLayer(h)){m.setPaintProperty(h,"heatmap-radius",radius);m.setPaintProperty(h,"heatmap-intensity",intensity)}
   }
  },[ready,renderLayerSignature,symbolPaintKey]);
  // SPEC 093: configurable point clusters on the normal map. Each clustered layer gets its own GeoJSON source.
  const clusterKey=JSON.stringify(orderedIds.flatMap(id=>{const v=viewOf(id),l=toolkit.ordered.find(x=>x.id===id);if(!v?.cluster||v.renderer==="heatmap"||!l)return [];const color=(toolkit.displayPreview?.id===id?toolkit.displayPreview.style:toolkit.styleFor(l)).color;return [{id,...v.cluster,min:v.minZoom,max:v.maxZoom,color}]}));
  const clusterData=useMemo(()=>clusterPoints(collection.features,new Set((JSON.parse(clusterKey) as {id:string}[]).map(s=>s.id))),[clusterKey,collection]);
  const clusters=useRef<{map:ml.Map|null;keys:Map<string,string>;click:Map<string,(e:ml.MapMouseEvent&{features?:ml.MapGeoJSONFeature[]})=>void>}>({map:null,keys:new Map(),click:new Map()});
  useEffect(()=>{
   const m=map.current;if(!ready||!m)return;const st=clusters.current;if(st.map!==m){st.map=m;st.keys.clear();st.click.clear()}
   const specs=JSON.parse(clusterKey) as {id:string;radius:number;maxZoom:number;minPoints:number;min:number;max:number;color:string}[],want=new Map(specs.map(s=>[s.id,JSON.stringify(s)]));
   const layerIds=(src:string)=>[src+"-marker",src+"-point",src+"-count",src];
   for(const [id,key] of [...st.keys]){
    const src="ovg-cluster-"+id;if(want.get(id)===key&&m.getSource(src))continue;
    const click=st.click.get(id);if(click)m.off("click",src,click);
    for(const l of layerIds(src))if(m.getLayer(l))m.removeLayer(l);if(m.getSource(src))m.removeSource(src);st.keys.delete(id);st.click.delete(id);
   }
   const before=m.getLayer("core-sketch-fill")?"core-sketch-fill":undefined,point=style.layers.find(l=>l.id==="point")!,marker=style.layers.find(l=>l.id==="marker")!;
   for(const s of specs){
    const src="ovg-cluster-"+s.id,data:FeatureCollection={type:"FeatureCollection",features:clusterData.get(s.id)??[]},existing=m.getSource(src) as ml.GeoJSONSource|undefined;
    if(existing){existing.setData(data);continue}
    m.addSource(src,{type:"geojson",data,cluster:true,clusterRadius:s.radius,clusterMaxZoom:s.maxZoom,clusterMinPoints:s.minPoints});
    const zoom={minzoom:s.min,maxzoom:s.max};
    m.addLayer({id:src,type:"circle",source:src,filter:["has","point_count"],...zoom,paint:{"circle-color":s.color,"circle-opacity":.85,"circle-radius":["step",["get","point_count"],13,10,17,100,22,1000,28],"circle-stroke-color":"#ffffff","circle-stroke-width":2}},before);
    m.addLayer({id:src+"-count",type:"symbol",source:src,filter:["has","point_count"],...zoom,layout:{"icon-image":["concat","ovg-count/",["to-string",["get","point_count_abbreviated"]]],"icon-allow-overlap":true,"icon-ignore-placement":true}},before);
    // shortcut: selection highlight uses feature-state on "core", so unclustered points here do not show it; add a state mirror if users need it.
    m.addLayer({...point,id:src+"-point",source:src,filter:["!",["has","point_count"]],...zoom} as ml.LayerSpecification,before);
    m.addLayer({...marker,id:src+"-marker",source:src,filter:["all",["!",["has","point_count"]],["to-boolean",["get","markerImage"]]],...zoom} as ml.LayerSpecification,before);
    const click=(e:ml.MapMouseEvent&{features?:ml.MapGeoJSONFeature[]})=>{const f=e.features?.[0],cluster=f?.properties?.cluster_id,source=m.getSource(src) as ml.GeoJSONSource|undefined;if(!f||typeof cluster!=="number"||!source||f.geometry.type!=="Point")return;const center=f.geometry.coordinates as [number,number];source.getClusterExpansionZoom(cluster).then(z=>m.easeTo({center,zoom:z}),()=>{})};
    m.on("click",src,click);st.click.set(s.id,click);st.keys.set(s.id,want.get(s.id)!);
   }
  },[ready,clusterKey,clusterData]);
 const [sentinelBusy,setSentinelBusy]=useState(false),[sentinelError,setSentinelError]=useState("");
 const selectSentinelMonth=async(month:string)=>{if(sentinelBusy)return;const m=map.current;if(!m)return;setSentinelBusy(true);setSentinelError("");try{const c=m.getCenter(),scene=await findSentinelScene(month,c.lng,c.lat);updatePrefs({sentinelScene:scene,basemapProvider:"sentinel-month",basemap:true});setNotice("Sentinel-2 · "+scene.captured+" · "+scene.clouds.toFixed(1)+"% mây toàn cảnh")}catch(e){setSentinelError(e instanceof Error?e.message:"Không tải được kho ảnh.")}finally{setSentinelBusy(false)}};
 const appliedBasemap=useRef("google-hybrid");
 useEffect(()=>{const m=map.current;if(!ready||!m?.getLayer("basemap"))return;const b=getBasemap(workspace.basemapProvider==="sentinel-month"&&!workspace.sentinelScene?"google-hybrid":workspace.basemapProvider),scene=b.id==="sentinel-month"?workspace.sentinelScene:undefined,key=scene?b.id+":"+scene.item:b.id,tiles=scene?sentinelTiles(scene):b.tiles;if(appliedBasemap.current!==key){m.removeLayer("basemap");m.removeSource("basemap");m.addSource("basemap",{type:"raster",tiles:[tiles],tileSize:256,maxzoom:b.maxzoom,attribution:b.attribution});const before=m.getStyle().layers.find(l=>l.id!=="bg")?.id;m.addLayer({id:"basemap",type:"raster",source:"basemap",paint:{"raster-opacity":1}},before);appliedBasemap.current=key}m.setLayoutProperty("basemap","visibility",workspace.basemap?"visible":"none")},[ready,workspace.basemap,workspace.basemapProvider,workspace.sentinelScene]);
 const appliedSelection=useRef<{map:ml.Map|null;ids:Set<string>}>({map:null,ids:new Set()});
 const selectedRenderIds=useMemo(()=>new Set(visible.filter(r=>r.key===selected||selection.has(r.key)).map(r=>r.layer.id+":"+r.key)),[visible,selected,selection]);
 useEffect(()=>{const m=map.current;if(!ready||!m||!m.getSource("core"))return;const prev=appliedSelection.current.map===m?appliedSelection.current.ids:new Set<string>();for(const id of prev)if(!selectedRenderIds.has(id))m.removeFeatureState({source:"core",id},"selected");for(const id of selectedRenderIds)if(!prev.has(id))m.setFeatureState({source:"core",id},{selected:true});appliedSelection.current={map:m,ids:selectedRenderIds}},[ready,selectedRenderIds]);
 const renderQueue=useRef<{source:ml.GeoJSONSource|null;applied:FeatureCollection|null;pending:FeatureCollection|null;running:boolean}>({source:null,applied:null,pending:null,running:false});
 useEffect(()=>{
   if(!ready||!map.current)return;
   const source=map.current.getSource("core") as ml.GeoJSONSource|undefined;
   if(!source)return;
   const q=renderQueue.current;
   if(q.source!==source){renderQueue.current={source,applied:null,pending:null,running:false};}
   const state=renderQueue.current;state.pending=collection;
   if(!state.running){state.running=true;void (async()=>{
     try{
       while(state.pending&&alive.current&&renderQueue.current===state){
         const next=state.pending;state.pending=null;
         const metric=perf.current.start("render");
         const diff=state.applied?renderDiff(state.applied.features,next.features):null;
         try{
           if(!diff||diff.add.length+diff.remove.length+diff.update.length>Math.max(1000,next.features.length/4)){await source.setData(next);}
           else if(diff.add.length||diff.remove.length||diff.update.length){await source.updateData(diff);}
           state.applied=next;metric.finish();
         }catch{metric.finish(false);state.applied=null;if(alive.current&&renderQueue.current===state){await source.setData(next);state.applied=next;}}
       }
     }catch{state.applied=null;}finally{state.running=false;}
   })();}
 },[ready,collection]);
 useEffect(()=>{if(!ready||!map.current)return;if((fit.current==="none"||(!loading&&fit.current==="partial"))&&collection.features.length){const bounds=new ml.LngLatBounds();const visit=(a:unknown)=>{if(Array.isArray(a)){if(typeof a[0]==="number"&&typeof a[1]==="number")bounds.extend([a[0],a[1]]);else a.forEach(visit)}};const target=contribution.focus?.(collection,visible)??collection.features;(target.length?target:collection.features).forEach(f=>{if("coordinates" in f.geometry)visit(f.geometry.coordinates)});if(!bounds.isEmpty()){map.current.fitBounds(bounds,{padding:{top:75,bottom:45,left:45,right:45},maxZoom:17,duration:0});fit.current=loading?"partial":"full"}}},[ready,collection,loading,contribution.mapRevision]);
 const groups=contribution.layerGroups??[];
 const pluginGroups=new Map(groups.flatMap(g=>g.layers.map(l=>[l.id,g.label] as const)));
 const visibilityTopology:VisibilityPolicy={layers:toolkit.ordered.map(l=>({id:l.id,group:toolkit.layerGroups[l.id]??pluginGroups.get(l.id)})),exclusive:workspace.exclusive};
 visibilityPolicy.current=visibilityTopology;
 const visibilityTopologyKey=JSON.stringify(visibilityTopology);
 useEffect(()=>{setHidden(old=>old)},[visibilityTopologyKey,setHidden]);
 const setLayerVisibility=(show:string[],hide:string[])=>setHidden(old=>changeVisibility(old,visibilityPolicy.current,show,hide));
 const layerCategories=useMemo(()=>Object.fromEntries(data.layers.flatMap(l=>{const v=workspace.layerViews[l.id];return v?.renderer==="graduated"&&v.gradBreaks.length>1?[[l.id,gradLegend((rowsByLayer.get(l.id)??[]),v)]]:v?.renderer==="rules"?[[l.id,ruleLegend((rowsByLayer.get(l.id)??[]),v.rules??[],l.source.schema.fields,toolkit.styleFor(l).color).map(x=>({...x,key:x.key}))]]:v?.renderer==="categorized"?[[l.id,categoriesFor((rowsByLayer.get(l.id)??[]),v.categoryField).map(([key,count])=>({key,count,color:categoryColor(key,v)}))]]:[]})),[data.layers,rowsByLayer,workspace.layerViews,toolkit.styles]);
 const toggle=(ids:string[])=>setHidden(prev=>{const next=new Set(prev),hide=ids.some(id=>!prev.has(id));for(const id of ids)hide?next.add(id):next.delete(id);return next});
 const showTable=(l?:SpatialLayer)=>{setTableScope(l?.id??"");setTable(true)};const switchMouse=(mode:"pan"|"select")=>{if(advanced.activeRef.current||pro.activeRef.current)return;toolkit.cancelSketch();setMouseMode(mode);if(map.current)map.current.getCanvas().style.cursor=mode==="pan"?"grab":""};
 const searchEpoch=useRef(0),locatorRequest=useRef<AbortController|null>(null);
 const [searchBusy,setSearchBusy]=useState(false),[searchMessage,setSearchMessage]=useState("");
 const locatorReadable=data.restricted!==undefined&&data.permissions.includes("project.read");
 const locatorBlocked=busy||!!draft||!!advanced.mode||!!pro.panel||toolkit.editingTool||!ready||workspaceMode!=="gis";
 const locatorContext=useRef({data,drawer,locatorReadable,locatorBlocked});
 locatorContext.current={data,drawer,locatorReadable,locatorBlocked};

 const search=async(e:FormEvent|null,q=query)=>{
  e?.preventDefault();if(!q.trim())return;
  locatorRequest.current?.abort();
  const controller=new AbortController(),seq=++searchEpoch.current;
  const {signal}=controller;
  const pending=()=>alive.current&&!signal.aborted&&seq===searchEpoch.current;
  const current=()=>pending()&&locatorContext.current.locatorReadable&&locatorContext.current.data.restricted===data.restricted;
  locatorRequest.current=controller;
  setResults([]);setError("");setSearchMessage("");setDrawer("search");setSearchBusy(true);
  try{
   const osm=/^(?:place|địa chỉ|dia chi|địa điểm|dia diem)\s*:\s*(.*)$/iu.exec(q.trim());
   if(osm){
    const term=osm[1]!.trim();
    if(term.length<2){setSearchMessage("Nhập ít nhất 2 ký tự địa chỉ.");return}
    const center=navigationCenter(),params=new URLSearchParams({q:term});
    if(center){params.set("lon",String(center[0]));params.set("lat",String(center[1]))}
    try{
     const response=await client.request<Places>("/search?"+params,{signal,cache:"no-store"});
     if(pending()){
      setResults(response.items.filter(p=>validPoint(p.point)).map((p,i)=>({kind:"place",key:"osm:"+i,label:p.label,detail:p.source,point:p.point,place:p})));
      setSearchMessage(response.attribution);
     }
    }catch{if(pending())setSearchMessage("Dịch vụ địa chỉ OSM chưa sẵn sàng.")}
    return;
   }
   const parsed=parseLocator(q);
   if(parsed.kind==="invalid"){setSearchMessage(parsed.reason);return}
   if(parsed.kind==="coordinate"){setResults([{kind:"coordinate",key:"coordinate",label:parsed.point.join(", "),detail:"EPSG:4326 · kinh độ, vĩ độ",point:parsed.point}]);return}
   if(!locatorReadable){setSearchMessage("Không có quyền tìm dữ liệu dự án.");return}
   const hits=new Map<string,LocatorResult>();
   let remote;
   const requested=parsed.term.length>=2;
   if(requested){
    try{remote=await searchProjectLocator(client,org,pid,parsed.term,parsed.kind,signal)}
    catch(error){
     if(!pending())return;
     if(error instanceof ApiError){
      const payload=error.status===404?await error.readPayload():undefined;
      const missingRoute=error.status===404&&!payload?.detail&&!payload?.code&&!payload?.message;
      if(!missingRoute&&error.status!==429&&error.status<500)throw error;
     }
    }
   }
   if(!current())return;
   if(remote){
    if(remote.account_id!==accountId||remote.organization_id!==org||remote.project_id!==pid)throw Error("Phạm vi tìm kiếm đã thay đổi.");
    for(const item of remote.items){
     const key=item.kind==="layer"?item.layer_id:featureKey(item.source_id,item.feature_id);
     if(!key)continue;
     hits.set(item.kind+":"+key,{key,label:item.label,detail:item.kind==="layer"?"Lớp · Máy chủ":item.layer_name,remote:item});
    }
   }
   const latest=locatorContext.current.data,layers=latest.layers.filter(locatorLayerAllowed);
   if(!remote&&parsed.kind!=="feature"){
    for(const layer of layers.filter(l=>locatorMatches(l.name,parsed.term)).slice(0,40)){
     hits.set("layer:"+layer.id,{kind:"layer",key:layer.id,label:layer.name,detail:"Lớp đã tải"});
    }
   }
   if(parsed.kind!=="layer"){
    const ids=new Set(layers.map(l=>l.id));
    const loaded=latest.rows.filter(r=>ids.has(r.layer.id)),keys=new Set(loaded.map(r=>r.key));
    if(!remote){
     for(const row of loaded.filter(r=>locatorMatches([r.feature.feature_id,...Object.values(r.feature.attributes)].join(" "),parsed.term)).slice(0,100)){
      hits.set("feature:"+row.key,{key:row.key,label:label(row),detail:row.layer.name});
     }
    }
    if(contribution.search){
     try{
      const moduleHits=await contribution.search(parsed.term);
      if(!current()||locatorContext.current.data!==latest)return;
      for(const item of moduleHits.filter(item=>keys.has(item.key)).slice(0,100)){
       const key="feature:"+item.key,prior=hits.get(key);
       hits.set(key,{...prior,...item});
      }
     }catch{if(current())setSearchMessage("Nguồn tìm kiếm của mô-đun tạm thời chưa sẵn sàng.")}
    }
   }
   if(!current())return;
   if(remote?.truncated)setSearchMessage("Đã giới hạn kết quả. Hãy thu hẹp từ khóa để tìm thêm.");
   else if(!remote)setSearchMessage("Đang hiển thị kết quả từ dữ liệu đã tải trong dự án.");
   setResults([...hits.values()]);
  }catch(error){if(pending())fail(error)}
  finally{if(pending())setSearchBusy(false)}
 };

 const chooseLocator=async(r:LocatorResult)=>{
  if(locatorBlocked)return;
  if(r.remote){
   const hit=r.remote,controller=new AbortController(),seq=++searchEpoch.current;
   const {signal}=controller;
   const pending=()=>alive.current&&!signal.aborted&&seq===searchEpoch.current&&locatorContext.current.drawer==="search";
   const current=()=>pending()&&!locatorContext.current.locatorBlocked&&locatorContext.current.locatorReadable&&locatorContext.current.data.restricted===data.restricted;
   locatorRequest.current?.abort();locatorRequest.current=controller;
   setSearchBusy(true);setError("");
   try{
    const layer=await getSpatialLayer(client,org,pid,hit.layer_id,signal);
    if(!current())return;
    const existing=locatorContext.current.data.layers.find(l=>l.id===hit.layer_id);
    if(!matchesLocatorPin(layer,hit,org,pid)||(existing&&!matchesLocatorPin(existing,hit,org,pid)))throw Error("Kết quả đã đổi. Hãy tìm lại.");
    if(hit.kind==="feature")await openPinnedFeature(layer,hit.feature_id,current,{hit,signal});
    else{
     if(!existing)setData(d=>d.layers.some(l=>l.id===layer.id)?d:{...d,layers:[...d.layers,layer]});
     toolkit.setLayerId(layer.id);setHidden(old=>{const next=new Set(old);next.delete(layer.id);return next});
     await toolkit.zoomLayer(layer);
    }
    if(current())setDrawer("");
   }catch(error){if(current())fail(error)}
   finally{if(pending())setSearchBusy(false)}
   return;
  }
  if(r.kind==="place"&&r.place)navigationFly(r.place,false);
  else if(r.kind==="coordinate"&&r.point&&map.current){fit.current="full";map.current.easeTo({center:r.point,zoom:Math.max(15,map.current.getZoom())});flashPoint(map.current,r.point)}
  else if(r.kind==="layer"){const l=data.layers.find(l=>l.id===r.key&&locatorLayerAllowed(l));if(!l)return;toolkit.setLayerId(l.id);setHidden(old=>{const next=new Set(old);next.delete(l.id);return next});void toolkit.zoomLayer(l)}
  else{const f=data.rows.find(x=>x.key===r.key&&data.layers.some(l=>l.id===x.layer.id&&locatorLayerAllowed(l)&&l.source.content_revision===x.layer.source.content_revision));if(!f)return;setHidden(old=>{const next=new Set(old);next.delete(f.layer.id);return next});toolkit.setLayerId(f.layer.id);fit.current="full";goto(f.key)}
  setDrawer("");
 };
 useEffect(()=>{
  if(drawer!=="search"){locatorRequest.current?.abort();searchEpoch.current++;setSearchBusy(false);setResults([])}
 },[drawer]);
 useEffect(()=>()=>locatorRequest.current?.abort(),[]);
 const searchRef=useRef(search);searchRef.current=search;
 useEffect(()=>{const on=(e:Event)=>{setQuery(String((e as CustomEvent).detail??""));void searchRef.current(null,String((e as CustomEvent).detail??""))};window.addEventListener("ovg:search",on);return()=>window.removeEventListener("ovg:search",on)},[]);
 const openTileFeature=async(identity:SourceFeatureRef,signal:AbortSignal)=>{
  const base="/organizations/"+encodeURIComponent(org)+"/projects/"+encodeURIComponent(pid)+"/layers/"+encodeURIComponent(identity.layer_id);
  const pin=(l:SpatialLayer)=>l.id===identity.layer_id&&l.organization_id===org&&l.project_id===pid&&l.source_id===identity.source_id&&l.lifecycle==="active"&&(identity.layer_revision===undefined||l.layer_revision===identity.layer_revision)&&(identity.content_revision===undefined||l.source.content_revision===identity.content_revision)&&(identity.schema_revision===undefined||l.source.schema_revision===identity.schema_revision);
  const allowed=()=>{const v=tileDataRef.current;return alive.current&&!signal.aborted&&v.spatialRead&&!v.loading&&v.data.restricted===false&&v.data.permissions.includes("project.read")};
  if(!allowed())return false;
  const layer=await client.request<SpatialLayer>(base,{signal,cache:"no-store"});if(!allowed()||!pin(layer))return false;
  const detail=await client.request<SpatialFeatureDetail>(base+"/features/"+encodeURIComponent(identity.feature_id)+"?"+new URLSearchParams({content_revision:layer.source.content_revision,schema_revision:layer.source.schema_revision,include_geometry:"true",response_crs:"4326"}),{signal,cache:"no-store"});
  const c=detail.context,f=detail.feature,g=f.geometry;
  if(!allowed()||c.organization_id!==org||c.project_id!==pid||c.layer_id!==layer.id||c.source_id!==identity.source_id||c.content_revision!==layer.source.content_revision||c.schema_revision!==layer.source.schema_revision||c.response_crs?.code!==4326||f.feature_id!==identity.feature_id||f.geometry_state!=="present"||g?.coordinate_reference.code!==4326 )return false;
  const current=tileDataRef.current.data,existing=current.layers.find(l=>l.id===layer.id);if(existing&&(!pin(existing)||existing.layer_revision!==layer.layer_revision||existing.source.content_revision!==layer.source.content_revision||existing.source.schema_revision!==layer.source.schema_revision))return false;
  const key=featureKey(layer.source_id,f.feature_id),r:Row={key,layer,feature:f,geometry:{type:g.type,coordinates:g.coordinates} as Geometry,color:layerColor(layer.name,Math.max(0,current.layers.findIndex(l=>l.id===layer.id)))};
  const bounds=new ml.LngLatBounds();for(const point of (g.type==="Point"?[g.coordinates]:g.type==="LineString"?g.coordinates:g.coordinates.flat()))bounds.extend([point[0]!,point[1]!]);if(bounds.isEmpty())return false;
  fit.current="full";setData(d=>({...d,layers:d.layers.some(l=>l.id===layer.id)?d.layers:[...d.layers,layer],rows:[...d.rows.filter(x=>x.key!==key),r]}));setHidden(old=>{const next=new Set(old);next.delete(layer.id);return next});setSelected(key);toolkit.setLayerId(layer.id);if(map.current)map.current.jumpTo({center:bounds.getCenter(),zoom:Math.max(17,map.current.getZoom())});else{const center=bounds.getCenter();pendingLinkedCenter.current=[center.lng,center.lat];pendingLinkedIdentity.current=identity}setNotice("Đã chọn chính xác đối tượng GIS liên kết. Bộ lọc hiện tại được giữ nguyên.");return true;
 };
 // A cold CAD link may have been selected before a map existed. Revalidate it
 // once against the loaded GIS dataset, rather than trusting the old result.
 useEffect(()=>{
   if(!gisStarted||loading||!ready||!spatialRead||!pendingLinkedIdentity.current)return;
   const identity=pendingLinkedIdentity.current,abort=new AbortController();
   void openTileFeature(identity,abort.signal).then(ok=>{
     if(abort.signal.aborted)return;
     pendingLinkedIdentity.current=null;
     if(!ok){setSelected("");setNotice("Đối tượng GIS liên kết không còn đúng phiên bản hoặc quyền truy cập.")}
   }).catch(e=>{if(!abort.signal.aborted){pendingLinkedIdentity.current=null;setSelected("");fail(e)}});
   return()=>abort.abort();
 },[gisStarted,loading,ready,spatialRead,org,pid]);
 const qrAttempted=useRef(false);
 useEffect(()=>{
   if(qrAttempted.current||loading||!ready||!spatialRead)return;
   const focus=readHouseQrFocus();
   if(!focus||focus.organizationId!==org||focus.projectId!==pid)return;
   qrAttempted.current=true;
   const key=featureKey(focus.sourceId,focus.featureId);
   const target=data.rows.find(r=>r.key===key);
   if(target?.geometry){
     fit.current="full";
     setHidden(h=>{const v=new Set(h);v.delete(target.layer.id);return v});
     goto(key);
     setNotice("Đã mở công trình từ QR theo quyền truy cập GIS.");
     clearHouseQrFocus();
     return;
   }
   const layer=data.layers.find(l=>l.source_id===focus.sourceId&&l.lifecycle==="active"&&
     l.capabilities.some(c=>c.name==="feature_read"&&c.available&&c.actor_authorized));
   if(!layer){setNotice("Không tìm thấy lớp nhà hoặc bạn không có quyền đọc dữ liệu QR.");clearHouseQrFocus();return;}
   const controller=new AbortController();
   void openTileFeature({layer_id:layer.id,source_id:focus.sourceId,feature_id:focus.featureId},controller.signal)
     .then(ok=>setNotice(ok?"Đã mở công trình từ QR theo quyền truy cập GIS.":"Không thể mở công trình từ QR: không đủ quyền hoặc đối tượng đã thay đổi."))
     .catch(()=>setNotice("Không thể tra cứu đối tượng từ QR trên bản đồ."))
     .finally(clearHouseQrFocus);
 },[loading,ready,spatialRead,org,pid,data.rows,data.layers]);
 const layoutBlocked=spatialLayoutLock||!!selectionSketch||!!draft||toolkit.editingTool||!!advanced.mode||!!pro.panel||!!special||!!drawer||!!contribution.modal||busy||rasterBusy||running.current;
 const focusBlocked=workspaceMode!=="gis"||layoutBlocked;
 useEffect(()=>{if(focusBlocked)setMapFocus(false)},[focusBlocked]);
 useEffect(()=>{const frame=requestAnimationFrame(()=>{window.dispatchEvent(new Event("resize"))});return()=>cancelAnimationFrame(frame)},[mapFocus]);
 const layerPanel=toolkit.showLayers&&<QgisLayerDock adaptive area={workArea} openSource={tab=>{if(!spatialRead||specialDisabled)return;setDsmFile(null);setDsmTab(tab);open("layer")}} openConnections={openIntegrations} quickStyle={toolkit.quickStyle} visibleCounts={countsByLayer.visibleCounts} selectedCounts={countsByLayer.selectedCounts} tileMode={performance} preferenceScope={uiKey("layers")} mapZoom={mapZoom} inView={inView} rename={(l,name)=>void action(async()=>{await loadCsrfToken(client);await renameSpatialLayer(client,org,pid,l.id,{expected_revision:l.layer_revision,name});refresh()})} selectLayer={(l,mode)=>{const keys=data.rows.filter(r=>r.layer.id===l.id).map(r=>r.key),ks=new Set(keys);setSelection(prev=>mode==="all"?new Set([...prev,...keys]):mode==="none"?new Set([...prev].filter(k=>!ks.has(k))):new Set([...[...prev].filter(k=>!ks.has(k)),...keys.filter(k=>!prev.has(k))]))}} editors={layerEditors} taskCounts={layerTasks} assignLayer={canTask?l=>newTask({layer:{id:l.id,name:l.name}}):undefined} editingLayerId={editOn} stopEditing={()=>{if(editOn)window.dispatchEvent(new CustomEvent("ovg:edit-toggle",{detail:editOn}))}} toggleLabels={l=>{const v=workspace.layerViews[l.id];if(!v?.labelField&&!v?.labelRules?.length){toolkit.settings(l,"Nhãn");return}updatePrefs({layerViews:{...workspace.layerViews,[l.id]:{...v,labelHidden:!v.labelHidden}}})}} duplicate={l=>void action(async()=>{await createSpatialLayer(client,org,pid,{source_id:l.source_id,name:l.name+" (bản sao)"});setNotice("Đã nhân bản lớp "+l.name);refresh()})} exportLayer={()=>{try{sessionStorage.setItem("ovg:transfer-tab","export")}catch{/* storage unavailable */}toolkit.open("transfers")}} editLayer={l=>window.dispatchEvent(new CustomEvent("ovg:edit-toggle",{detail:l.id}))} tabs={false} side="left" userGroups={toolkit.layerGroups} groupLayers={toolkit.groupLayers} raster={raster} openRaster={()=>{if(!busy&&!draft&&!advanced.mode&&!pro.panel&&!special&&!toolkit.editingTool)launchSpecial("band")}} layers={toolkit.ordered} groups={groups} hidden={hidden} active={toolkit.activeLayer} styleFor={toolkit.styleFor} layerColor={(l,fallback)=>workspace.layerViews[l.id]?.renderer==="single"?fallback:workspace.layerViews[l.id]?.renderer==="categorized"?(layerCategories[l.id]?.[0]?.color??fallback):contribution.layerColor?.(l,fallback)??fallback} categories={layerCategories} views={workspace.layerViews} legend={contribution.legend} project={project.name} loading={loading} saveStatus={toolkit.saveStatus} select={toolkit.setLayerId} toggle={toggle} setVisibility={setLayerVisibility} showAll={()=>{setHidden(new Set());raster.all(true)}} hideAll={()=>{setHidden(new Set(data.layers.map(l=>l.id)));raster.all(false)}} zoom={l=>void toolkit.zoomLayer(l)} settings={toolkit.settings} manageAccess={openAccess?l=>requestAccess(l.id):undefined} exportScoped={data.restricted?exportScoped:undefined} remove={removeLayer} restricted={!!data.restricted} canRemove={!data.restricted&&data.permissions.includes("project.edit")&&!busy&&!draft&&!advanced.activeRef.current&&!pro.activeRef.current} move={toolkit.moveLayer} reorder={toolkit.reorderLayers} attrs={showTable} add={()=>dispatchRegistered("ADD")} catalog={()=>dispatchRegistered("LA")} external={()=>toolkit.open("external")} save={()=>dispatchRegistered("SAVE")} canWrite={toolkit.canWrite&&!busy} close={()=>toolkit.setShowLayers(false)} loadSources={async(after)=>{const result=await listSpatialSources(client,org,pid,{limit:100,...(after?{after_id:after}:{})});if(result.organization_id!==org||result.project_id!==pid||result.items.some(x=>x.organization_id!==org||x.project_id!==pid))throw Error("Danh mục không khớp dự án.");return {items:result.items,next_after_id:result.next_after_id}}} width={workspace.width} resize={width=>updatePrefs({width})} prefs={workspace} updatePrefs={updatePrefs} selectSentinelMonth={selectSentinelMonth} sentinelBusy={sentinelBusy} sentinelError={sentinelError}/>;
 const temporalPanel=temporalOpen&&spatialRead&&workspaceMode==="gis"&&!performance&&!loading&&ready&&<TemporalMapView key={workspaceKey+":temporal"} storageKey={workspaceKey+":temporal"} primary={map} layers={data.layers} rows={data.rows} collection={collection} templates={comparisonTemplates} rasters={raster.items} rasterTileUrl={id=>client.url("/organizations/"+encodeURIComponent(org)+"/projects/"+encodeURIComponent(pid)+"/raster/layers/"+encodeURIComponent(id)+"/tiles/{z}/{x}/{y}.png")} close={()=>setTemporalOpen(false)}/>;
 const comparisonPanel=comparisonOpen&&spatialRead&&workspaceMode==="gis"&&!performance&&ready&&<SecondaryMapView key={workspaceKey+":comparison"} storageKey={workspaceKey+":comparison"} primary={map} collection={comparisonData} layers={comparisonLayers} templates={comparisonTemplates} close={()=>setComparisonOpen(false)}/>;
 const modelerPanel=special==="modeler"&&<ProcessingModeler client={client} org={org} pid={pid} accountId={accountId} layers={data.layers} rasters={raster.items} close={()=>setSpecial(null)} onBusy={setRasterBusy} onRefresh={refresh} onRaster={r=>{fit.current="full";raster.add(r)}}/>;
 const processingPanel=toolbox&&!special&&!advanced.mode&&!pro.panel&&!draft&&!toolkit.editingTool&&<ProcessingToolbox client={client} storageKey={uiKey("processing")} commands={commands} organizationId={org} projectId={pid} close={()=>setToolbox(false)}/>;
 const aiPanel=aiDockOpen&&ready&&!loading&&spatialRead&&workspaceMode!=="cad"&&<AiCopilotPanel org={org} pid={pid} bridge={partnerBridge} mode={workspaceMode} docked onDismiss={()=>setAiDockOpen(false)}/>;
 const addComparison=()=>{if(!spatialRead||workspaceMode!=="gis"||performance||!ready||layoutBlocked)return;setTemporalOpen(false);if(!comparisonOpen){setComparisonOpen(true);return}setExtraComparison(old=>old.includes(2)?old.includes(3)?old:[...old,3]:[...old,2].sort())};
 const additionalMap=(id:number)=>extraComparison.includes(id)&&spatialRead&&workspaceMode==="gis"&&!performance&&ready&&<SecondaryMapView key={workspaceKey+":comparison-"+id} storageKey={workspaceKey+":comparison-"+id} primary={map} collection={comparisonData} layers={comparisonLayers} templates={comparisonTemplates} title={"Bản đồ so sánh "+id} close={()=>setExtraComparison(old=>old.filter(x=>x!==id))}/>;
 const mapPanel=<div className="qgis-map-region" data-testid="map-workspace" role="region" aria-label="Bản đồ GIS" ref={setToolbarHost}><div className="ovg-space-pan-hint" aria-hidden="true">Space · Rê chuột để di chuyển</div><div className="map" data-testid="map-canvas" ref={container} style={{visibility:workspaceMode==="3d"?"hidden":undefined}}/><span data-testid="map-engine-ready" data-ready={ready?"true":"false"} hidden/>{selectionSketch&&<SelectionSketch map={map} cancel={cancelSketch} finish={points=>{const s=selectionSketch;setSelectionSketch(null);if(s&&tableContext.current.open&&tableContext.current.scope===s.layer.id&&tableContext.current.data.restricted===false&&selectionLayerCurrent(tableContext.current.data.layers.find(l=>l.id===s.layer.id),s.layer))s.accept(points)}}/>}<LayerLabels map={map} ready={ready} rows={performance?visible.filter(r=>!tileEligible(r.layer)):visible} views={previewViews} selected={selected} selection={selection} activeLayerId={toolkit.activeLayer?.id} overrides={workspace.labelOverrides} onOverrides={v=>updatePrefs({labelOverrides:v})} editDisabled={specialDisabled||workspaceMode!=="gis"}/>{identifyOpen&&spatialRead&&workspaceMode==="gis"&&!performance&&!loading&&!specialDisabled&&<MultiIdentify hits={identifyResults} rows={visible} close={()=>{setIdentifyOpen(false);setIdentifyResults([])}}/>}<MapTips map={map} ready={ready} rows={visible} views={workspace.layerViews} renderLayers={renderLayers} disabled={!spatialRead||performance||workspaceMode!=="gis"||specialDisabled||identifyOpen}/>
 {navigation&&workspaceMode==="gis"&&spatialRead&&<aside className="ovg-map-navigation panel" aria-label="Tìm địa điểm và chỉ đường"><header><strong>Tìm địa điểm / Chỉ đường</strong><button type="button" aria-label="Đóng tìm địa điểm và chỉ đường" onClick={closeNavigation}>✕</button></header><NavigationPanel client={client} scope={{accountId,organizationId:org,projectId:pid}} center={navigationCenter} fly={navigationFly} importLayer={importNavigationLayer} showRoute={navigationRoute} showAreas={navigationAreas} clearRoute={()=>setRouteOverlay(null)} initial={navigation}/></aside>}<div className="live-map-top">{loading&&<span className="panel live-loading">Đang tải {data.rows.length.toLocaleString("vi-VN")} / {data.layers.reduce((n,l)=>n+(l.source.feature_count??0),0).toLocaleString("vi-VN")} đối tượng…</span>}</div>{contribution.panel}{contribution.toolbar}

 {!navigation&&!loading&&!data.rows.length&&!performance&&!raster.items.length&&<div className="live-map-empty panel"><span>◈</span><h3>Chưa có đối tượng bản đồ</h3><p>{data.layers.length?"Kiểm tra trạng thái lớp và quyền đọc.":"Thêm lớp từ nguồn dữ liệu của dự án."}</p><button className="primary" disabled={!!advanced.mode} onClick={()=>open("layer")}>＋ Thêm lớp dữ liệu</button></div>}
 {toolkit.overlay}{advanced.overlay}{pro.overlay}{spatialRead&&(special==="zonal"||special==="contour"||special==="profile"||special==="streams"||special==="polygonize")&&<RasterReportWorkbench key={special} method={special} onImport={spatialEdit?file=>{setSpecial(null);setError("");setNavigationImport(file)}:undefined} client={client} org={org} pid={pid} map={map} ready={ready} rows={data.rows} selected={selected} label={label} catalog={raster.items} onBusy={setRasterBusy} close={()=>setSpecial(null)}/>} {special==="sentinel"&&<SentinelWorkbench client={client} org={org} pid={pid} map={map} close={()=>setSpecial(null)} onBusy={setRasterBusy} onStored={r=>{fit.current="full";raster.add(r)}} onPreview={scene=>updatePrefs({sentinelScene:scene,basemapProvider:"sentinel-month",basemap:true})}/>}  {special==="terrain-engineering"&&spatialRead&&<TerrainEngineering client={client} org={org} pid={pid} map={map.current} rows={data.rows} rasters={raster.items} canWrite={raster.canWrite} onBusy={setRasterBusy} close={()=>setSpecial(null)} onStored={r=>{fit.current="full";raster.add(r)}} expire={expire}/>} {spatialRead&&special==="georeference"&&<GeoreferenceWorkbench key={org+":"+pid} client={client} org={org} pid={pid} map={map} ready={ready} onBusy={setRasterBusy} close={()=>setSpecial(null)}/>} {spatialRead&&special&&special!=="georeference"&&special!=="terrain-engineering"&&special!=="survey"&&special!=="zonal"&&special!=="contour"&&special!=="profile"&&special!=="streams"&&special!=="polygonize"&&special!=="sentinel"&&special!=="modeler"&&<RasterWorkbench key={special} rows={data.rows} client={client} org={org} pid={pid} map={map} ready={ready} initialMethod={special} canStore={raster.canWrite} catalog={raster.items} selectedGeometry={row?.geometry} onStored={r=>{fit.current="full";raster.add(r)}} onBusy={setRasterBusy} close={()=>setSpecial(null)}/>} <CoreCommandBar adaptivePalette={workspaceMode==="gis"} commands={commands} onSearch={text=>window.dispatchEvent(new CustomEvent("ovg:search",{detail:text}))} cancel={cancelCommand} activePrompt={toolkit.sketchPrompt??(pro.panel==="rect"?"Chọn hai góc · Enter kết thúc":pro.panel==="poly"?"Chọn các đỉnh · Enter kết thúc":undefined)} finishActive={()=>{const r=toolkit.enterSketch();if(r)return r;if(pro.panel==="rect"||pro.panel==="poly"){return pro.finishSelect()?"Hoàn tất chọn vùng":"Chưa đủ điểm · tiếp tục chọn"}return undefined}} inputActive={raw=>{const key=raw.trim().toUpperCase();if(advanced.mode==="vertex"||advanced.mode==="split"){if(key==="U"||key==="UNDO")return advanced.undoDraft();if(key==="REDO")return advanced.redoDraft()}return toolkit.inputSketch(raw)}} shortcut={key=>{if(busy||advanced.mode||pro.panel||draft||toolkit.editModal||toolkit.layerModal)return; if(key==="F8"){if(commandUnavailable("ORTHO"))return "ORTHO không khả dụng";dispatchRegistered("ORTHO");return ortho?"ORTHO OFF":"ORTHO ON"}if(commandUnavailable("SNAP"))return "OSNAP không khả dụng";dispatchRegistered("SNAP");return workspace.snap.enabled?"OSNAP OFF":"OSNAP ON"}}/>{toolkit.workbench&&<CoreWorkbench key={toolkit.workbench} tool={toolkit.workbench} org={org} pid={pid} close={()=>{toolkit.closeWorkbench();if(back===toolkit.workbench+"<layer"){setDrawer("layer")}setBack("")}}/>}</div>;
 const inspectorPanel=row&&<aside className="panel live-inspector" data-testid="map-inspector"><header><div><small>{row.layer.name}</small><h3 title={label(row)}>{label(row)}</h3></div><button disabled={!!draft} onClick={()=>setSelected("")}>✕</button></header><div className="live-inspector-body"><div className="insp-toolbar" role="toolbar" aria-label="Thao tác đối tượng"><button type="button" title="Phóng tới đối tượng" onClick={()=>dispatchRegistered("ZS")}>⌖ Phóng tới</button><button type="button" title="Mở bảng thuộc tính của lớp" onClick={()=>{toolkit.setLayerId(row.layer.id);setTableScope("");setTable(true)}}>▦ Bảng</button><button type="button" title="Sao chép thuộc tính dạng văn bản" onClick={()=>{void navigator.clipboard?.writeText(Object.entries(row.feature.attributes).map(([k,v])=>k+"\t"+String(v??"")).join("\n"));setNotice("Đã sao chép thuộc tính")}}>⧉ Sao chép</button>{openAccess&&<button type="button" title="Phân quyền đối tượng" onClick={()=>requestAccess(row.layer.id,[row.feature.feature_id])}>🔒 Quyền</button>}</div>{contribution.inspector}{row.geometry?.type==="Point"&&<><label>Kinh độ<input aria-label="Kinh độ" type="number" step="any" readOnly={!draft||draft.locked} value={draft?.point[0]??row.geometry.coordinates[0]} onChange={e=>setDraft(d=>d&&!d.locked?{...d,point:[Number(e.target.value),d.point[1]]}:d)}/></label><label>Vĩ độ<input aria-label="Vĩ độ" type="number" step="any" readOnly={!draft||draft.locked} value={draft?.point[1]??row.geometry.coordinates[1]} onChange={e=>setDraft(d=>d&&!d.locked?{...d,point:[d.point[0],Number(e.target.value)]}:d)}/></label>{draft?<><p className="live-note">Kéo điểm màu cam để điều chỉnh. {draft.locked?"Đang giữ nguyên yêu cầu để thử lại.":"Chưa lưu lên máy chủ."}</p><div className="live-actions"><button className="primary" disabled={busy||!draft.point.every(Number.isFinite)||Math.abs(draft.point[0])>180||Math.abs(draft.point[1])>90} onClick={save}>Lưu tọa độ</button><button disabled={busy||draft.locked} onClick={()=>setDraft(null)}>Hủy</button></div></>:<button className="primary" disabled={workspaceMode!=="gis"||!canEdit||!!advanced.mode||!!pro.panel} onClick={()=>setDraft({row,point:(row.geometry as {type:"Point";coordinates:Position}).coordinates.slice(0,2) as [number,number],operationId:"studio-"+crypto.randomUUID(),locked:false})}>⤢ Di chuyển điểm</button>}{!canEdit&&<p className="live-note">Chỉ chỉnh trực tiếp điểm mà nguồn lưu EPSG:4326 và có quyền edit.</p>}</>}{!draft&&(()=>{const erase=commands.find(c=>c.alias==="ERASE");return <button className="danger" disabled={!erase||!!erase.disabled||busy||workspaceMode!=="gis"||toolkit.editingTool} onClick={()=>void erase?.run("")}>🗑 Xóa đối tượng</button>})()}{(()=>{const mine=tasks.filter(t=>t.source_id===row.layer.source_id&&t.feature_id===row.feature.feature_id);return <details open={mine.length>0} className="insp-tasks"><summary>Công việc {mine.length?<b>{mine.filter(t=>t.status!=="done").length}/{mine.length}</b>:null}</summary>{mine.map(t=><button type="button" key={t.id} className={"insp-task "+(isLate(t)?"late":t.status)} onClick={()=>openTask(t)}><span>{t.status==="done"?"✓":"☐"} {t.title}</span><small>{t.assignee_name}{t.due_date?" · hạn "+t.due_date:""}</small></button>)}{canTask&&<button type="button" className="insp-task-new" onClick={()=>newTask({feature:{source_id:row.layer.source_id,feature_id:row.feature.feature_id,label:label(row)}})}>＋ Giao việc cho đối tượng này</button>}</details>})()}<FeatureInfo key={row.key} row={row} formScope={workspaceKey}/>{(()=>{const cmd=commands.find(c=>c.alias==="ATTR_FORM");return cmd&&<button type="button" disabled={!!cmd.disabled||workspaceMode!=="gis"||busy} onClick={()=>dispatchRegistered("ATTR_FORM")}>Sửa biểu mẫu</button>})()}<RelationInspector key={workspaceKey+":"+row.layer.id} row={row} layers={data.layers} rows={data.rows} storageKey={workspaceKey+":relations:"+row.layer.id} restricted={!!data.restricted||loading} navigate={goto} disabled={busy||!!draft||!!advanced.mode||!!pro.panel} client={client} org={org} pid={pid} navigateRemote={openPinnedFeature}/>
  {row.geometry&&derivedMetrics&&(()=>{const d=derivedMetrics;return <details open className="insp-attrs"><summary>Tính toán</summary><table className="insp-table"><tbody>
   <tr><td>Hình học</td><td>{d.kind}</td></tr><tr><td>Số đỉnh</td><td>{d.vertices.toLocaleString("vi-VN")}</td></tr>
   {d.area!==undefined&&<tr><td>Diện tích</td><td>{fmtArea(d.area)}</td></tr>}{d.perimeter!==undefined&&<tr><td>Chu vi</td><td>{fmtLength(d.perimeter)}</td></tr>}{d.length!==undefined&&<tr><td>Chiều dài</td><td>{fmtLength(d.length)}</td></tr>}
   {d.centroid&&<tr><td>{d.kind==="Điểm"?"Tọa độ":"Tâm"} (X, Y)</td><td>{d.centroid[0].toFixed(6)}, {d.centroid[1].toFixed(6)}</td></tr>}
   <tr className="insp-id"><td>Mã hệ thống</td><td title={row.feature.feature_id}><button type="button" title="Sao chép mã hệ thống" onClick={()=>{void navigator.clipboard?.writeText(row.feature.feature_id);setNotice("Đã sao chép mã hệ thống")}}>⧉</button> {row.feature.feature_id}</td></tr></tbody></table><small className="insp-note">Diện tích, chiều dài tính trên mặt cầu WGS 84 (sai số khoảng 0,3%).</small></details>})()}</div></aside>;
 const attributeEditorCommand=commands.find(command=>command.alias==="ATTR_FORM");
 const attributePanel=table&&<QgisAttributeTable editSelected={spatialEdit&&attributeEditorCommand&&!attributeEditorCommand.disabled?()=>dispatchRegistered("ATTR_FORM"):undefined} formScope={workspaceKey} preferenceScope={uiKey("table")} exportGeometry={(l,selected,isCurrent,progress)=>{
 const current=()=>{const t=tableContext.current;return isCurrent()&&alive.current&&t.open&&t.scope===l.id&&t.data.restricted===false&&t.data.permissions.includes("project.read")&&selectionLayerCurrent(t.data.layers.find(x=>x.id===l.id),l)};
 return exportSelectedGeoJSON(l,org,pid,selected,cursor=>readSpatialFeatures(client,org,pid,l.id,{content_revision:l.source.content_revision,schema_revision:l.source.schema_revision,include_geometry:true,response_crs:4326,limit:GEOJSON_PAGE_LIMIT,...(cursor?{after_feature_id:cursor}:{})}),current,progress)
 }} drawPolygon={(layer,accept)=>{if(!ready||!spatialRead||workspaceMode!=="gis"||performance||specialDisabled){setNotice("Bản đồ chưa sẵn sàng để vẽ vùng chọn.");return}setIdentifyOpen(false);setComparisonOpen(false);setExtraComparison([]);setTemporalOpen(false);setSelectionSketch({layer,accept})}} executeServerQuery={async(l,body)=>{const current=()=>{const t=tableContext.current;return alive.current&&t.open&&t.scope===l.id&&t.data.restricted===false&&t.data.permissions.includes("project.read")&&selectionLayerCurrent(t.data.layers.find(x=>x.id===l.id),l)};if(!current())throw Error("Phạm vi truy vấn đã thay đổi.");const csrf=await loadCsrfToken(client);if(!current())throw Error("Phạm vi truy vấn đã thay đổi.");const r=await executeLayerQuery(client,org,pid,l.id,body,csrf);if(!current())throw Error("Phạm vi truy vấn đã thay đổi.");return r}} applyQuerySelection={(l,before,next)=>{const t=tableContext.current;if(!alive.current||!t.open||t.scope!==l.id||t.data.restricted!==false||!t.data.permissions.includes("project.read")||!selectionLayerCurrent(t.data.layers.find(x=>x.id===l.id),l)||!sameKeys(currentSelection.current,before))throw Error("Nguồn hoặc vùng chọn đã thay đổi.");currentSelection.current=next;setSelection(next);setSelected(old=>next.has(old)?old:"")}} openServerFeature={(l,id,isCurrent)=>openPinnedFeature(l,id,()=>isCurrent()&&tableContext.current.open&&tableContext.current.scope===l.id)} floatBar={null} dockSide="bottom" rows={tableScope?data.rows:visible} layers={toolkit.ordered} active={toolkit.activeLayer} selected={selected} close={()=>setTable(false)} goto={key=>{goto(key);setSelection(new Set([key]))}} label={label} scope={tableScope} setScope={setTableScope} selection={selection} setSelection={next=>{setSelection(next);if(selected&&!next.has(selected))setSelected("")}} remoteLayers={remoteTableLayers}
 loadPage={async(l,cursor)=>{const r=await readSpatialFeatures(client,org,pid,l.id,{content_revision:l.source.content_revision,schema_revision:l.source.schema_revision,include_geometry:true,response_crs:4326,limit:100,...(cursor?{after_feature_id:cursor}:{})});if(r.context.organization_id!==org||r.context.project_id!==pid||r.context.layer_id!==l.id||r.context.source_id!==l.source_id||r.context.content_revision!==l.source.content_revision||r.context.schema_revision!==l.source.schema_revision||r.context.response_crs?.code!==4326||!r.context.geometry_included||new Set(r.items.map(f=>f.feature_id)).size!==r.items.length)throw Error("Phản hồi phạm vi hoặc phiên bản không khớp.");return {rows:r.items.map(f=>({key:featureKey(l.source_id,f.feature_id),layer:l,feature:f,geometry:f.geometry_state==="present"&&f.geometry?.coordinate_reference.code===4326?{type:f.geometry.type,coordinates:f.geometry.coordinates} as Geometry:null,color:toolkit.styleFor(l).color})),next:r.next_after_feature_id??null}}}
 openRemoteRow={r=>{const current=tableContext.current.data.layers.find(l=>l.id===r.layer.id);if(!current||!tableContext.current.open||tableContext.current.scope!==r.layer.id||current.source_id!==r.layer.source_id||current.source.content_revision!==r.layer.source.content_revision||current.source.schema_revision!==r.layer.source.schema_revision||!current.capabilities.some(c=>c.name==="feature_read"&&c.available&&c.actor_authorized)){setNotice("Dữ liệu đã đổi hoặc không còn quyền. Hãy mở lại bảng.");return}setData(d=>({...d,rows:[...d.rows.filter(x=>x.key!==r.key),r]}));setSelected(r.key);setSelection(new Set([r.key]));toolkit.setLayerId(r.layer.id);if(r.geometry?.type==="Point")map.current?.easeTo({center:r.geometry.coordinates as [number,number],zoom:Math.max(17,map.current.getZoom())})}}/>;
 return <SpatialWorkspace key={accountId+":"+org+":"+pid} adaptive area={workArea} onAreaChange={setWorkArea} onOpenProject={openProject} onOpenAi={()=>setAiDockOpen(true)} onOpenPlugin={openManager} aiAvailable={ready&&!loading&&spatialRead} scope={{accountId,organizationId:org,projectId:pid}} client={client} initialMode={initialMode} accessPending={loading&&data.restricted===undefined} onModeChange={onWorkspaceMode} importNavigationLayer={importNavigationLayer} canRead={spatialRead} accessReason={data.restricted===undefined?"Đang xác minh quyền dự án.":data.restricted?"Tài khoản bị giới hạn phạm vi GIS hoặc chưa xác minh được quyền.":!data.permissions.includes("project.read")?"Thiếu quyền đọc dự án.":undefined} canEdit={spatialEdit&&data.permissions.includes("project.edit")} blocked={!!draft||toolkit.editingTool||!!advanced.mode||!!pro.panel||!!special||!!drawer||!!contribution.modal||busy||rasterBusy||running.current||!!navigationImport} rows={visible} rasters={raster.items} mapHost={toolbarHost}  onLayoutLock={setSpatialLayoutLock} sceneDockHost={sceneDockHost} mapReady={ready} onEngineering={()=>launchSpecial("terrain-engineering")} basemapId={workspace.basemapProvider} onBasemapChange={id=>{if(id==="google-satellite"||id==="google-hybrid")updatePrefs({basemapProvider:id,basemap:true})}} camera={()=>map.current} expire={expire} onCadImport={()=>{fit.current="none";setNotice("Đã tạo lớp GIS từ phiên bản CAD.");refresh()}} selectedKey={selected} selectedSourceRow={row} onClearSelection={()=>setSelected("")} onOpenTileFeature={openTileFeature} onSelectRow={key=>{const linked=visible.find(r=>r.key===key);if(linked){setSelected(key);toolkit.setLayerId(linked.layer.id)}}}><div className="ovg-gis-tools" inert={workspaceMode!=="gis"}><CoreRibbon commands={commands} enabled={workspaceMode==="gis"} area={workArea}/><QgisTools area={workArea} storageKey={workspaceKey+":tools"} mapHost={toolbarHost} commands={commands} mouseMode={mouseMode} mode={toolkit.mode} table={table} editing={!!draft||toolkit.editingTool||!!advanced.mode||!!pro.panel||!!contribution.modal} snap={workspace.snap.enabled} ortho={ortho} performance={performance}/>{headerSlot&&createPortal(<><div className="ovg-header-tools">{workspaceMode==="gis"&&<div className="ovg-adaptive-panel-actions" role="group" aria-label="Khung làm việc">
 <WorkbenchHeaderAction icon={<IconLayout/>} label="Browser / Layers" title="Trình duyệt / Lớp dữ liệu" aria-pressed={toolkit.showLayers} disabled={focusBlocked||commandUnavailable("LAYERS")} onClick={()=>dispatchRegistered("LAYERS")}/>
 <WorkbenchHeaderAction icon={<IconList/>} label="Bảng" title="Bảng thuộc tính" aria-pressed={table} disabled={focusBlocked||commandUnavailable("ATTR")} onClick={()=>dispatchRegistered("ATTR")}/>
 <WorkbenchHeaderAction icon={<IconTool/>} label="Toolbox" title="Hộp công cụ xử lý" aria-pressed={toolbox} disabled={focusBlocked||commandUnavailable("TOOLBOX")} onClick={()=>dispatchRegistered("TOOLBOX")}/>
 <WorkbenchHeaderAction icon={<IconLink/>} label="CAD ↔ GIS" title="Tham chiếu CAD ↔ GIS bên cạnh bản đồ (chỉ đọc)" aria-pressed={cadPaneOpen} disabled={focusBlocked||!spatialRead} onClick={()=>setCadPaneOpen(v=>!v)}/>
 </div>}<div className="ovg-layout-controls-host" ref={setLayoutControlsHost}/><LivePresence org={org} pid={pid} map={map} blocked={!!draft||toolkit.editingTool||!!advanced.mode} preserveView={()=>{fit.current="full"}} onPeers={p=>setPeers(p)}/><WorkbenchHeaderAction icon={fullscreen?<IconFullscreenExit/>:<IconFullscreen/>} label={fullscreen?"Thoát toàn màn hình":"Toàn màn hình"} title={fullscreen?"Thoát toàn màn hình (F11)":"Toàn màn hình (F11)"} aria-pressed={fullscreen} onClick={()=>{if(document.fullscreenElement)void document.exitFullscreen();else void document.documentElement.requestFullscreen?.().catch(()=>setNotice("Trình duyệt không cho phép toàn màn hình"))}}/><details className="ovg-hotkey-switch"><summary className="plugin-tool ovg-header-icon-action" aria-label="Phím tắt" title={"Phím tắt: "+(hotkeysOn?"đang bật":"đang tắt")}><svg width="18" height="13" viewBox="0 0 18 13" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="1.3"><rect x=".65" y=".65" width="16.7" height="11.7" rx="2"/><path d="M3.5 4h1M6.5 4h1M9.5 4h1M12.5 4h1M3.5 6.5h1M6.5 6.5h1M9.5 6.5h1M12.5 6.5h1M5 9.2h8" strokeLinecap="round"/></svg>{hotkeysOn?"":" Tắt"}</summary><div className="ovg-hotkey-menu"><button type="button" onClick={e=>{setHotkeysEnabled(!hotkeysOn,uiKey("hotkeys"));setNotice(hotkeysOn?"Đã tắt phím tắt (Enter vẫn mở ô lệnh)":"Đã bật phím tắt kiểu QGIS");e.currentTarget.closest("details")?.removeAttribute("open")}}>{hotkeysOn?"Tắt phím tắt":"Bật phím tắt"}</button><button type="button" onClick={e=>{setHotkeyHelp(true);e.currentTarget.closest("details")?.removeAttribute("open")}}>Bảng phím tắt (Shift+?)</button></div></details><WorkbenchHeaderAction icon={<IconScan/>} label={mapFocus&&!focusBlocked?"Khôi phục khung":"Tập trung bản đồ"} aria-pressed={mapFocus&&!focusBlocked} disabled={focusBlocked} onClick={()=>setMapFocus(v=>!v)} title={mapFocus&&!focusBlocked?"Khôi phục các khung":"Tập trung bản đồ · tạm ẩn khung lớp và bảng thuộc tính"}/><WorkbenchHeaderAction icon={<IconApps/>} label="Chợ ứng dụng" onClick={openManager} disabled={!!draft||busy||!!advanced.mode||!!pro.panel} aria-pressed={!!extension} title={"Chợ ứng dụng"+(extension?" · Đang mở":" · cài thêm ứng dụng cho dự án")}/></div><div className="ovg-shared-tools"><TeamCollaboration client={client} org={org} pid={pid} accountId={accountId} canWrite={!data.restricted&&data.permissions.includes("project.edit")} map={map} mapBlocked={()=>!!draftRef.current||!!toolkit.modeRef.current||advanced.activeRef.current||pro.activeRef.current||mouseModeRef.current==="pan"} getPosition={()=>{const c=map.current?.getCenter();return c?{longitude:c.lng,latitude:c.lat}:null}} navigate={p=>map.current?.flyTo({center:[p.longitude,p.latitude],zoom:Math.max(map.current.getZoom(),17)})} onLockChange={()=>void featureLeases.refresh()} onSpatialChange={refresh} selectedFeature={row?{source_id:row.layer.source_id,feature_id:row.feature.feature_id,label:label(row)}:null}/><TaskReminder client={client} org={org} pid={pid} open={()=>window.dispatchEvent(new Event("ovg:open-tasks"))}/><MapChat compactDefault key={accountId+":"+org+":"+pid} projectName={project.name} client={client} org={org} pid={pid} map={map} peers={peers} accountId={accountId} canWrite={!data.restricted&&data.permissions.includes("project.edit")}/>{ready&&!loading&&data.restricted===false&&data.permissions.includes("project.read")&&(workspaceMode!=="cad"?<WorkbenchHeaderAction icon={<IconRobot/>} label="AI Copilot" aria-pressed={aiDockOpen} disabled={focusBlocked} onClick={()=>setAiDockOpen(v=>!v)}/>:<AiCopilotPanel org={org} pid={pid} bridge={partnerBridge} mode={workspaceMode}/>)}</div></>,headerSlot)}</div>
<Suspense fallback={<p role="status">Đang mở bố cục…</p>}><StudioDockview area={workArea} controlsHost={layoutControlsHost} chromePreferences={{value:dock,change:setDock}} scope={{account:accountId,organization:org,project:org+":"+pid,workspace:"studio"}} serverScope={spatialRead?{org,project:pid}:undefined} onAddComparison={addComparison} canAddComparison={spatialRead&&ready&&!performance&&(!comparisonOpen||extraComparison.length<2)} slots={{map:mapPanel,cad:cadPaneOpen&&spatialRead&&workspaceMode==="gis"&&!performance&&<Suspense fallback={<p role="status">Đang mở tham chiếu CAD…</p>}><CadReferencePane client={client} scope={{accountId,organizationId:org,projectId:pid}} map={map} ready={ready} layers={data.layers} rasters={raster.items} expire={expire}/></Suspense>,layers:layerPanel,inspector:inspectorPanel,attributes:attributePanel,comparison:comparisonPanel,comparison2:additionalMap(2),comparison3:additionalMap(3),temporal:temporalPanel,processing:processingPanel,modeler:modelerPanel,ai:aiPanel,scene:spatialRead&&workspaceMode==="3d"&&<div className="ovg-docked-scene-host" ref={setSceneDockHost}/>}} contribution={extension&&spatialRead&&workspaceMode==="gis"?{pluginId:extension.id,panels:[...(contribution.workspace?[{id:"workspace",title:moduleName??"Không gian plugin",content:contribution.workspace,placement:"right" as const}]:[]),...(contribution.dockPanels??[])]}:undefined} blocked={layoutBlocked||workspaceMode==="cad"} mode={workspaceMode} focus={mapFocus&&!focusBlocked}/></Suspense>
 <WorkbenchStatusRegion className="live-footer qgis-status" data-testid="map-status" data-state={loading?"partial":ready?"usable":"empty"}><span title="Trạng thái kết nối của trình duyệt">{online?"Có mạng":"Mất mạng"}</span>{editingNow&&<span title="Khóa biên tập của phiên hiện tại">{featureLeases.status==="held"?"Đã giữ khóa":featureLeases.status==="claiming"?"Đang xin khóa":featureLeases.status==="conflict"?"Xung đột khóa":"Chưa xác minh khóa"}</span>}{editingNow&&editLeaseTarget&&spatialRead&&online&&!busy&&!featureLeases.pending&&featureLeases.status!=="held"&&<button type="button" onClick={()=>{featureLeases.release();featureLeases.claim(editLeaseTarget,()=>{})}}>Xin lại khóa</button>}{spatialRead&&journalCount>0&&<button type="button" disabled={!online||busy||!spatialRead||editingNow} title={editingNow?"Kết thúc hoặc xác minh giao dịch đang mở trước khi đối soát lịch sử":journalMessage||"Chỉ đọc lịch sử máy chủ; không gửi lại giao dịch"} onClick={reconcileJournal}>Đối soát ({journalCount})</button>}{journalMessage&&<span role="status" title={journalMessage}>{journalMessage}</span>}<span role="button" tabIndex={0} aria-label="Xem hiệu năng GIS" onClick={()=>setPerfOpen(true)} onKeyDown={e=>{if(e.key==="Enter"||e.key===" "){e.preventDefault();setPerfOpen(true)}}} className="qgis-footer-message" title={(data.layers.length+raster.items.length)+" lớp · "+data.layers.reduce((sum,l)=>sum+(l.source.feature_count??0),0).toLocaleString("vi-VN")+" đối tượng lưu trữ · "+visible.filter(r=>!r.geometry).length+" không hình học"}>{data.layers.length+raster.items.length} lớp · {visible.length.toLocaleString("vi-VN")} {performance?"đã tải · Tiles":"đang hiển thị"}{selection.size>0?" · "+selection.size.toLocaleString("vi-VN")+" đối tượng được chọn (Delete để xóa)":""}{data.restricted?" · Phạm vi GIS":""}</span><span className="qgis-footer-warning">{data.warnings.join(" · ")}</span>{notice&&<b>{notice}</b>}{error&&!drawer&&<b className="error">{error}</b>}<QgisMapStatus projection={!data.restricted&&data.permissions.includes("project.read")?{client,org,pid}:undefined} preferenceScope={uiKey("status")} map={map} ready={ready} onCrs={()=>toolkit.open("spatial")}/></WorkbenchStatusRegion>
 {navigationImport&&spatialEdit&&workspaceMode!=="cad"&&
  <Modal resizeScope={uiKey("data-source-dialog:navigation-import")} title="Tạo lớp từ kết quả định vị hoặc phân tích"
   close={()=>{if(!running.current){setNavigationImport(null);setError("")}}}>
   <ImportPanel org={org} pid={pid} busy={busy} action={action} hidePicker file={navigationImport}
    refresh={()=>{setNavigationImport(null);refresh();setNotice("Đã tạo lớp từ kết quả.")}}/>
   {error&&<p className="error" role="alert">{error}</p>}
  </Modal>}
 {drawer&&<Modal resizeScope={uiKey("data-source-dialog:"+drawer)} size="xl" title={drawer==="layer"?"Quản lý nguồn dữ liệu":"Kết quả tra cứu"} close={()=>{if(!busy){setDrawer("");setError("")}}}>{drawer==="layer"?<DataSourceManager tab={dsmTab} setTab={t=>{setDsmFile(null);setDsmTab(t)}} canRaster={raster.canWrite} canWrite={toolkit.canWrite&&!advanced.mode} panes={{
  file:<ImportPanel org={org} pid={pid} busy={busy} action={action} refresh={()=>{setDrawer("");refresh()}}/>,
  csv:<><CsvPane busy={busy} onFile={setDsmFile}/>{dsmFile&&<ImportPanel hidePicker file={dsmFile} org={org} pid={pid} busy={busy} action={action} refresh={()=>{setDsmFile(null);setDrawer("");refresh()}}/>}</>,
  wfs:<><WfsPane busy={busy} onFile={setDsmFile}/>{dsmFile&&<ImportPanel hidePicker file={dsmFile} org={org} pid={pid} busy={busy} action={action} refresh={()=>{setDsmFile(null);setDrawer("");refresh()}}/>}</>,
  arcgis:<><ArcgisPane busy={busy} onFile={setDsmFile}/>{dsmFile&&<ImportPanel hidePicker file={dsmFile} org={org} pid={pid} busy={busy} action={action} refresh={()=>{setDsmFile(null);setDrawer("");refresh()}}/>}</>,
  source:<SimpleForm fields={[{name:"source",label:"Nguồn có sẵn",options:sources.map(s=>({value:s.id,label:s.name}))},{name:"name",label:"Tên lớp"}]} busy={busy} submit={v=>action(async()=>{await createSpatialLayer(client,org,pid,{source_id:v.source!,name:v.name!});setDrawer("");refresh()})}/>,
  empty:<><p>Tạo lớp trống (điểm, đường hoặc vùng) với các trường tự đặt, rồi vẽ trực tiếp trên bản đồ.</p><button className="primary" disabled={busy||!!advanced.mode||!toolkit.canWrite} onClick={()=>{setDrawer("");commands.find(c=>c.alias==="NEWLAYER")?.run("")}}>Tạo lớp rỗng…</button></>,
  raster:<><p>Nhập ảnh GeoTIFF / raster (DEM, ảnh vệ tinh, ảnh bay chụp) để phân tích và làm nền.</p><button className="primary" disabled={busy||!raster.canWrite} onClick={()=>{setDrawer("");launchSpecial("band")}}>Mở công cụ raster…</button></>,
  catalog:<><p>Xem các nguồn đã đăng ký của dự án, trạng thái kiểm tra, hệ tọa độ và tạo nhiều lớp từ một nguồn.</p><button className="primary" onClick={()=>{setBack("spatial<layer");setDrawer("");toolkit.open("spatial")}}>Mở danh mục nguồn & CRS…</button></>,
  wms:<><p>Kết nối dịch vụ WMS / WMTS / XYZ / COG bên ngoài làm lớp nền hoặc lớp tham chiếu.</p><button className="primary" onClick={()=>{setBack("external<layer");setDrawer("");toolkit.open("external")}}>Mở kết nối dịch vụ…</button></>
 }}/>:<><button type="button" disabled={!spatialRead||workspaceMode!=="gis"} onClick={()=>{setDrawer("");setNavigation({})}}>Tìm địa chỉ / chỉ đường OSM</button><p className="live-note">Locator: place: địa chỉ OSM · layer: tên lớp · feature: thuộc tính · xy: kinh độ, vĩ độ</p>{searchMessage&&<p role="status">{searchMessage}</p>}{searchBusy?<p role="status">Đang tìm…</p>:results.length?results.map((r,i)=><button type="button" className="live-search-result" key={i} disabled={busy||!!draft||!!advanced.mode||!!pro.panel||toolkit.editingTool||!ready} onClick={()=>chooseLocator(r)}>{r.label}{r.detail?" · "+r.detail:""}</button>):<p>Không có kết quả đã tải.</p>}</>}{error&&<p className="error" role="alert">{error}</p>}</Modal>}{toolkit.layerModal}{toolkit.editModal}{advanced.modal}{pro.modal}{special==="survey"&&<SurveyWorkbench close={()=>setSpecial(null)}/>}
 {perfOpen&&<Modal resizeScope={uiKey("performance-dialog")} size="lg" title="Hiệu năng GIS · phiên hiện tại" close={()=>setPerfOpen(false)}><p className="live-note">Số đo trên thiết bị này; không phải cam kết tốc độ Internet. Đồng bộ đo thời gian xử lý dữ liệu, chưa tính thời gian chờ sự kiện hoặc vẽ màn hình.</p>{(["open","sync","render"] as const).map(kind=>{const m=perf.current.summary(kind);return <div key={kind} className="live-list-row"><div><b>{kind==="open"?"Mở dữ liệu":kind==="sync"?"Nhận cập nhật":"Cập nhật nguồn bản đồ"}</b><p>{m.count} mẫu · {m.failures} chưa hoàn tất</p>{m.last&&<small>Lần cuối: {Math.round(m.last.ms)} ms · {m.last.pages} trang API · cache {m.last.cacheHits}/{m.last.cacheHits+m.last.cacheMisses} · {Math.round(m.last.cacheBytes/1024)} KiB đọc · {m.last.invalidations} invalidation · {m.last.deltaLayers} lớp delta</small>}{m.cacheHitRate!==null&&<small>Tổng phiên: hit-rate {Math.round(m.cacheHitRate*100)}% · {Math.round(m.cacheBytes/1024)} KiB cache đọc · {m.invalidations} invalidation</small>}</div><span>p50 {m.p50===null?"—":Math.round(m.p50)+" ms"} · p95 {m.p95===null?"—":Math.round(m.p95)+" ms"}</span></div>})}<p className="live-note">Dữ liệu đo chỉ giữ trong bộ nhớ phiên làm việc, tối đa 60 mẫu.</p><button onClick={()=>setPerfOpen(false)}>Đóng</button></Modal>}{contribution.modal}{exporting&&<ExportDialog client={client} org={org} pid={pid} projectName={project.name} layers={data.layers} rows={data.rows} selection={new Set([...selection,...(selected?[selected]:[])])} inView={r=>{const b=map.current?.getBounds();if(!b||!r.geometry)return false;let hit=false;const walk=(a:unknown):void=>{if(hit)return;if(Array.isArray(a)&&typeof a[0]==="number"){if(b.contains([a[0] as number,a[1] as number]))hit=true}else if(Array.isArray(a))a.forEach(walk)};walk((r.geometry as {coordinates?:unknown}).coordinates);return hit}} initial={exporting} label={label} close={()=>setExporting(null)}/>}{hotkeyHelp&&<Modal title="Phím tắt" close={()=>setHotkeyHelp(false)}><p className="live-note">{hotkeysOn?"Đang bật.":"Đang tắt — bật lại bằng nút ⌨ trên thanh đầu trang."} Muốn gõ lệnh: bấm Enter rồi gõ (ví dụ AREA, LINE).</p><table className="insp-table hotkey-table"><tbody>{[...HOTKEYS,...FIXED_KEYS].map(h=><tr key={h.combo}><td><kbd>{h.combo}</kbd></td><td>{h.label}</td></tr>)}</tbody></table><div className="live-actions"><button type="button" onClick={()=>setHotkeyHelp(false)}>Đóng</button></div></Modal>}{mapMenu&&(()=>{const r=data.rows.find(x=>x.key===mapMenu.key),cmd=(a:string)=>commands.find(c=>c.alias===a);const item=(label:string,run:()=>void,disabled=false,danger=false)=><button key={label} type="button" role="menuitem" className={danger?"danger":""} disabled={disabled} onClick={()=>{setMapMenu(null);run()}}>{label}</button>;
  const target:Point=[new ml.LngLat(mapMenu.lng,mapMenu.lat).wrap().lng,mapMenu.lat];
  const invalidNavigationPoint=!validPoint(target);
  return <div className="qgis-context ovg-map-menu" style={{left:mapMenu.x,top:mapMenu.y}} role="menu"><strong>{r?label(r):"Đối tượng"}{r?" · "+r.layer.name:""}</strong>
   {spatialRead&&workspaceMode==="gis"&&<>
   {item("Vị trí này là đâu?",()=>setNavigation({reverse:target}),invalidNavigationPoint)}
   {item("Chỉ đường từ đây",()=>setNavigation({from:target}),invalidNavigationPoint)}
   {item("Chỉ đường đến đây",()=>setNavigation({to:target}),invalidNavigationPoint)}
   {item("Thêm điểm dừng tại đây",()=>setNavigation({via:target}),invalidNavigationPoint)}
   </>}
   {r&&<>{item("Chọn đối tượng",()=>{setSelection(new Set([mapMenu.key]));setSelected(mapMenu.key)})}
   {item(selection.has(mapMenu.key)?"Bỏ khỏi vùng chọn":"Thêm vào vùng chọn",()=>{const n=new Set(selection);if(n.has(mapMenu.key)){n.delete(mapMenu.key);if(selected===mapMenu.key)setSelected("")}else n.add(mapMenu.key);setSelection(n)})}
   {item("Phóng tới đối tượng",()=>{setSelected(mapMenu.key);setTimeout(()=>void cmd("ZS")?.run(""))})}
   {item("Mở bảng thuộc tính",()=>{setSelected(mapMenu.key);if(r)toolkit.setLayerId(r.layer.id);setTableScope("");setTable(true)})}
   </>}
   {r?.geometry?.type==="Point"&&item("Di chuyển điểm",()=>{setSelected(mapMenu.key);setDraft({row:r,point:(r.geometry as {type:"Point";coordinates:Position}).coordinates.slice(0,2) as [number,number],operationId:"studio-"+crypto.randomUUID(),locked:false})},!r.layer.capabilities.some(c=>c.name==="edit"&&c.available&&c.actor_authorized))}
   {r&&r.layer.capabilities.some(c=>c.name==="edit"&&c.available&&c.actor_authorized)&&!workspace.layerViews[r.layer.id]?.locked&&<>{item("Sửa đỉnh đối tượng…",()=>{setSelected(mapMenu.key);toolkit.setLayerId(r.layer.id);setTimeout(()=>void cmd("VERTEX")?.run(""))},!cmd("VERTEX"))}{item("Sửa thuộc tính…",()=>{setSelected(mapMenu.key);toolkit.setLayerId(r.layer.id);setTimeout(()=>void (cmd("ATTREDIT")??cmd("ATTR"))?.run(""))})}{r.geometry?.type!=="Point"&&item("Di chuyển đối tượng…",()=>{setSelected(mapMenu.key);toolkit.setLayerId(r.layer.id);setTimeout(()=>void cmd("MOVESET")?.run(""))},!cmd("MOVESET"))}</>}{canTask&&item(r?"Giao việc cho đối tượng này…":"Giao việc tại đây…",()=>newTask(r?{feature:{source_id:r.layer.source_id,feature_id:r.feature.feature_id,label:label(r)}}:{position:{longitude:mapMenu.lng,latitude:mapMenu.lat}}))}{item("Sao chép tọa độ",()=>{void navigator.clipboard?.writeText(mapMenu.lng.toFixed(6)+", "+mapMenu.lat.toFixed(6));setNotice("Đã sao chép "+mapMenu.lng.toFixed(6)+", "+mapMenu.lat.toFixed(6))})}
   {item("Xóa đối tượng…",()=>{setSelected(mapMenu.key);setTimeout(()=>void cmd("ERASE")?.run(""))},!r||!r.layer.capabilities.some(c=>c.name==="edit"&&c.available&&c.actor_authorized),true)}
  </div>})()}</SpatialWorkspace>;
}
// Spec 058: QGIS Data Source Manager — source types on the left, the chosen pane on the right.
type DsmTab="file"|"csv"|"source"|"empty"|"raster"|"catalog"|"wms"|"wfs"|"arcgis";
const DSM_TABS:[DsmTab,string,string][]=[["file","▱","Vector (tệp, GeoPackage)"],["csv","⋮","Văn bản phân cách (CSV)"],["raster","▦","Raster / GeoTIFF"],["empty","＋","Lớp rỗng mới"],["source","🗄","Nguồn của dự án"],["catalog","≡","Danh mục & CRS"],["wms","◎","WMS / WMTS / XYZ"],["wfs","⬡","WFS / OGC API Features"],["arcgis","◆","ArcGIS REST"]];
function DataSourceManager({tab,setTab,panes,canRaster,canWrite}:{tab:DsmTab;setTab:(t:DsmTab)=>void;panes:Record<DsmTab,React.ReactNode>;canRaster:boolean;canWrite:boolean}){
 const visible=DSM_TABS.filter(([k])=>(k!=="raster"||canRaster)&&(!["empty","file","source","csv","wfs","arcgis"].includes(k)||canWrite));const current=visible.some(([k])=>k===tab)?tab:visible[0]?.[0]??"catalog";
 return <div className="dsm"><nav className="dsm-nav" role="tablist" aria-orientation="vertical" aria-label="Loại nguồn dữ liệu">{visible.map(([k,icon,label])=><button key={k} type="button" role="tab" aria-selected={current===k} className={current===k?"active":""} onClick={()=>setTab(k)}><span aria-hidden="true">{icon}</span>{label}</button>)}</nav><div className="dsm-pane" role="tabpanel"><h3>{DSM_TABS.find(([k])=>k===current)?.[2]}</h3>{panes[current]}</div></div>;
}
const NAME_FIELDS=["name","ten","title","label","ten_duong","so_nha","ma","code","id","fid","objectid"];
function displayName(r:Row,rows:Row[]){const a=r.feature.attributes;const keys=Object.keys(a);for(const want of NAME_FIELDS){const k=keys.find(x=>x.toLowerCase()===want||x.toLowerCase().startsWith(want+"_"));const v=k?a[k]:undefined;if(v!==null&&v!==undefined&&String(v).trim()!=="")return String(v).trim().slice(0,80)}const first=keys.map(k=>a[k]).find(v=>typeof v==="string"&&v.trim()&&v.length<=60);if(typeof first==="string")return first.trim();const n=rows.filter(x=>x.layer.id===r.layer.id).findIndex(x=>x.key===r.key);return "Đối tượng #"+(n>=0?n+1:"?")}
// SPEC 086: every VN-2000 zone (by province), WGS 84, Web Mercator and WGS 84 UTM 48N/49N as source.
const crsOption=(c:{code:number;label:string})=><option key={c.code} value={c.code}>EPSG:{c.code} · {c.label}</option>;
const importFamilies:Record<string,string>={Point:"Điểm",LineString:"Đường",Polygon:"Vùng"};
const importFamilyName=(family:string|null)=>family?(importFamilies[family]??family):"";
const importTypes:Record<string,string>={text:"Văn bản",integer:"Số nguyên",decimal:"Số thập phân",boolean:"Đúng / sai",timestamp:"Ngày giờ"};
export function ImportPanel({org,pid,busy,action,refresh,file,hidePicker}:{org:string;pid:string;busy:boolean;action:(fn:()=>Promise<void>)=>Promise<void>;refresh:()=>void;file?:File|null;hidePicker?:boolean}){
 const [inspection,setInspection]=useState<ImportInspectionResponse|null>(null),[name,setName]=useState(""),[member,setMember]=useState(""),[crs,setCrs]=useState(""),[target,setTarget]=useState(""),[encoding,setEncoding]=useState(""),[approved,setApproved]=useState<string[]>([]),[op,setOp]=useState(()=>crypto.randomUUID()),[dirty,setDirty]=useState(false),[imported,setImported]=useState(false);
 const upload=async(f:File)=>{setImported(false);if(!/\.(geojson|json|gpkg|zip|kml|kmz|csv|tsv|fgb|parquet)$/i.test(f.name))throw Error("Chọn GeoJSON, GeoPackage, ZIP Shapefile đầy đủ .shp/.shx/.dbf/.prj, KML/KMZ, CSV có cột WKT hoặc X/Y, FlatGeobuf hoặc GeoParquet (WGS 84). DXF dùng công cụ CAD.");update(await uploadImportAsset(client,org,pid,f,f.name))};
 const update=(r:ImportInspectionResponse)=>{setImported(false);setInspection(r);setMember(r.inspection.selected_member??"");setCrs(String(r.inspection.resolved_source_crs??""));setTarget(String(r.inspection.target_crs??""));setEncoding(r.inspection.resolved_encoding??"");setApproved([]);setDirty(false);setOp(crypto.randomUUID())};
 const i=inspection?.inspection;
 useEffect(()=>{if(!file)return;setInspection(null);setName(file.name.replace(/\.[^.]+$/,""));void action(async()=>upload(file))},[file]);
 const selectedMetadata=i?.members.find(m=>m.name===member);
 const assignSource=Boolean(i && i.detected_format!=="geojson" && selectedMetadata?.eligible && selectedMetadata.detected_crs==null);
 function chooseMember(value:string) {
   const next=i?.members.find(m=>m.name===value);
   setMember(value);
   setCrs(String(next?.detected_crs??""));setTarget("");setEncoding(next?.detected_encoding??"");
   setApproved([]);setDirty(true);
 }
 const scope={selected_member:member||null, declared_source_crs:crs?Number(crs):null, target_crs:target?Number(target):null, declared_encoding:encoding||null};
 return <div className="live-import">
   <h3>Nhập lớp từ tệp</h3>
   {!i&&<p className="live-note">Chọn GeoJSON, GeoPackage hoặc Shapefile ZIP có hình học XY đơn phần. Với DXF, dùng công cụ CAD.</p>}
   {!hidePicker&&<label>Tệp dữ liệu<input aria-label="Tệp dữ liệu" data-testid="import-file-input" disabled={busy} type="file" accept=".geojson,.json,.gpkg,.zip,.kml,.kmz,.csv,.tsv,.fgb,.parquet" onChange={e=>{
     const f=e.target.files?.[0];if(!f)return;
     setInspection(null);setName(f.name.replace(/\.[^.]+$/,""));void action(async()=>upload(f));
   }}/></label>}
   {i&&inspection&&<>
     <div className="live-list-row" data-testid="import-inspection" role="status">
       {dirty?<b>Kiểm tra lại tệp để cập nhật bản xem trước.</b>:i.requires_member_selection?<b>Chọn lớp để xem trước · {i.members.filter(m=>m.eligible).length} lớp có thể nhập</b>:
         <><b>{{geojson:"GeoJSON",geopackage:"GeoPackage",shapefile_zip:"Shapefile ZIP"}[i.detected_format]} · {i.feature_count.toLocaleString("vi-VN")} đối tượng</b><span>{[importFamilyName(i.geometry_family),i.resolved_encoding?.toUpperCase()].filter(Boolean).join(" · ")}</span></>}
     </div>
     {(i.requires_member_selection||i.members.length>1)&&<ImportLayerSelect value={member} disabled={busy} onChange={chooseMember}
       options={i.members.map(m=>({name:m.name,eligible:m.eligible,detail:m.eligible?importFamilyName(m.geometry_family)+" · "+m.feature_count.toLocaleString("vi-VN"):m.reason??"Lớp không được hỗ trợ"}))}/>}
     <div className="import-coordinate-systems"><label>CRS nguồn (EPSG)
       {assignSource?<select value={crs} disabled={busy} onChange={e=>{setCrs(e.target.value);setDirty(true)}}>
         <option value="">Chọn hệ tọa độ của dữ liệu</option>
         {EXCHANGE_CRS.map(crsOption)}
       </select>:<input readOnly value={crs}/>}
     </label>
     <label>CRS đích (EPSG)<select disabled={busy} value={target} onChange={e=>{setTarget(e.target.value);setDirty(true)}}>
       <option value="">Giữ hệ tọa độ nguồn</option>
       {EXCHANGE_CRS.filter(c=>c.storage).map(crsOption)}
     </select></label></div>
     {i.detected_format==="shapefile_zip"&&selectedMetadata?.eligible&&<label>Bảng mã thuộc tính DBF
       {selectedMetadata.detected_encoding?<input readOnly value={selectedMetadata.detected_encoding}/>:
         <select value={encoding} disabled={busy} onChange={e=>{setEncoding(e.target.value);setDirty(true)}}>
           <option value="">Chọn bảng mã của dữ liệu nguồn</option>
           <option value="utf-8">UTF-8</option><option value="windows-1258">Windows-1258 · Tiếng Việt</option>
           <option value="cp1252">Windows-1252</option><option value="latin-1">ISO-8859-1 · Latin-1</option>
         </select>}
     </label>}
     <button disabled={busy||!member} onClick={()=>void action(async()=>update(await inspectImportAsset(client,org,pid,{source_asset_id:inspection.asset.id,...scope})))}>Kiểm tra lại tệp</button>
     {!dirty&&i.findings.map((f,index)=><p key={index} className="live-note">{f.code==="MISSING_CRS"?"Tệp thiếu thông tin hệ tọa độ. Chọn CRS nguồn rồi kiểm tra lại tệp.":f.code==="AMBIGUOUS_ENCODING"?"Tệp thiếu bảng mã cho chữ có dấu. Chọn bảng mã DBF rồi kiểm tra lại tệp.":f.message}</p>)}
     {!dirty&&i.fields.length>0&&<details className="import-fields"><summary>Trường thuộc tính ({i.fields.length})</summary>
       <table><thead><tr><th scope="col">Trường nguồn</th><th scope="col">Mã trường khi nhập</th><th scope="col">Kiểu dữ liệu</th></tr></thead>
         <tbody>{i.fields.map(field=><tr key={field.field_id}><td>{field.source_name}</td><td>{field.field_id}</td><td>{importTypes[field.type]??field.type}</td></tr>)}</tbody>
       </table>
     </details>}
     {!dirty&&i.conversions.filter(c=>c.code==="CRS_TRANSFORMATION"&&!c.requires_approval).map(c=><p className="live-note" key={c.code} data-testid="import-crs-transformation">{c.message}</p>)}
     {!dirty&&i.conversions.filter(c=>c.requires_approval).map(c=><label className="live-layer" key={c.code}>
       <input disabled={busy||dirty} type="checkbox" checked={approved.includes(c.code)} onChange={e=>setApproved(p=>e.target.checked?[...p,c.code]:p.filter(x=>x!==c.code))}/>{c.message}
     </label>)}
     <label>Tên lớp nhập<input disabled={busy} value={name} onChange={e=>setName(e.target.value)}/></label>
     <button className="primary" disabled={busy||dirty||!i.confirmable||!member||!name.trim()||i.conversions.some(c=>c.requires_approval&&!approved.includes(c.code))}
       onClick={()=>void action(async()=>{
         setImported(false);
         const job=await confirmImport(client,org,pid,{...scope,operation_id:op,source_asset_id:inspection.asset.id,selected_member:member,source_name:name.trim(),layer_name:name.trim(),approved_conversions:approved,inspection_fingerprint:i.inspection_fingerprint});
         if(job.status!=="succeeded"||!job.target_layer_id)throw Error("Job nhập dữ liệu: "+job.status);
         setImported(true);refresh();
       })} data-testid="confirm-import-btn">Xác nhận nhập dữ liệu</button>
     {imported&&<p role="status" data-testid="import-notice">Nhập dữ liệu thành công</p>}
   </>}
 </div>
}
