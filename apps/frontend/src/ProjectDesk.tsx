// Retired experimental shell: canonical entry uses LiveApp.Tenant.
import {lazy, Suspense, useEffect, useRef, useState, type FormEvent, type ReactNode} from "react";
import {Button, Input, Modal} from "@openvietgis/ui-react/arco";
import {CommandPalette, commandSpec, type CatalogCommandId, type CommandContext} from "@openvietgis/ui-react/commands";
import {WorkbenchToolbar, type ToolbarGroup} from "@openvietgis/ui-react/experimental/toolbar";
import {WorkbenchMenuBar, type WorkbenchMenuEntry} from "@openvietgis/ui-react/experimental/menubar";
import {WorkbenchStatusBar} from "@openvietgis/ui-react/statusbar";
import type {WorkbenchFeaturePanel, WorkbenchPanelRequest} from "./feature-panels";
import {useDeskCommands} from "./features/platform/desk-commands";
import {panelCommands} from "./features/platform/panel-commands";
import {semanticByAlias} from "../../web-next/src/workbench-command-aliases";
import {IconApps, IconClose, IconCompass, IconFolder, IconFolderAdd, IconFolder as IconFolderOpen, IconHome, IconInfoCircle,
  IconStorage as IconLayers, IconMenuFold, IconMinus, IconPlus, IconPushpin, IconRefresh, IconSearch, IconSettings, IconUser,
  IconLocation, IconEdit, IconList, IconHistory, IconUndo, IconRedo, IconCommon, IconImport, IconSave, IconZoomIn, IconZoomOut, IconSelectAll, IconScan, IconCloseCircle, IconExpand, IconPen, IconMindMapping, IconRecord, IconBranch, IconScissor, IconDragArrow, IconRotateRight, IconDragDot} from "@openvietgis/ui-react/arco-icons";
import type {useAccountSession} from "./AccountActions";
import {GoogleLink} from "./GoogleLink";
import {gisTools, vectorTools, type Algorithm} from "./WorkbenchGisProcessing";
import {repository} from "./release";
import type {DeskMapTools, DeskToolbarState} from "./ProjectCanvas";
import type {DraftCommands} from "./features/gis/context";
import {ProjectStartPage, ProjectNews, ProjectTemplates} from "./ProjectStartPage";
import {brandMark} from "./Brand";
import {createProject, describeError, listMyOrganizations, listProjects,
  loadCsrfToken, projectSlug, workspaceClient, type MyOrganization, type Project} from "./project-data";
import {openPath, projectPath, type readWorkspace} from "./workspace-route";
import {useProjectShortcuts} from "./useProjectShortcuts";
import "./project-desk.css";
import {getBootstrapStatus} from "../../../packages/client-sdk/src/bootstrap";
import {ApiError} from "../../../packages/client-sdk/src/http";
import {createWorkspaceOrganization} from "./bootstrap-setup";

const noProjects: Project[] = [];
const compactQuery = matchMedia("(max-width: 759px)");
type MenuId="project"|"view"|"map"|"edit"|"layers"|"vector"|"raster"|"cad"|"scene"|"survey"|"photo"|"layout"|"processing"|"plugins"|"ai"|"services"|"help";
type Popup="home"|"home-preview"|"account"|MenuId;
const modules = import.meta.glob<{featurePanels: readonly WorkbenchFeaturePanel[]}>([
  "./features/processing/panels.tsx", "./features/collaboration/panels.tsx", "./features/platform/panels.tsx"
], {eager:true});
const featurePanels = Object.values(modules).flatMap(module => module.featurePanels);
const panelIds = new Set(featurePanels.map(panel => panel.id));
const panelBindings = panelCommands([...panelIds]);
const commandAliases:Record<string,string> = Object.fromEntries(Object.entries(semanticByAlias).flatMap(([alias,id]) => id ? [[alias,id]] : []));
if (featurePanels.length !== panelIds.size) throw Error("Duplicate Workbench contribution ID");
const ProjectCanvas = lazy(() => import("./ProjectCanvas"));
type Route = NonNullable<ReturnType<typeof readWorkspace>>;
type Account = ReturnType<typeof useAccountSession>;
type Language = "vi" | "en";

function Tool({label, children, onClick, active, disabled}: {label: string; children: ReactNode; onClick: () => void; active?: boolean; disabled?: boolean}) {
  return <button type="button" className="desk-tool" title={label} aria-label={label}
    aria-pressed={active} disabled={disabled} onClick={onClick}>{children}</button>;
}

export default function ProjectDesk({account, route, lang}: {account: Account; route: Route; lang: Language}) {
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  const [client] = useState(workspaceClient);
  const [organizations, setOrganizations] = useState<MyOrganization[] | null>(null);
  const [preferred, setPreferred] = useState("");
  const [projectList, setProjectList] = useState<{org: string; items: Project[]} | null>(null);
  const [fault, setFault] = useState<unknown>(null);
  const [initialized, setInitialized] = useState<boolean | null>(null);
  const [footerHost, setFooterHost] = useState<HTMLElement | null>(null);
  const [layoutHost, setLayoutHost] = useState<HTMLDivElement | null>(null);
  const [basemapRequest, setBasemapRequest] = useState(0);
  const [algorithmRequest, setAlgorithmRequest] = useState<{id: Algorithm}>();
  const [toolsOpen, setToolsOpen] = useState(false);
  const [palette, setPalette] = useState(false);
  const [locator, setLocator] = useState<HTMLInputElement | null>(null);
  const locatorAfterPalette = useRef(false);
  const [requested, setRequested] = useState<{scope:string; request:WorkbenchPanelRequest}>();
  const mapTools = useRef<DeskMapTools | null>(null);
  const [toolbarState,reportToolbar]=useState<DeskToolbarState|null>(null);
  const [historyActions,reportHistory]=useState<DraftCommands|null>(null);
  const [preview, setPreview] = useState(false);
  const [revision, setRevision] = useState(0);
  const sidebarKey = "ovg:project-sidebar:" + (account.session.kind === "signed-in" ? account.session.id : "") + (innerWidth < 760 ? ":compact" : ":wide");
  const [projectsExpanded, setProjectsExpanded] = useState(() => {
    try { return localStorage.getItem(sidebarKey + ":expanded") !== "false"; } catch { return true; }
  });
  function toggleProjectGroup() {
    const next = !projectsExpanded;
    setProjectsExpanded(next);
    try { localStorage.setItem(sidebarKey + ":expanded", String(next)); } catch { /* Optional preference. */ }
  }
  const [narrow, setNarrow] = useState(compactQuery.matches);
  useEffect(() => {
    const resize = () => setNarrow(compactQuery.matches);
    compactQuery.addEventListener("change", resize);
    return () => compactQuery.removeEventListener("change", resize);
  }, []);
  const accountDialogOpen = useRef(false);
  const [popup, setPopup] = useState<Popup | null>(null);
  const peekTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const homeOpen = popup === "home" || popup === "home-preview";
  const [showLayers, setShowLayers] = useState(() => {
    try { const value = localStorage.getItem(sidebarKey + ":layers"); if (value !== null) return value === "open"; } catch { /* Optional preference. */ }
    return !compactQuery.matches;
  });
  const [showBrowser, setShowBrowser] = useState(() => {
    try { const value = localStorage.getItem(sidebarKey + ":browser"); if (value !== null) return value === "open"; } catch { /* Optional preference. */ }
    return !compactQuery.matches;
  });
  function changeBrowser(open: boolean) {
    setShowBrowser(open);
    try { localStorage.setItem(sidebarKey + ":browser", open ? "open" : "closed"); } catch { /* Optional preference. */ }
  }
  function changeLayers(open: boolean) {
    setShowLayers(open);
    try { localStorage.setItem(sidebarKey + ":layers", open ? "open" : "closed"); } catch { /* Optional preference. */ }
  }
  function dismiss(restoreFocus = false) {
    clearTimeout(peekTimer.current);
    setPopup(null);
    if (restoreFocus) document.getElementById("desk-trigger-" + (homeOpen ? "home" : popup))?.focus();
  }
  function previewHome() {
    clearTimeout(peekTimer.current);
    if (!popup) peekTimer.current = setTimeout(() => setPopup(current => current ?? "home-preview"), 140);
  }
  function leaveHome() {
    clearTimeout(peekTimer.current);
    peekTimer.current = setTimeout(() => {
      const inside = document.getElementById("desk-project-nav")?.contains(document.activeElement);
      if (!inside) setPopup(current => current === "home-preview" ? null : current);
    }, 180);
  }
  useEffect(() => () => clearTimeout(peekTimer.current), []);
  const [inspector, setInspector] = useState<{path: string; mode: "summary" | "selection"} | null>(null);
  useEffect(() => setInspector(null), [route.path]);
  function changeDetails(mode: "summary" | "selection" | null) {
    setPopup(current => current === "view" ? current : null);
    setInspector(mode ? {path: route.path, mode} : null);
    if (mode) setToolsOpen(false);
  }
  const [query, setQuery] = useState("");
  const [dialog, setDialog] = useState<"create" | "open" | "organization" | null>(null);
  const [projectName, setProjectName] = useState("");
  const [teamName, setTeamName] = useState("");
  const [creating, setCreating] = useState(false);
  const [createError, setCreateError] = useState("");
  const submitted = useRef(false);
  const setupLifetime = useRef<AbortController | null>(null);
  useEffect(() => () => setupLifetime.current?.abort(), []);
  const search = useRef<HTMLInputElement>(null);
  const org = route.org || preferred || organizations?.[0]?.id || "";
  const organization = organizations?.find(entry => entry.id === org);
  const projects = organization && !fault && projectList?.org === org ? projectList.items : noProjects;
  const project = projects.find(entry => entry.id === route.project);
  const filtered = projects.filter(entry => entry.name.toLocaleLowerCase().includes(query.trim().toLocaleLowerCase()));
  const ready = organizations !== null && (!org || !!organization && projectList?.org === org);
  const inaccessible = !!route.project && !!organizations && (!organization || ready && !project);
  const me = account.session.kind === "signed-in" ? account.session : null;
  const shortcuts = useProjectShortcuts(me?.id ?? "", org, projects, project?.id);
  const canCreate = organizations !== null && !!org && (organization?.role === "owner" || organization?.role === "admin") && !fault;
  const canCreateOrganization = organizations !== null && !fault && (initialized === true);
  const needsOrganization = !org && canCreateOrganization;
  const reload = () => {setFault(null); setRevision(n => n + 1);};

  useEffect(() => {
    let active = true;
    void listMyOrganizations(client).then(async items => {
      if (active) setOrganizations(items.filter(item => !item.status || item.status === "active"));
      if (active && items.length > 0) setInitialized(true);
      if (active && items.length === 0) {
        const status = await getBootstrapStatus(client);
        if (active) setInitialized(status.initialized);
      }
    }).catch(err => {if (active) {setOrganizations(null); setProjectList(null); setFault(err);}});
    return () => {active = false;};
  }, [client, revision]);

  useEffect(() => {
    if (!organization) return;
    let active = true;
    void listProjects(client, organization.id).then(items => {
      if (active) setProjectList({org: organization.id, items: items.filter(item => item.organization_id === organization.id && item.status === "active")});
    }).catch(err => {if (active) {setProjectList(null); setFault(err);}});
    return () => {active = false;};
  }, [client, organization?.id, revision]);

  useEffect(() => {
    if (!popup || dialog) return;
    const area = homeOpen ? "home" : popup;
    const outside = (event: Event) => {
      if (area === "account" && accountDialogOpen.current) return;
      if (!(event.target instanceof Element))return;
      const anchor=event.target.closest<HTMLElement>("[data-desk-anchor],[data-workbench-menu-anchor]");
      if((anchor?.dataset.workbenchMenuAnchor??anchor?.dataset.deskAnchor)===area)return;
      setPopup(null);
    };
    const close = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !(area === "account" && accountDialogOpen.current)) {
        event.preventDefault();
        clearTimeout(peekTimer.current);
        setPopup(null);
        document.getElementById("desk-trigger-" + area)?.focus();
      }
    };
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("focusin", outside);
    window.addEventListener("keydown", close);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("focusin", outside);
      window.removeEventListener("keydown", close);
    };
  }, [popup, homeOpen, dialog]);

  function choose(item: Project) {
    setPreview(false);
    setDialog(null); setQuery(""); setPreferred(item.organization_id); setFault(null);
    setPopup(null);
    openPath(projectPath(item.organization_id, item.id));
  }

  function closeProject() {
    setPreview(false);
    setQuery("");
    setPopup(null);
    openPath("/workbench");
  }

  function openBasemap() {
    // In a project, basemaps are layers of the current map, not another workspace.
    if (activeProject) {
      changeLayers(true);
      setPopup(null);
      setBasemapRequest(n => n + 1);
      return;
    }
    setPreview(true);
    setInspector(null);
    setPopup(null);
    openPath("/workbench");
  }

  function startCreate() {
    if (!canCreate) return;
    setCreateError(""); setProjectName(""); setTeamName(""); setDialog("create"); setPopup(null);
  }

  function startOrganization() {
    if (!canCreateOrganization || !me) return;
    setCreateError(""); setTeamName(""); setPopup(null); setDialog("organization");
  }

  async function submitOrganization(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (submitted.current || !canCreateOrganization || !me || !teamName.trim() || !window.isSecureContext) return;
    const lifetime = new AbortController();
    setupLifetime.current?.abort(); setupLifetime.current = lifetime;
    submitted.current = true; setCreating(true); setCreateError("");
    try {
      const {organizations: items, owner} = await createWorkspaceOrganization(client, me.id, teamName, lifetime.signal);
      if (lifetime.signal.aborted) return;
      setOrganizations(items.filter(item => item.status === "active"));
      setInitialized(true); setPreferred(owner.id); setProjectList(null);
      if (route.org) openPath("/workbench",true);
      setProjectName(""); setTeamName(""); setDialog("create"); setRevision(n => n + 1);
    } catch (err) {
      if (lifetime.signal.aborted) return;
      if (err instanceof ApiError && err.status === 403) {
        setCreateError(t("Phiên đăng nhập chưa có quyền tạo tổ chức lúc này. Hãy đăng nhập lại hoặc liên hệ quản trị viên.", "This session is not authorized to create an organization. Sign in again or contact the administrator."));
      } else if (err instanceof ApiError && err.status === 409) {
        setCreateError(t("Trạng thái hệ thống đã thay đổi. Hãy tải lại danh sách trước khi tiếp tục.", "System state changed. Refresh before continuing."));
        reload();
      } else if (err instanceof ApiError && err.status === 401) {
        setCreateError(t("Phiên đăng nhập đã hết hạn. Hãy đăng nhập lại.", "Your session expired. Sign in again."));
      } else {
        setCreateError(t("Chưa xác nhận được kết quả tạo tổ chức. Kiểm tra lại danh sách trước khi thử lại.", "Organization creation was not confirmed. Check the list before retrying."));
        reload();
      }
    } finally {
      if (!lifetime.signal.aborted) {submitted.current = false; setCreating(false);}
    }
  }

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (submitted.current || !canCreate || !org || !projectName.trim()) return;
    submitted.current = true; setCreating(true); setCreateError("");
    try {
      await loadCsrfToken(client);
      const target = org;
      const item = await createProject(client, target, {name: projectName.trim(), slug: projectSlug(projectName)});
      if (item.organization_id !== target) throw Error("scope");
      setProjectList(prev => ({org: target, items: [...(prev?.org === target ? prev.items.filter(p => p.id !== item.id) : []), item]}));
      choose(item); setRevision(n => n + 1);
    } catch (err) {setCreateError(describeError(err, t));}
    finally {submitted.current = false; setCreating(false);}
  }

  const showList = () => {setDialog("open"); setPopup(null); setQuery("");};
  const projectButton = (item: Project) => <button type="button" key={item.id}
    className={"desk-row" + (item.id === route.project ? " selected" : "")} onClick={() => choose(item)}>
    <IconFolder /> <span>{item.name}</span></button>;
  const projectRows = filtered.map(projectButton);
  const listStatus = fault ? <p role="alert">{describeError(fault, t)} <button className="desk-text" onClick={reload}>{t("Thử lại", "Retry")}</button></p>
    : !ready && !inaccessible ? <p role="status">{t("Đang tải…", "Loading…")}</p>
    : <p>{query ? t("Không tìm thấy dự án.", "No matching projects.") : t("Chưa có dự án.", "No projects yet.")}</p>;
  const orgPicker = organizations && organizations.length > 1
    ? <select aria-label={t("Tổ chức", "Organization")} value={org} onChange={event => {
        setPreferred(event.target.value); setQuery(""); setFault(null); openPath("/workbench", true);
      }}>{organizations.map(item => <option key={item.id} value={item.id}>{item.name}</option>)}</select>
    : organization?.name;
  const showProjects = t("Mở dự án", "Open project"), addProject = t("Tạo dự án", "Create project");
  const baseTitle = t("Bản đồ nền", "Basemap");
  const showBase = !route.project && preview;
  const showStart = !route.project && !preview;
  const projectTitle = project?.name ?? (showBase ? baseTitle : t("Tổng thể", "Overview"));
  const baseAction = t("Mở bản đồ nền", "Open basemap");
  const setupNotice = t("Chưa có tổ chức. Hãy tạo tổ chức để bắt đầu làm việc.", "Create an organization to start working.");
  const unavailableSetup = t("Hệ thống đang chờ quản trị viên hoàn tất thiết lập.", "The administrator must finish setup.");
  const sideTitle = t("Dự án", "Projects");
  function shortcutGroup(label: string, items: Project[], pinned = false) {
    const matches = items.filter(item => item.name.toLocaleLowerCase().includes(query.trim().toLocaleLowerCase()));
    if (!matches.length) return null;
    return <div role="group" aria-label={label}>
      {label !== sideTitle && <h3 className="desk-shortcut-title">{label}</h3>}
      {matches.map(item => {
        const pinLabel = (pinned ? t("Bỏ ghim ", "Unpin ") : t("Ghim ", "Pin ")) + item.name;
        const pinId = "desk-pin-" + item.id;
        return <div className="desk-project-entry" key={item.id}>{projectButton(item)}
          <button type="button" className="desk-pin" id={pinId} title={pinLabel} aria-label={pinLabel} aria-pressed={pinned}
            onClick={() => { shortcuts.togglePin(item.id); requestAnimationFrame(() => document.getElementById(pinId)?.focus()); }}>
            <IconPushpin/>
          </button></div>;
      })}
    </div>;
  }
  const infoTitle = t("Thông tin", "Details");
  const accountTitle = t("Tài khoản", "Account");
  const activeProject = !fault && !inaccessible ? project : undefined;
  const scope = JSON.stringify([me?.id, org, activeProject?.id ?? route.path]);
  useEffect(() => {setRequested(undefined);setPalette(false);locatorAfterPalette.current=false;}, [scope]);
  useEffect(() => {
    if (!footerHost) {setLocator(null);return;}
    const find = () => setLocator(footerHost.querySelector<HTMLInputElement>("#desk-project-layer-locator"));
    find();
    const observer = new MutationObserver(find);
    observer.observe(footerHost, {childList:true,subtree:true});
    return () => observer.disconnect();
  }, [footerHost]);
  function openPanel(id: string) {
    if (!activeProject) return;
    setPopup(null);
    setRequested({scope, request:{id}});
  }
  function openBoundPanel(command:CatalogCommandId) {
    const panel = [...panelBindings].find(([,id]) => id === command)?.[0];
    return activeProject && panel ? () => openPanel(panel) : null;
  }
  const draftCommands=historyActions && activeProject && historyActions.account===me?.id &&
    historyActions.org===activeProject.organization_id && historyActions.project===activeProject.id ? historyActions : null;
  const toolbarIdentity=JSON.stringify([me?.id,activeProject?.organization_id??null,activeProject?.id??null]);
  const state=toolbarState?.identity===toolbarIdentity?toolbarState:null;
  const mapReady=!!state?.ready, full=!!state?.full, readable=!!state?.layerReadable;
  const panelAction=(id:string,enabled=!!activeProject)=>enabled?()=>openPanel(id):null;
  const geom=!!state?.geometryEditable,family=state?.geometryFamily,count=state?.selectionCount??0;
  const geometryAction=(kind:Parameters<DeskMapTools["geometry"]>[0],enabled:boolean,expectedFamily?:string)=>enabled?()=>mapTools.current?.geometry(kind,expectedFamily):null;
  const bindings:Partial<Record<CatalogCommandId,(()=>void)|null>> = {
    "edit.undo":draftCommands?.undo, "edit.redo":draftCommands?.redo,
    "project.new":canCreate ? startCreate : null, "project.open":showList,
    "project.close":activeProject ? closeProject : null,
    "view.layers":() => changeLayers(!showLayers), "view.browser":()=>changeBrowser(!showBrowser),
    "map.zoom_in":mapReady?()=>mapTools.current?.zoomBy(1):null,"map.zoom_out":mapReady?()=>mapTools.current?.zoomBy(-1):null,
    "map.north":mapReady?()=>mapTools.current?.north():null,"map.saved_view":state?.savedView?()=>mapTools.current?.savedView():null,
    "map.select":state?.canSelect&&activeProject?()=>mapTools.current?.mode(null):null,
    "map.clear_selection":state?.canSelect&&state.hasSelection&&!state.geometryMode?()=>mapTools.current?.clearSelection():null,
    "map.identify":full?()=>mapTools.current?.mode("identify"):null,
    "map.measure_distance":full?()=>mapTools.current?.mode("distance"):null,"map.measure_area":full?()=>mapTools.current?.mode("area"):null,
    "map.navigation":full?()=>mapTools.current?.mode("navigation"):null,"map.compare":full?()=>mapTools.current?.mode("compare"):null,
    "map.temporal":full?()=>mapTools.current?.mode("temporal"):null,"map.save_configuration":state?.canSave?()=>mapTools.current?.saveMap():null,
    "view.map_tools":panelAction("map-tools",full),"layer.refresh":mapReady&&activeProject?()=>mapTools.current?.refresh():null,
    "layer.transfer":panelAction("transfer",full),"edit.feature_editor":panelAction("feature-editor",!!state?.layerEditable),
    "edit.topology":panelAction("topology",full&&readable),"edit.history":panelAction("history",readable),
    "edit.add_point":geometryAction("create",geom&&family==="Point","Point"),
    "edit.add_line":geometryAction("create",geom&&family==="LineString","LineString"),
    "edit.add_polygon":geometryAction("create",geom&&family==="Polygon","Polygon"),
    "edit.vertex":geometryAction("vertex",geom&&count===1&&family!=="Point"),
    "edit.split":geometryAction("split",geom&&count===1&&family!=="Point"),
    "edit.merge":geometryAction("merge",geom&&count>=2&&count<=100&&family!=="Point"),
    "edit.move":geometryAction("move_batch",geom&&count>=1&&count<=100),
    "edit.rotate":geometryAction("rotate",geom&&count===1),
    "edit.offset":geometryAction("offset",geom&&count===1&&family==="LineString"),
    "edit.snap":state?.canSnap?()=>mapTools.current?.toggleSnap():null,
    "workspace.raster":panelAction("raster"),"workspace.modeler":panelAction("processing-models"),"workspace.survey":panelAction("survey"),
    "view.photogrammetry_tools":panelAction("photogrammetry"),"workspace.ai":panelAction("ai"),
    "view.attributes":readable?openBoundPanel("view.attributes"):null, "layer.manage":mapReady?openBoundPanel("layer.manage"):null,
    "workspace.cad":openBoundPanel("workspace.cad"), "workspace.3d":openBoundPanel("workspace.3d"),
    "workspace.plugins":openBoundPanel("workspace.plugins"), "workspace.layout":openBoundPanel("workspace.layout"),
    "workspace.processing":openBoundPanel("workspace.processing") ?? (activeProject ? () => openTools(!toolsOpen) : null),
    "command.palette":() => {setPopup(null); setPalette(true);},
    "search.open":locator?.isConnected ? () => {if (palette) locatorAfterPalette.current=true; else locator.focus();} : null
  };
  const commandContext: CommandContext = {scope, locale:lang, platform:"web",
    documentType:activeProject || showBase ? "gis" : "start",
    capabilities:new Set(Object.entries(bindings).filter(([,action]) => action).map(([id]) => id))};
  const commands = useDeskCommands(commandContext, bindings, () => !!dialog || palette || accountDialogOpen.current);
  function execute(id:CatalogCommandId) {
    setPopup(null);
    if (!commands.registry.reason(id, commands.current())) void commands.registry.execute(id, commands.current);
  }
  function commandButton(id:CatalogCommandId) {
    const reason = commands.registry.reason(id, commandContext);
    return <button type="button" key={id} disabled={!!reason} title={reason ? reasonText(id,reason) : undefined} onClick={() => execute(id)}>{commandSpec(id).labels[lang]}</button>;
  }
  function reasonText(id:string, reason:string) {
    if (reason === "unsupported-platform") return t("Host Web chưa hỗ trợ lệnh này.", "This command is unavailable on Web.");
    if (reason === "unsupported-document") return t("Loại tài liệu hiện tại chưa hỗ trợ lệnh này.", "Unavailable for this document type.");
    if (id === "project.new") return t("Cần quyền tạo dự án.", "Project creation permission is required.");
    return activeProject ? t("Chưa có thao tác khả dụng trong ngữ cảnh này.", "No operation is available in this context.") :
      t("Hãy mở dự án có quyền truy cập.", "Open an accessible project.");
  }
  function panelButton(panel:Pick<WorkbenchFeaturePanel, "id" | "title">) {
    const command=panelBindings.get(panel.id)??({"map-tools":"view.map_tools","feature-editor":"edit.feature_editor",history:"edit.history",topology:"edit.topology",transfer:"layer.transfer",raster:"workspace.raster","processing-models":"workspace.modeler",survey:"workspace.survey",photogrammetry:"view.photogrammetry_tools",ai:"workspace.ai"} as Record<string,CatalogCommandId>)[panel.id];
    return command ? commandButton(command) : <button type="button" key={panel.id} disabled={!activeProject}
      onClick={() => openPanel(panel.id)}>{panel.title[lang]}</button>;
  }
  if (!me) return null;
  const canShowDetails = showBase || !!activeProject;
  const detailsOpen = canShowDetails && inspector?.path === route.path;
  const details = detailsOpen ? <>
    {activeProject && <dl>
      <dt>{t("Tổ chức", "Organization")}</dt><dd><IconApps />{organization?.name}</dd>
      <dt>{sideTitle}</dt><dd><IconFolder />{activeProject.name}</dd>
    </dl>}
  </> : null;
  const navigator = homeOpen ? <aside id="desk-project-nav" className="desk-side" aria-label={sideTitle}><div className="desk-side-head"><b>OpenVietGIS</b>
        <Tool label={t("Thu gọn thanh bên", "Collapse sidebar")} onClick={() => dismiss(true)}><IconMenuFold /></Tool></div>
        {canCreate && <button className="desk-row" onClick={() => execute("project.new")}><IconFolderAdd />{addProject}</button>}
        <button className="desk-row" onClick={() => execute("project.open")}><IconFolderOpen />{showProjects}</button>
        <button className="desk-row" onClick={closeProject}><IconHome />{t("Trang dự án", "Project home")}</button>
        <button className="desk-row" onClick={openBasemap}><IconLayers />{baseTitle}</button>
        <div className="desk-group"><button type="button" className="desk-group-toggle" aria-expanded={projectsExpanded}
          aria-controls="desk-project-items" onClick={toggleProjectGroup}><span aria-hidden="true">{projectsExpanded ? "▾" : "▸"}</span> {sideTitle}</button><Tool label={t("Làm mới dự án", "Refresh projects")} onClick={reload}><IconRefresh /></Tool></div>
        <div id="desk-project-items" hidden={!projectsExpanded}>
        {orgPicker && <div className="desk-org">{orgPicker}</div>}
        <div className="desk-filter"><IconSearch /><input ref={search} value={query} onChange={e => setQuery(e.target.value)}
          autoComplete="off" aria-label={t("Tìm dự án", "Find projects")} placeholder={t("Tìm dự án", "Find projects")} /></div>
        <div className="desk-list">{filtered.length ? <>
          {shortcutGroup(t("Đã ghim", "Pinned"), shortcuts.pinned, true)}
          {shortcutGroup(t("Gần đây", "Recent"), shortcuts.recent)}
          {shortcutGroup(shortcuts.pinned.length || shortcuts.recent.length ? t("Dự án khác", "Other projects") : sideTitle, shortcuts.other)}
        </> : listStatus}</div>
        </div>
      </aside> : null;
  function openTools(open: boolean) {
    setPopup(null);
    setToolsOpen(open);
    if (open) setInspector(null);
  }
  function runGis(id: Algorithm) {
    openTools(true);
    setAlgorithmRequest({id});
  }
  function gisMenu(ids: readonly Algorithm[]) {
    return ids.map(id => <button key={id} type="button" disabled={!activeProject} onClick={() => runGis(id)}>{gisTools[id]}</button>);
  }
  const documentContent = showBase || activeProject ? null : showStart
    ? <ProjectStartPage lang={lang} pinned={shortcuts.pinned} recent={shortcuts.recent} onOpen={choose}
        onBrowse={showList} onBasemap={openBasemap} onCreateOrganization={needsOrganization ? startOrganization : undefined}
        onCreate={canCreate ? startCreate : undefined} setupNotice={!org && initialized === false ? needsOrganization ? setupNotice : unavailableSetup : undefined}
        loadError={fault ? describeError(fault, t) : undefined} onRetry={reload}/>
    : <section className="desk-empty"><div className="desk-empty-icon"><IconLayers /></div>
        <h2>{inaccessible ? t("Không thể mở dự án", "Cannot open project") : t("Mở một dự án", "Open a project")}</h2>
        <p>{fault ? describeError(fault, t) : inaccessible ? t("Kiểm tra quyền truy cập hoặc chọn dự án khác.", "Check access or choose another project.") :
          initialized === false && !org ? setupNotice :
          t("Chọn dự án để mở bản đồ hoặc bắt đầu với một dự án mới.", "Choose a project to open its map or start with a new project.")}</p>
        <div className="desk-actions">{fault ? <button onClick={reload}><IconRefresh />{t("Thử lại", "Retry")}</button> :
          <>{canCreate && <button className="desk-primary" onClick={startCreate}><IconPlus />{addProject}</button>}
          {!canCreate && <button className="desk-primary" onClick={openBasemap}><IconLayers />{baseAction}</button>}
          <button onClick={showList}><IconFolderOpen />{showProjects}</button></>}</div>
      </section>;
  const toolbarGroups:ToolbarGroup<CatalogCommandId>[]=[
    {id:"project",label:t("Dự án","Project"),row:0,actions:[{command:"project.new",icon:<IconFolderAdd/>},{command:"project.open",icon:<IconFolderOpen/>,tone:"warning"},{command:"map.save_configuration",icon:<IconSave/>,tone:"primary"}]},
    {id:"views",label:t("Hiển thị","View"),row:0,actions:[{command:"view.browser",icon:<IconApps/>,pressed:showBrowser},{command:"view.layers",icon:<IconLayers/>,pressed:showLayers},{command:"command.palette",icon:<IconSearch/>}]},
    {id:"navigation",label:t("Điều hướng bản đồ","Map navigation"),row:0,actions:[{command:"map.zoom_in",icon:<IconZoomIn/>},{command:"map.zoom_out",icon:<IconZoomOut/>},{command:"map.saved_view",icon:<IconExpand/>},{command:"map.north",icon:<IconCompass/>},{command:"layer.refresh",icon:<IconRefresh/>,tone:"primary"}]},
    {id:"selection",label:t("Lựa chọn và nhận dạng","Selection and identify"),row:0,actions:[{command:"map.select",icon:<IconSelectAll/>,tone:"warning",pressed:!!state?.canSelect&&!!activeProject&&!state?.mode&&!state?.geometryMode},{command:"map.clear_selection",icon:<IconCloseCircle/>,tone:"warning"},{command:"map.identify",icon:<IconInfoCircle/>,tone:"primary",pressed:state?.mode==="identify"}]},
    {id:"measure",label:t("Đo đạc","Measurement"),row:0,actions:[{command:"map.measure_distance",icon:<IconMindMapping/>,pressed:state?.mode==="distance"},{command:"map.measure_area",icon:<IconScan/>,pressed:state?.mode==="area"},{command:"map.navigation",icon:<IconLocation/>,tone:"primary",pressed:state?.mode==="navigation"}]},
    {id:"data",label:t("Dữ liệu","Data"),row:1,actions:[{command:"layer.transfer",icon:<IconImport/>,tone:"success"},{command:"view.attributes",icon:<IconList/>},{command:"layer.manage",icon:<IconLayers/>,tone:"primary"}]},
    {id:"digitize",label:t("Số hóa và bắt điểm","Digitizing and snapping"),row:1,actions:[
      {command:"edit.add_point",icon:<IconRecord/>,tone:"success",pressed:family==="Point"&&state?.geometryMode==="create"},
      {command:"edit.add_line",icon:<IconBranch/>,tone:"success",pressed:family==="LineString"&&state?.geometryMode==="create"},
      {command:"edit.add_polygon",icon:<IconScan/>,tone:"success",pressed:family==="Polygon"&&state?.geometryMode==="create"},
      {command:"edit.vertex",icon:<IconPen/>,pressed:state?.vertexEditing},
      {command:"edit.snap",icon:<IconDragDot/>,tone:"primary",pressed:state?.snapEnabled}]},
    {id:"geometry",label:t("Biến đổi hình học","Geometry operations"),row:1,actions:[
      {command:"edit.split",icon:<IconScissor/>,tone:"warning",pressed:state?.geometryMode==="split"},
      {command:"edit.merge",icon:<IconCommon/>,pressed:state?.geometryMode==="merge"},
      {command:"edit.move",icon:<IconDragArrow/>,pressed:state?.geometryMode==="move_batch"},
      {command:"edit.rotate",icon:<IconRotateRight/>,pressed:state?.geometryMode==="rotate"},
      {command:"edit.offset",icon:<IconMindMapping/>,pressed:state?.geometryMode==="offset"}]},
    {id:"edit",label:t("Biên tập","Editing"),row:1,actions:[{command:"edit.feature_editor",icon:<IconEdit/>,tone:"warning"},{command:"edit.undo",icon:<IconUndo/>,label:t("Hoàn tác bản nháp","Undo draft")},{command:"edit.redo",icon:<IconRedo/>,label:t("Làm lại bản nháp","Redo draft")},{command:"edit.topology",icon:<IconCommon/>},{command:"edit.history",icon:<IconHistory/>}]},
    {id:"analysis",label:t("Phân tích","Analysis"),row:1,actions:[{command:"workspace.processing",icon:<IconSettings/>,tone:"primary"},{command:"workspace.modeler",icon:<IconMindMapping/>},{command:"map.compare",icon:<IconCommon/>,pressed:state?.mode==="compare"},{command:"map.temporal",icon:<IconHistory/>,pressed:state?.mode==="temporal"}]}
  ];
  const menus:WorkbenchMenuEntry<MenuId>[]=[
    {id:"project",label:sideTitle,content:<>{canCreateOrganization&&<button type="button" onClick={startOrganization}>{t("Tạo tổ chức","Create organization")}</button>}{canCreate&&commandButton("project.new")}{commandButton("project.open")}{commandButton("map.save_configuration")}{route.project&&commandButton("project.close")}</>},
    {id:"edit",label:t("Sửa","Edit"),content:<>{(["edit.undo","edit.redo","edit.feature_editor","edit.add_point","edit.add_line","edit.add_polygon","edit.vertex","edit.snap","edit.split","edit.merge","edit.move","edit.rotate","edit.offset","edit.history","edit.topology"] as const).map(commandButton)}</>},
    {id:"view",label:t("Hiển thị","View"),content:<><label><input type="checkbox" checked={showBrowser} onChange={()=>execute("view.browser")}/>{t("Trình duyệt nguồn","Data browser")}</label><label><input type="checkbox" checked={showLayers} onChange={()=>execute("view.layers")}/>{t("Lớp dữ liệu","Layers")}</label><label><input type="checkbox" checked={detailsOpen} disabled={!canShowDetails} onChange={event=>changeDetails(event.target.checked?"summary":null)}/>{infoTitle}</label>{commandButton("workspace.layout")}{commandButton("command.palette")}{commandButton("search.open")}</>},
    {id:"map",label:t("Bản đồ","Map"),content:<>{(["map.select","map.clear_selection","map.identify","map.measure_distance","map.measure_area","map.navigation","map.compare","map.temporal","map.saved_view","view.map_tools","layer.manage"] as const).map(commandButton)}<button type="button" onClick={()=>{changeLayers(true);openBasemap();}}>{baseTitle}</button></>},
    {id:"layers",label:t("Lớp","Layer"),content:<>{commandButton("view.browser")}{commandButton("view.layers")}{commandButton("layer.transfer")}{gisMenu(["reproject"])}{commandButton("view.attributes")}{commandButton("layer.manage")}{commandButton("layer.refresh")}</>},
    {id:"vector",label:"Vector",content:gisMenu(vectorTools)},
    {id:"raster",label:"Raster",content:<>{commandButton("workspace.raster")}<button type="button" onClick={()=>{changeLayers(true);openBasemap();}}>{baseTitle}</button></>},
    {id:"cad",label:"CAD",content:commandButton("workspace.cad")},
    {id:"scene",label:"3D",content:commandButton("workspace.3d")},
    {id:"survey",label:t("Trắc địa","Survey"),content:commandButton("workspace.survey")},
    {id:"photo",label:"Flycam",content:commandButton("view.photogrammetry_tools")},
    {id:"layout",label:t("Bản in","Layout"),content:commandButton("workspace.layout")},
    {id:"processing",label:t("Xử lý","Processing"),content:<>{commandButton("workspace.processing")}{modules["./features/processing/panels.tsx"]?.featurePanels.filter(p=>panelBindings.get(p.id)!=="workspace.processing").map(panelButton)}{gisMenu([...vectorTools,"reproject"])}</>},
    {id:"plugins",label:"Plugin",content:modules["./features/platform/panels.tsx"]?.featurePanels.filter(p=>p.id!=="diagnostics"&&p.id!=="ai").map(panelButton)},
    {id:"ai",label:"AI",content:commandButton("workspace.ai")},
    {id:"services",label:t("Cộng tác","Collaboration"),content:modules["./features/collaboration/panels.tsx"]?.featurePanels.map(panelButton)},
    {id:"help",label:t("Trợ giúp","Help"),content:<>{featurePanels.filter(p=>p.id==="diagnostics").map(panelButton)}<a href={repository+"/tree/main/docs"} target="_blank" rel="noreferrer">{t("Tài liệu OpenVietGIS","OpenVietGIS documentation")}</a></>}
  ];
  return <main className="desk">
    <WorkbenchMenuBar entries={menus} active={popup} onToggle={id=>setPopup(popup===id?null:id)} idPrefix="desk" label={t("Menu ứng dụng","Application menu")} className="desk-top"
      start={<a href="/" title={t("Trang chủ OpenVietGIS","OpenVietGIS home")}><img src={brandMark} alt="OpenVietGIS"/></a>}
      end={activeProject&&<h1 className="desk-project-name" title={activeProject.name}>{activeProject.name}</h1>}/>
    <div className="desk-tools">
      <WorkbenchToolbar key={me.id} groups={toolbarGroups} registry={commands.registry} context={commandContext} execute={execute}
        preferenceKey={"ovg:workbench:toolbar:v1:"+me.id} label={t("Thanh công cụ GIS","GIS toolbar")} settingsLabel={t("Tùy chỉnh thanh công cụ","Customize toolbars")}
        reasonText={(id,reason)=>commandSpec(id).labels[lang]+" · "+reasonText(id,reason)} end={<div className="desk-layout-host" ref={setLayoutHost}/>}/>
    </div>
    <nav className="desk-rail" aria-label={t("Điều hướng", "Navigation")}>
      <div className="desk-home-anchor" data-desk-anchor="home" onPointerEnter={event => {if (event.pointerType === "mouse") previewHome();}}
        onPointerLeave={event => {if (event.pointerType === "mouse") leaveHome();}}>
        <button type="button" id="desk-trigger-home" className="desk-tool" title={t("Trang chính", "Home")}
          aria-label={t("Trang chính", "Home")} aria-controls="desk-project-nav" aria-expanded={homeOpen}
          onClick={() => {clearTimeout(peekTimer.current); setPopup(popup === "home" ? null : "home");}}><IconHome/></button>
        {navigator}
      </div>
      <Tool label={showProjects} onClick={() => execute("project.open")}><IconFolderOpen /></Tool>
      <Tool label={infoTitle} active={detailsOpen} disabled={!canShowDetails} onClick={() => changeDetails(detailsOpen ? null : "summary")}><IconInfoCircle /></Tool>
      <div className="desk-rail-end" data-desk-anchor="account">
        <button type="button" id="desk-trigger-account" className="desk-tool" title={accountTitle} aria-label={accountTitle}
          aria-expanded={popup === "account"} aria-haspopup="dialog" aria-controls="desk-account-menu"
          onClick={() => setPopup(popup === "account" ? null : "account")}><IconUser/></button>
        {popup === "account" && <aside id="desk-account-menu" className="desk-account-menu" role="dialog" aria-label={accountTitle}>
        <div className="desk-popover-head"><b>{accountTitle}</b>
          <Tool label={t("Đóng", "Close")} onClick={() => dismiss(true)}><IconClose /></Tool></div>
        <p className="desk-profile">{me.name}</p><GoogleLink lang={lang} disabled={account.busy} onDialogChange={open => {accountDialogOpen.current = open;}}/>
          <button className="desk-row" disabled={account.busy} onClick={async () => {if (await account.signOut()) openPath("/", true);}}>{t("Đăng xuất", "Sign out")}</button>
          {account.logoutFailed && <p role="alert">{t("Đăng xuất chưa thành công.", "Sign-out failed.")}</p>}
      </aside>}
      </div>
    </nav>
    <section className="desk-main" aria-label={projectTitle}>
      <Suspense fallback={<p className="desk-wait" role="status">{t("Đang mở không gian làm việc…", "Opening workspace…")}</p>}>
        <ProjectCanvas key={activeProject ? scope : (showBase ? "basemap" : "chooser")} project={activeProject}
          reportHistory={reportHistory} reportToolbar={reportToolbar} featurePanels={featurePanels} featurePanelRequest={requested?.scope === scope ? requested.request : undefined}
          accountId={me.id} lang={lang} client={client} narrow={narrow} showLayers={showLayers} showBrowser={showBrowser} showStart={showStart}
          browseProjects={showList} openBasemap={openBasemap} toolsOpen={toolsOpen} algorithmRequest={algorithmRequest} closeTools={() => openTools(false)}
          footerHost={footerHost} layoutHost={layoutHost} basemapRequest={basemapRequest} projects={projects} chooseProject={choose} mapTools={mapTools}
          news={showStart ? <ProjectNews lang={lang} onBrowser={() => changeBrowser(true)}/> : null}
          templates={showStart ? <ProjectTemplates lang={lang} onCreate={canCreate ? startCreate : undefined} onCreateOrganization={needsOrganization ? startOrganization : undefined}/> : null}
          details={details} showSelectedDetails={inspector?.mode === "selection"} onInspect={() => changeDetails("selection")}
          onCloseShellPanel={id => {if(id==="layers")changeLayers(false);else if(id==="browser")changeBrowser(false);else changeDetails(null);}}
          documentContent={documentContent}/>
      </Suspense>
    </section>
    <CommandPalette key={scope} registry={commands.registry} context={() => commandContext} aliases={commandAliases}
      disabledReason={reasonText} open={palette} onOpenChange={setPalette} afterClose={() => {
        if (locatorAfterPalette.current) {locatorAfterPalette.current=false; locator?.focus();}
      }}/>
    <WorkbenchStatusBar className="desk-bottom" label={t("Thanh trạng thái","Status bar")} hostRef={setFooterHost}
      end={<>{state?.message&&<span role="status" title={state.message}>{state.message}</span>}{import.meta.env.DEV&&<span className="desk-dev-badge">DEV</span>}</>}/>
    <Modal visible={!!dialog} title={dialog === "organization" ? t("Tạo tổ chức", "Create organization") : dialog === "create" ? addProject : showProjects} footer={null} focusLock escToExit={!creating}
      closable={!creating} maskClosable={!creating} className="desk-modal" onCancel={() => {if (!creating) {setDialog(null); setQuery("");}}}>
      {dialog === "organization" ? <form onSubmit={submitOrganization} autoComplete="off">
        <p>{t("Bạn sẽ là Owner của tổ chức mới.", "You will be the Owner of the new organization.")}</p>
        <label>{t("Tên tổ chức", "Organization name")}<Input name="organizationName" autoComplete="off" required maxLength={100} autoFocus value={teamName} onChange={setTeamName} disabled={creating} placeholder={t("Ví dụ: Công ty ABC", "Example: ABC Company")}/></label>
        {createError && <p role="alert" className="desk-form-error">{createError}</p>}
        {!window.isSecureContext && <p role="alert" className="desk-form-error">{t("Cần kết nối bảo mật.", "A secure connection is required.")}</p>}
        {!canCreateOrganization && <p role="status">{unavailableSetup}</p>}
        <div className="desk-actions"><Button type="primary" htmlType="submit" loading={creating} disabled={!canCreateOrganization || !teamName.trim() || !window.isSecureContext}>{t("Tạo tổ chức", "Create organization")}</Button></div>
      </form> : dialog === "create" ? <form onSubmit={submit}>
        <p>{t("Tổ chức", "Organization")} · {organization?.name}</p>
        <label>{t("Tên dự án", "Project name")}<Input name="projectName" autoComplete="off" required maxLength={100} autoFocus value={projectName} onChange={setProjectName} disabled={creating}/></label>
        {createError && <p role="alert">{createError}</p>}
        <div className="desk-actions"><Button type="primary" htmlType="submit" loading={creating} disabled={!canCreate || !projectName.trim()}>{addProject}</Button></div>
      </form> : dialog === "open" && <div>{organizations && organizations.length > 1 && <div className="desk-org">{orgPicker}</div>}
        <div className="desk-filter"><IconSearch /><input autoFocus aria-label={t("Tìm trong danh sách", "Search project list")} placeholder={t("Tìm dự án", "Find projects")} value={query} onChange={e => setQuery(e.target.value)} /></div>
        <div className="desk-list">{projectRows.length ? projectRows : listStatus}</div>
        {!org && initialized === false && <p>{needsOrganization ? setupNotice : unavailableSetup}</p>}
        {canCreateOrganization && <button type="button" className="desk-row" onClick={startOrganization}><IconPlus/>{t("Tạo tổ chức", "Create organization")}</button>}
        {canCreate && <button className="desk-row" onClick={startCreate}><IconPlus />{addProject}</button>}</div>}
    </Modal>
  </main>;
}
