import {createContext, lazy, Suspense, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode} from "react";
import {createPortal} from "react-dom";
import {Modal} from "@openvietgis/ui-react/arco";
import {WorkbenchBottomBar} from "./WorkbenchBottomBar";
import {GisProcessingForm, GisProcessingResults, gisTools, type Algorithm} from "./WorkbenchGisProcessing";
import type {ProcessingJob} from "../../../packages/client-sdk/src/platform";
import {WorkbenchToolbox, WorkbenchToolRunner, type WorkbenchToolId, type WorkbenchToolResult} from "./WorkbenchToolbox";
import {Workbench, type PanelSpec, type Scope} from "@openvietgis/ui-react/workbench";
import {commandCatalog} from "@openvietgis/ui-react/commands";
import "@openvietgis/ui-react/styles.css";
import * as ml from "../../web-next/src/map-surface";
import {basemapById, basemaps, switchBasemap, useBasemapChoice} from "./workbench-basemaps";
import {WorkbenchLayerTree, defaultLayerStyle, type WorkbenchLayer} from "./WorkbenchLayerTree";
import {IconFolder, IconInfoCircle, IconStorage} from "@openvietgis/ui-react/arco-icons";
import {subscribeProjectAccessInvalidation} from "../../web-next/src/project-access-sync";
import {invalidateProjectAccess} from "../../web-next/src/project-access-flight";
import {loadProcessingAccess} from "./features/processing/processing-access";
import {cleanLayerView, LayerLabels} from "../../web-next/src/LayerProperties";
import {featureKey, type StudioRow} from "../../web-next/src/studio-contract";
import {QUERY_SELECTION_LIMIT, sameKeys, selectionLayerCurrent} from "../../web-next/src/query-selection";
import {observeMapSize,isLayoutResize} from "../../web-next/src/map-resize";
import {viewportBounds} from "../../web-next/src/viewport-preview";
import {drawSpec, highlight, loadLayerDrawing} from "./features/gis/map-layers";
import {GeometryEditorVisible,GisContext, initialPrintSettings, type GisWorkspace, type EditDraft, type DraftCommands, type MapToolMode, type EditToolRequest, type GeometryAction, pinKey} from "./features/gis/context";
import {panelContributions} from "./features/gis/map-draft";
import {currentHit,cycleHit} from "./features/gis/map-interaction";
import {attachSpacePan} from "./features/gis/space-pan";
import {TASK_PIN_SOURCE} from "../../web-next/src/collaboration/gpu-task-pins";
import {COMMENT_SOURCE} from "../../web-next/src/collaboration/gpu-collaboration";
import {ProfessionalTileStage,tileStackEligible} from "./features/gis/ProfessionalTileStage";
import {SourceCatalog} from "./features/gis/SourceCatalog";
import {ToolPlacementContext,ToolSlot,ToolSurface,type ToolSlotId,type ToolSlotState,type ToolSlots} from "./features/gis/tool-surface";
import {mapSelectionMode,applyMapSelection,type MapSelectionMode} from "../../web-next/src/map-selection";
import {attachBoxSelection} from "./features/gis/box-selection";
import {useMapDraft} from "./features/gis/use-map-draft";
import type {WorkbenchFeaturePanel, WorkbenchPanelRequest} from "./feature-panels";
import "./features/gis/panels.css";
import {describeError, getMap, listSpatialLayers, type Project, type ProjectMap, type SpatialLayer,
  type workspaceClient} from "./project-data";

type Client = ReturnType<typeof workspaceClient>;
type Lang = "vi" | "en";
type ProjectData = {client: Client; map: ProjectMap; layers: SpatialLayer[]; order: string[]; visible: ReadonlySet<string>; entries: ReadonlyMap<string, WorkbenchLayer>; setShown: (ids: string[], show: boolean) => void; move: (id: string, target: string) => void};
type MapStatus = {
  longitude: number; latitude: number; zoom: number; bearing: number; scale?: number;
  setZoom: (value: number) => void; setBearing: (value: number) => void;
};
export type DeskMapTools = {zoomBy:(amount:number)=>void;north:()=>void;mode:(mode:MapToolMode|null)=>void;savedView:()=>void;clearSelection:()=>void;saveMap:()=>void;refresh:()=>void;geometry:(kind:GeometryAction|"vertex",family?:string)=>void;toggleSnap:()=>void};
export type DeskToolbarState={identity:string;ready:boolean;full:boolean;layerReadable:boolean;layerEditable:boolean;hasSelection:boolean;canSave:boolean;savedView:boolean;mode:MapToolMode|null;message:string;geometryFamily:string|null;geometryEditable:boolean;selectionCount:number;geometryMode:GeometryAction|null;vertexEditing:boolean;snapEnabled:boolean;canSnap:boolean;canSelect:boolean};
type DockContent = {basemapRequest: number; registry: ReadonlyMap<string, WorkbenchFeaturePanel>; openLayerPanel: (layer: string, panel: string) => void; showStart: boolean; browseProjects: () => void; openBasemap: () => void; news: ReactNode; templates: ReactNode; reportMap: (status: MapStatus) => void; selected: string | null; inspect: (id: string) => void; details: ReactNode; overview: boolean; showSelectedDetails: boolean; documentContent: ReactNode; lang: Lang; project?: ProjectData; background: ReturnType<typeof useBasemapChoice>};
const DockContext = createContext<DockContent | null>(null);
const MapTools=lazy(()=>import("./features/gis/map-tools/MapTools").then(m=>({default:m.MapTools})));
const FeatureEditorTool=lazy(()=>import("./features/gis/FeatureEditor").then(m=>({default:m.FeatureEditor})));
const builtins: readonly WorkbenchFeaturePanel[] = [
  {id:"attributes", title:{vi:"Bảng thuộc tính",en:"Attributes"}, placement:"below", initialHeight:260,
    component:lazy(()=>import("./features/gis/Attributes").then(m=>({default:m.Attributes})))},
  {id:"layer-properties", title:{vi:"Thuộc tính lớp",en:"Layer properties"}, placement:"right", initialWidth:320,
    component:lazy(()=>import("./features/gis/Properties").then(m=>({default:m.Properties})))},
  {id:"map-tools", title:{vi:"Công cụ bản đồ",en:"Map tools"}, placement:"right", initialWidth:340,
    component:()=> <MapTools/>},
  {id:"feature-editor", title:{vi:"Biên tập đối tượng",en:"Feature editor"}, placement:"right", initialWidth:340,
    component:()=> <FeatureEditorTool/>},
  {id:"history", title:{vi:"Lịch sử",en:"History"}, placement:"below", initialHeight:240,
    component:lazy(()=>import("./features/gis/Review").then(m=>({default:m.History})))},
  {id:"topology", title:{vi:"Kiểm tra topology",en:"Topology checks"}, placement:"below", initialHeight:240,
    component:lazy(()=>import("./features/gis/Review").then(m=>({default:m.Topology})))},
  {id:"layout", title:{vi:"Bố cục in",en:"Print layout"}, placement:"within", document:true,
    component:lazy(()=>import("./features/gis/Layout").then(m=>({default:m.Layout})))}
];
const shellIds = ["map", "browser", "layers", "templates", "news", "details"];
const noPanels: readonly WorkbenchFeaturePanel[] = [];
const noLayers: SpatialLayer[] = [];
const FeaturePanel: PanelSpec["render"] = ({api,containerApi}) => {
  const {registry, lang} = useContext(DockContext)!;
  const state = useContext(GisContext);
  const panel = registry.get(api.id);
  const mapPanel=containerApi.getPanel("map")?.api;
  const subscribe=useCallback((notify:()=>void)=>{
    if(!mapPanel)return ()=>{};
    const editor=api.onDidVisibilityChange(notify),map=mapPanel.onDidVisibilityChange(notify);
    return ()=>{editor.dispose();map.dispose();};
  },[api,mapPanel]);
  const visible=useSyncExternalStore(subscribe,()=>!!mapPanel?.isVisible && api.isVisible);
  if (!panel || !state) return null;
  const Component = panel.component, title = panel.title[lang];
  if(api.id==="map-tools"||api.id==="feature-editor")return <section className="gis-panel" aria-label={title}>
    {state.map?<ToolSlot id={api.id==="map-tools"?"map-dock":"editor-dock"} visible={visible}/>:<p role="status">{lang==="vi"?"Chưa tải được dữ liệu dự án.":"Project data unavailable."}</p>}
  </section>;
  return <section className={builtins.some(p=>p.id===api.id) ? "gis-panel" : "gis-contribution"} aria-label={title}>
    <Suspense fallback={<p role="status">{lang==="vi"?"Đang mở…":"Opening…"}</p>}>
      {state.map ? <GeometryEditorVisible.Provider value={visible}><Component client={state.client} project={state.project} accountId={state.accountId} lang={lang}
        map={state.map} layers={state.layers} activeLayerId={state.activeLayerId} selectedFeatureId={state.selectedFeatureId}
        selectLayer={state.selectLayer} refreshLayers={state.refreshLayers} openPanel={state.openPanel} closePanel={state.closePanel}/>
        </GeometryEditorVisible.Provider>
        : <p role="status">{lang==="vi"?"Chưa tải được dữ liệu dự án.":"Project data unavailable."}</p>}
    </Suspense>
  </section>;
};
function supported(layer: SpatialLayer) {
  return ["Point", "Polygon", "LineString"].includes(layer.source.schema.geometry_family)
    && layer.capabilities.some(c=>c.name==="render" && c.technical_supported && c.available)
    && layer.capabilities.some(c => c.name === "feature_read" && c.actor_authorized && c.available);
}
function canInspect(layer: SpatialLayer) {
  return layer.capabilities.some(cap => cap.name === "metadata_read" && cap.actor_authorized && cap.available);
}

function Layers() {
  const gis=useContext(GisContext);
  const {project, lang, background, selected, inspect, openLayerPanel, showStart, basemapRequest} = useContext(DockContext)!;
  const basemapDetails = useRef<HTMLDetailsElement>(null);
  useEffect(() => {if (basemapRequest && basemapDetails.current) basemapDetails.current.open = true;}, [basemapRequest]);
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  const active = basemapById(background.active);
  return <section className="desk-layers">
    <div className="desk-project-layers">
      {project ? <WorkbenchLayerTree entries={project.entries} order={project.order} visible={project.visible}
        selected={selected} lang={lang} select={gis?.selectLayer??inspect} inspect={inspect} openLayerPanel={openLayerPanel} setShown={project.setShown} move={project.move}
        canChange={!!gis?.mapDraft.editable&&!gis.editBusy&&!gis.editDraft} canGroup={!!gis?.access.write&&!!gis?.mapDraft.editable&&!gis.editBusy&&!gis.editDraft}
        setGroup={(id,group)=>{if(gis?.access.write&&gis.mapDraft.editable&&!gis.editBusy&&!gis.editDraft&&project.entries.get(id)?.layer.capabilities.some(c=>c.name==="style"&&c.technical_supported&&c.available&&c.actor_authorized))gis.mapDraft.patchLayers([id],{group:group||undefined});}}/> :
        <p>{t("Mở dự án để xem các lớp.", "Open a project to see its layers.")}</p>}
    </div>
    {gis?.access.full && project && tileStackEligible(project.entries,project.visible) && <label>
      <input type="checkbox" checked={gis.preferTiles} disabled={!!gis.editDraft || gis.editBusy}
        onChange={e=>gis.setPreferTiles(e.target.checked)}/>{t("Hiển thị bằng tile vector","Use vector tiles")}</label>}
    {!showStart && <><details className="desk-basemaps" ref={basemapDetails}>
      <summary>{t("Bản đồ nền", "Basemap")}<span>{active[lang]}</span></summary>
      <div role="radiogroup" aria-label={t("Bản đồ nền", "Basemap")}>
        {basemaps.map(option => <label key={option.id}>
          <input type="radio" name="desk-basemap" checked={option.id === (background.pending ? background.request.id : background.active)}
            onChange={() => background.choose(option.id)}/>{option[lang]}
        </label>)}
      </div>
      <button type="button" className="desk-basemap-info" onClick={() => inspect("basemap")}>
        <IconInfoCircle/>{t("Thông tin nền", "Basemap details")}
      </button>
    </details>
    {background.pending && <p className="desk-basemap-loading" role="status">{t("Đang tải nền…", "Loading basemap…")}</p>}
    {background.failed && <div className="desk-basemap-error" role="status">
      {t("Chưa tải được ", "Could not load ")}{basemapById(background.request.id)[lang]}.{" "}
      <button type="button" className="desk-text" onClick={() => background.choose(background.request.id)}>{t("Thử lại", "Retry")}</button>
    </div>}</>}
  </section>;
}
function BrowserPanel() {
  const {lang, project, inspect, browseProjects, openBasemap, showStart} = useContext(DockContext)!;
  const gis=useContext(GisContext);
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  const sources=new Map<string,SpatialLayer[]>();
  for(const layer of project?.layers ?? []){
    if(!canInspect(layer))continue;
    const linked=sources.get(layer.source_id);
    if(linked)linked.push(layer);else sources.set(layer.source_id,[layer]);
  }
  return <section className="desk-browser" aria-label={t("Trình duyệt nguồn", "Data browser")}>
    {showStart && <h2>{t("Trình duyệt nguồn", "Data browser")}</h2>}
    <button type="button" className="desk-row" onClick={browseProjects}><IconFolder/>{t("Dự án", "Projects")}</button>
    <button type="button" className="desk-row" onClick={openBasemap}><IconStorage/>{t("Bản đồ nền", "Basemaps")}</button>
    {!!sources.size && <details open>
      <summary>{t("Nguồn dữ liệu dự án", "Project data sources")}</summary>
      {[...sources].map(([id,linked])=><details key={id}><summary>{linked[0]!.source.name} ({linked.length})</summary>
        {linked.map(layer=><button type="button" key={layer.id} className="desk-row" onClick={()=>inspect(layer.id)}>
          <IconStorage/>{layer.name}</button>)}</details>)}
    </details>}
    {gis?.access.full && <SourceCatalog/>}
  </section>;
}
function NewsPanel() { return <>{useContext(DockContext)!.news}</>; }
function TemplatesPanel() { return <>{useContext(DockContext)!.templates}</>; }

function DetailsPanel() {
  const {details, project, selected, lang, background, overview, showSelectedDetails} = useContext(DockContext)!;
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  const basemap = overview || (showSelectedDetails && selected === "basemap") ? basemapById(background.active) : null;
  const layer = showSelectedDetails ? project?.layers.find(item => item.id === selected && canInspect(item)) : undefined;
  const source = layer?.source;
  const crs = source?.stored_crs;
  const geometry = {Point: t("Điểm", "Point"), LineString: t("Đường", "Line"), Polygon: t("Vùng", "Polygon"),
    mixed: t("Hỗn hợp", "Mixed"), unsupported: t("Chưa hỗ trợ", "Unsupported"), unknown: t("Chưa xác định", "Unknown")};
  return <aside className="desk-details" aria-label={t("Thông tin", "Details")}>
    {details}
    {(basemap || layer) && <section className="desk-layer-facts">
      <h3>{basemap ? basemap[lang] : layer?.name}</h3>
      {basemap ? <dl>
        <dt>{t("Loại lớp", "Layer type")}</dt><dd>{t("Bản đồ nền", "Basemap")}</dd>
        {basemap.source && <><dt>{t("Mức thu phóng tối đa", "Maximum tile zoom")}</dt><dd>{basemap.source.maxZoom}</dd></>}
      </dl> : source && <dl>
        <dt>{t("Nguồn dữ liệu", "Data source")}</dt><dd>{source.name}</dd>
        <dt>{t("Hình học", "Geometry")}</dt><dd>{geometry[source.schema.geometry_family]}</dd>
        <dt>{t("Hệ tọa độ lưu trữ", "Stored coordinate system")}</dt><dd>{crs ? crs.authority + ":" + crs.code : t("Chưa xác định", "Unknown")}</dd>
        <dt>{t("Số đối tượng", "Feature count")}</dt><dd>{source.feature_count_state === "known" && source.feature_count != null
          ? source.feature_count.toLocaleString(lang) : t("Chưa có số liệu", "Unavailable")}</dd>
      </dl>}
    </section>}
  </aside>;
}
function DocumentPanel({api}:Parameters<PanelSpec["render"]>[0]) {
  const {documentContent, overview} = useContext(DockContext)!;
  const subscribe=useCallback((notify:()=>void)=>{const d=api.onDidVisibilityChange(notify);return ()=>d.dispose();},[api]);
  const documentVisible=useSyncExternalStore(subscribe,()=>api.isVisible);
  if (overview && documentContent) return <>{documentContent}</>;
  return <><div className="gis-map-document" hidden={!!documentContent}><MapPanel documentVisible={documentVisible&&!documentContent}/></div>{documentContent}</>;
}
function MapPanel({documentVisible}:{documentVisible:boolean}) {
  const {lang, project: context, background: {request, finish}, reportMap} = useContext(DockContext)!;
  const config = context?.map, client = context?.client, entries = context?.entries, visible = context?.visible, order = context?.order;
  const gis = useContext(GisContext);
  const placement=useContext(ToolPlacementContext);
  const sharedMap = gis?.surface;
  const snapRows=gis?.snapRows;
  const tiled=!!(gis?.preferTiles && gis.access.full && !gis.editDraft && !gis.editBusy && entries && visible && tileStackEligible(entries,visible));
  const selectedKey = featureKey(gis?.entries.get(gis.activeLayerId ?? "")?.layer.source_id, gis?.selectedFeatureId);
  const selection = useRef(gis?.selection);
  const interaction=useRef({gis,visible});
  useLayoutEffect(()=>{interaction.current={gis,visible};},[gis,visible]);
  const cameraSet = useRef(false);
  const settledResize = useRef<()=>void>(()=>{});
  const mapRef = useRef<ml.Map | null>(null);
  const host = useRef<HTMLDivElement>(null);
  const [labelRows,setLabelRows] = useState<StudioRow[]>([]);
  const views = useMemo(()=>Object.fromEntries(Array.from(entries ?? [], ([id,e])=>[id,e.view])),[entries]);
  const [surface, setSurface] = useState<ml.Map | null>(null);
  const [fault, setFault] = useState(false);
  const [gestureError,setGestureError]=useState("");
  const [limited, setLimited] = useState<string[]>([]);
  useEffect(() => {
    if (!host.current) return;
    let m: ml.Map;
    try {
      ml.configureMapSurface();
      m = new ml.Map({container: host.current, center: [106.6, 16.2], zoom: 4.6, trackResize:false, renderWorldCopies: false,boxZoom:!sharedMap,
        style: {version: 8, sources: {}, layers: [{id: "paper", type: "background", paint: {"background-color": "#e6eef2"}}]}});
    } catch {setFault(true); return;}
    m.addControl(new ml.NavigationControl({showCompass: false}), "bottom-right");
    m.addControl(new ml.ScaleControl(), "bottom-left");
    let loaded = false;
    const updateStatus = () => {
      if (!loaded || !host.current) return;
      const {lng, lat} = m.getCenter();
      const pixels = Math.max(1, Math.min(100, host.current!.clientWidth / 4));
      const metres = m.unproject([host.current!.clientWidth / 2 + pixels, host.current!.clientHeight / 2]).distanceTo(m.getCenter());
      reportMap({
        longitude: lng, latitude: lat, zoom: m.getZoom(), bearing: m.getBearing(),
        scale: Number.isFinite(metres) && metres > 0 ? Math.max(1, Math.round(metres * 96 / (.0254 * pixels))) : undefined,
        setZoom: value => m.jumpTo({zoom: Math.min(m.getMaxZoom(), Math.max(m.getMinZoom(), value))}),
        setBearing: value => m.jumpTo({bearing: value})
      });
    };
    mapRef.current = m;
    const stopPan=attachSpacePan(m);
    let suppressClick=false;
    const stopBox=sharedMap ? attachBoxSelection(m,()=>interaction.current,v=>{suppressClick=v;},setGestureError) : undefined;
    let cycle:ReturnType<typeof cycleHit>=null;
    m.on("load", () => {loaded=true;setSurface(m); if(sharedMap) sharedMap.current=m; updateStatus();});
    m.on("click", event => {
      const {gis:state,visible:shown}=interaction.current;
      if(suppressClick){suppressClick=false;return;}
      if(!loaded || !state || !shown || state.editBusy || document.body.dataset.ovgSpacePan)return;
      const hits=m.queryRenderedFeatures(event.point);
      if(hits.some(f=>f.source==="ovg-vertex-handles" || f.source===TASK_PIN_SOURCE || f.source===COMMENT_SOURCE || f.source.startsWith("professional-tile-")))return;
      const mode=mapSelectionMode(event.originalEvent);
      const candidates=hits.flatMap(f=>currentHit(f,state.entries,shown) ?? []);
      cycle=cycleHit(candidates,event.point,mode==="replace" ? cycle : null);
      if(cycle)state.selectFeatures(cycle.hit.layer,[cycle.hit.fid],mode);
      else if(mode==="replace")state.clearSelection();
    });
    m.on("moveend", event => {if(!isLayoutResize(event)){cycle=null;updateStatus();}});
    const stopResize = observeMapSize(host.current, m, () => {
      updateStatus();settledResize.current();
    });
    return () => {stopBox?.();stopPan();stopResize(); if(sharedMap) sharedMap.current=null; mapRef.current=null; m.remove();};
  }, [reportMap,sharedMap]);
  useEffect(()=>{
    if(!surface || !config || cameraSet.current)return;
    cameraSet.current=true;
    const camera=config.configuration.default_viewpoint;
    if(camera)surface.jumpTo({center:[camera.longitude,camera.latitude],zoom:camera.zoom,pitch:camera.pitch,bearing:camera.bearing});
  },[config,surface]);
  useEffect(()=>{
    selection.current=gis?.selection;
    if(surface && entries)for(const [id,entry] of entries)highlight(surface,"layer-"+id,entry,gis?.selection);
  },[surface,entries,gis?.selection]);
  useEffect(() => {
    if (surface) return switchBasemap(surface, request.id, lang, ok => finish(request, ok));
  }, [surface, request, lang, finish]);
  useEffect(() => {
    if (tiled) {
      setLimited(previous => previous.length ? [] : previous);
      return;
    }
    if (!surface || !config || !client || !entries || !visible || !order) return;
    const reader = client, catalog = entries, selected = [...order].reverse().filter(id => visible.has(id));
    const m = surface, drawn: string[] = [];
    let task = new AbortController(), timer: ReturnType<typeof setTimeout>;
    function remove(id:string) {
      if(m.getLayer(id+"-casing"))m.removeLayer(id+"-casing");
      if(m.getLayer(id))m.removeLayer(id);
      if(m.getSource(id))m.removeSource(id);
    }
    function clear() {
      for (const id of drawn.splice(0)) remove(id);
    }
    async function render(signal: AbortSignal) {
      const b = m.getBounds(), bounds = viewportBounds(b.getWest(),b.getSouth(),b.getEast(),b.getNorth());
      if(!bounds)return;
      const rows: StudioRow[] = [], partial: string[] = [];
      for (const id of selected) {
        const entry = catalog.get(id);
        if (!entry?.canDisplay || signal.aborted) continue;
        const source = "layer-" + id;
        try {
          const page = await loadLayerDrawing(reader,entry,bounds,signal);
          if(signal.aborted)return;
          const collection={type:"FeatureCollection" as const,features:page.features};
          const prior=m.getSource(source) as ml.GeoJSONSource | undefined;
          if(prior)prior.setData(collection);
          else {
            m.addSource(source,{type:"geojson",data:collection});
            if(!drawn.includes(source))drawn.push(source);
          }
          // A previously failed lower layer may reappear after an upper one has been drawn.
          const above=selected.slice(selected.indexOf(id)+1).map(id=>"layer-"+id).find(id=>m.getLayer(id));
          const before=above && m.getLayer(above+"-casing") ? above+"-casing" : above;
          if(entry.view.lineCasing && entry.layer.source.schema.geometry_family==="LineString" && !m.getLayer(source+"-casing")){
            const casing=entry.view.lineCasing;
            m.addLayer({id:source+"-casing",source,type:"line",minzoom:entry.view.minZoom,maxzoom:entry.view.maxZoom,
              paint:{"line-color":casing.color,"line-width":["+",["get","ovgWidth"],casing.extraWidth*2],"line-opacity":["get","ovgOpacity"]}},before);
          }
          if(!m.getLayer(source))m.addLayer(drawSpec(source,entry),before);
          highlight(m,source,entry,selection.current);
          rows.push(...page.rows);
          if(page.partial)partial.push(entry.layer.name);
        } catch {if(!signal.aborted){remove(source);partial.push(entry.layer.name);}}
      }
      if(!signal.aborted){
        setLimited(partial);setLabelRows(rows);
        if(snapRows)snapRows.current=new Map(rows.map(r=>[JSON.stringify([r.layer.id,r.feature.feature_id]),r]));
      }
    }
    const refresh = () => {
      task.abort(); clearTimeout(timer); task = new AbortController();
      const signal = task.signal;
      timer = setTimeout(() => void render(signal), 90);
    };
    const moved=(event:unknown)=>{if(!isLayoutResize(event))refresh();};
    settledResize.current=refresh;
    refresh(); m.on("moveend", moved);
    return () => {settledResize.current=()=>{};task.abort(); clearTimeout(timer); m.off("moveend", moved); if (m.getStyle()) clear(); setLabelRows([]);if(snapRows)snapRows.current=new Map();};
  }, [surface, client, config, entries, order, visible,snapRows,tiled]);
  return <div className="desk-mapbox"><div className="desk-map-host" ref={host}
    title={config ? (lang==="vi" ? "Giữ Space và rê chuột để di chuyển. Shift+kéo để chọn thêm trong lớp hiện tại." : "Hold Space and move to pan. Shift+drag to add features in the active layer.")
      : (lang==="vi" ? "Giữ Space và rê chuột để di chuyển." : "Hold Space and move to pan.")} aria-label={config
    ? (lang === "vi" ? "Bản đồ dự án" : "Project map") : (lang === "vi" ? "Bản đồ nền" : "Basemap")}/>
    {surface && tiled && <ProfessionalTileStage report={setGestureError}/>}
    {gis&&<><div className="gis-map-hud gis-map-hud-measure" hidden={!placement?.directMap||!documentVisible||!surface} data-map-hud="tools">
      <ToolSlot id="map-hud" visible={!!placement?.directMap&&documentVisible&&!!surface}/>
    </div><div className="gis-map-hud gis-map-hud-editor" hidden={!placement?.directEditor||!documentVisible||!surface} data-map-hud="editor">
      <div className="gis-map-hud-title"><strong>{lang==="vi"?"Biên tập bản đồ":"Map editing"}</strong><button type="button" disabled={gis.editBusy} aria-label={lang==="vi"?"Ẩn công cụ biên tập":"Hide editing tools"} onClick={placement?.hideEditor}>×</button></div>
      <ToolSlot id="editor-hud" visible={!!placement?.directEditor&&documentVisible&&!!surface}/>
    </div></>}
    {surface && !tiled && <LayerLabels map={mapRef} ready rows={labelRows} views={views} selected={selectedKey} selection={gis?.selection} editDisabled/>}
    {gestureError && <span className="desk-map-notice" role="alert">{gestureError}</span>}
    {(fault || limited.length>0) && <span role="status" className="desk-map-notice">{fault
      ? (lang === "vi" ? "Trình duyệt chưa mở được bản đồ WebGL." : "WebGL map unavailable.")
      : (lang === "vi" ? "Hiển thị chưa đầy đủ · " : "Incomplete display · ") + limited.join(", ")}</span>}</div>;
}
type DeskProps = {
  featurePanels?: readonly WorkbenchFeaturePanel[];
  featurePanelRequest?: WorkbenchPanelRequest;
  onInspect: () => void; onCloseShellPanel: (id: "layers"|"browser"|"details") => void; project?: Project; accountId: string; lang: Lang; client: Client; narrow: boolean;
  showLayers: boolean; showBrowser: boolean; details: ReactNode; showSelectedDetails: boolean; documentContent: ReactNode;
  showStart: boolean; news: ReactNode; templates: ReactNode; browseProjects: () => void; openBasemap: () => void;
  toolsOpen: boolean; algorithmRequest?: {id: Algorithm}; closeTools: () => void; footerHost: HTMLElement | null; layoutHost: HTMLElement | null; basemapRequest: number; projects: readonly Project[];
  chooseProject: (project: Project) => void; mapTools: {current: DeskMapTools | null};
  reportHistory: (actions:DraftCommands|null)=>void;
  reportToolbar: (state:DeskToolbarState|null)=>void;
};
export default function ProjectCanvas(props: DeskProps) {
  return <ScopedCanvas key={JSON.stringify([props.accountId, props.project?.organization_id, props.project?.id])} {...props}/>;
}
function ScopedCanvas({featurePanels=noPanels, featurePanelRequest, project, accountId, lang, client, narrow, showLayers, showBrowser, details, showSelectedDetails,
  onInspect, onCloseShellPanel, documentContent, showStart, news, templates, browseProjects, openBasemap, toolsOpen, algorithmRequest, closeTools,
  footerHost, layoutHost, basemapRequest, projects, chooseProject, mapTools,reportHistory,reportToolbar}: DeskProps) {
  const surface = useRef<ml.Map | null>(null);
  const snapRows=useRef<ReadonlyMap<string,StudioRow>>(new Map());
  const [editDraft,setEditDraft]=useState<EditDraft | null>(null);
  const [editBusy,setEditBusy]=useState(false);
  const [mapToolMode,setMapToolMode]=useState<MapToolMode|null>(null);
  const [editToolRequest,setEditToolRequest]=useState<EditToolRequest|null>(null);
  const [toolSlots,setToolSlots]=useState<ToolSlots>({});
  const registerToolSlot=useCallback((id:ToolSlotId,slot:ToolSlotState|null,previous?:HTMLDivElement)=>setToolSlots(old=>{
    if(slot){if(old[id]?.host===slot.host&&old[id]?.visible===slot.visible)return old;return {...old,[id]:slot};}
    if(!old[id]||old[id]?.host!==previous)return old;
    const next={...old};delete next[id];return next;
  }),[]);
  const [directEditor,setDirectEditor]=useState(false);
  const [editorVisited,setEditorVisited]=useState(false);
  const consumeEditToolRequest=useCallback((request:EditToolRequest)=>setEditToolRequest(current=>current===request?null:current),[]);
  const [snapEnabled,setSnapEnabled]=useState(false);
  const [geometryMode,reportGeometryMode]=useState<GeometryAction|null>(null);
  const [geometryHistory,reportGeometryHistory]=useState<DraftCommands|null>(null);
  const [vertexHistory,reportVertexHistory]=useState<DraftCommands|null>(null);
  useLayoutEffect(()=>{reportHistory(editDraft?vertexHistory:geometryHistory);},[reportHistory,editDraft,vertexHistory,geometryHistory]);
  useEffect(()=>()=>reportHistory(null),[reportHistory]);
  const activateMapRef=useRef<()=>void>(()=>{});
  const printSettings=useRef({...initialPrintSettings}), printInFlight=useRef(false);
  const registry = useMemo(()=>new Map((project ? [...builtins, ...panelContributions(featurePanels,
    [...shellIds,...builtins.map(p=>p.id)],commandCatalog.map(c=>c.id))] : []).map(p=>[p.id,p])),[featurePanels,!!project]);
  const [opened,setOpened]=useState<string[]>([]);
  const [closedRight,setClosedRight]=useState<string[]>([]);
  useEffect(()=>setClosedRight([]),[toolsOpen]);
  const shellCloseRef=useRef(onCloseShellPanel);shellCloseRef.current=onCloseShellPanel;
  const closeToolsRef=useRef(closeTools);closeToolsRef.current=closeTools;
  const requestClosePanel=useCallback((id:string)=>{
    if(id==="map"||(id==="feature-editor"&&editBusy)||(id==="layout"&&printInFlight.current))return;
    if(id==="map-tools")setMapToolMode(null);
    if(id==="feature-editor"){setEditToolRequest(null);setDirectEditor(false);}
    setOpened(old=>old.filter(p=>p!==id));
    if(id==="layers"||id==="browser"||id==="details")shellCloseRef.current(id);
    if(id==="news"||id==="templates"){
      const next=[...new Set([...closedRight,id])];setClosedRight(next);
      if(toolsOpen&&next.includes("news")&&next.includes("templates"))closeToolsRef.current();
    }
  },[editBusy,closedRight,toolsOpen]);
  const previousBasemapRequest = useRef(basemapRequest);
  useEffect(() => {
    if (previousBasemapRequest.current !== basemapRequest) {
      previousBasemapRequest.current = basemapRequest;
      if (project) setPanelToOpen({id:"layers"});
    }
  }, [basemapRequest, project]);
  const [feature,setFeature]=useState<{layer:string;source:string;content:string;schema:string;fid:string|null;keys:ReadonlySet<string>}|null>(null);
  const [mapStatus, reportMap] = useState<MapStatus | null>(null);
  const [algorithm, setAlgorithm] = useState<Algorithm>();
  const [gisBusy, setGisBusy] = useState(false);
  const [latestJob, setLatestJob] = useState<ProcessingJob | null>(null);
  const priorAlgorithm = useRef(algorithmRequest);
  useEffect(() => {
    if (algorithmRequest && algorithmRequest !== priorAlgorithm.current) setAlgorithm(algorithmRequest.id);
    priorAlgorithm.current = algorithmRequest;
  }, [algorithmRequest]);
  const [tool, setTool] = useState<WorkbenchToolId | null>(null);
  const [toolDialog, setToolDialog] = useState(false);
  const [toolResult, setToolResult] = useState<WorkbenchToolResult | null>(null);

  const [panelToOpen, setPanelToOpen] = useState<{id: string}>();
  useEffect(()=>{
    if(panelToOpen?.id!=="map")return;
    const frame=requestAnimationFrame(()=>surface.current?.getCanvas().focus({preventScroll:true}));
    return ()=>cancelAnimationFrame(frame);
  },[panelToOpen]);
  const selectionKey = "ovg:inspected-layer:v1:" + JSON.stringify([accountId, project?.organization_id, project?.id]);
  const [selected, setSelected] = useState<string | null>(() => {
    try { return sessionStorage.getItem(selectionKey); } catch { return null; }
  });
  const openPanel = useCallback((id:string)=>{
    if(!registry.has(id) && !shellIds.includes(id))return;
    if(id==="feature-editor"){setEditorVisited(true);setDirectEditor(false);}
    if(id!=="map")setOpened(old=>old.includes(id)?old:[...old,id]);
    if(id==="news"||id==="templates")setClosedRight(old=>old.filter(p=>p!==id));
    setPanelToOpen({id});
  },[registry]);
  const handledRequest=useRef<WorkbenchPanelRequest | undefined>(undefined);
  useEffect(()=>{
    if(featurePanelRequest && handledRequest.current!==featurePanelRequest && (registry.has(featurePanelRequest.id)||shellIds.includes(featurePanelRequest.id))){
      handledRequest.current=featurePanelRequest;openPanel(featurePanelRequest.id);
    }
  },[featurePanelRequest,openPanel,registry]);
  function selectLayer(id:string) {
    const entry=entries.get(id);
    if(id!=="basemap" && !entry?.canInspect && !entry?.layer.capabilities.some(c=>c.name==="feature_read" && c.available && c.actor_authorized))return;
    setSelected(id);
    setFeature(old=>old?.layer===id?old:null);
    try { sessionStorage.setItem(selectionKey, id); } catch { /* Optional tab-local selection. */ }
  }
  function inspect(id:string) {
    selectLayer(id);
    if(id!=="basemap" && !entries.get(id)?.canInspect){openPanel("attributes");return;}
    onInspect();
    setPanelToOpen({id:"details"});
  }
  const [data, setData] = useState<{map: ProjectMap; layers: SpatialLayer[]} | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [retry, setRetry] = useState(0);
  const refreshLayers = useCallback(()=>setRetry(n=>n+1),[]);
  const [access,setAccess]=useState({full:false,write:false});
  useEffect(()=>{if(!access.full||editDraft||editBusy)setMapToolMode(null);},[access.full,editDraft,editBusy]);
  const [navigationImport,setNavigationImport]=useState<File|null>(null);
  useEffect(()=>{if(!access.write || project?.status!=="active")setNavigationImport(null);},[access.write,project?.status]);
  const [preferTiles,setPreferTiles]=useState(false);
  useEffect(()=>{
    if(!project)return;
    let live=true;
    const {organization_id:org,id:pid}=project;
    loadProcessingAccess(client,org,pid,accountId)
      .then(a=>{if(live)setAccess({full:a.unrestricted && a.canRead,write:a.unrestricted && a.canEdit});})
      .catch(()=>{if(live)setAccess({full:false,write:false});});
    const unsubscribe=subscribeProjectAccessInvalidation(scope=>{
      if(scope.account!==accountId || scope.org!==org || scope.project!==pid)return;
      live=false;
      invalidateProjectAccess(client);
      setAccess({full:false,write:false});setNavigationImport(null);setFeature(null);setData(null);refreshLayers();
    });
    return ()=>{live=false;unsubscribe();};
  },[client,accountId,project?.id,project?.organization_id,retry,refreshLayers]);
  const mapDraft=useMapDraft(client,data,selectionKey+":map-operation",accountId,access.write,refreshLayers);
  const {order,references}=mapDraft;
  const visible=useMemo(()=>new Set(references.filter(r=>r.visible).map(r=>r.layer_id)),[references]);
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  useEffect(() => {
    if (!project) return;
    const org = project.organization_id, pid = project.id;
    let active = true;
    async function read() {
      const map = await getMap(client, org, pid);
      if (!active) return;
      if (map.project_id !== pid || map.organization_id !== org) throw Error("scope");
      const layers: SpatialLayer[] = [];
      let after: string | undefined;
      const cursors = new Set<string>(), seen = new Set<string>();
      do {
        const page = await listSpatialLayers(client, org, pid, {limit: 100, after_id: after});
        if (!active) return;
        if (page.project_id !== pid || page.organization_id !== org || page.items.some(l => l.project_id !== pid || l.organization_id !== org
          || l.source.organization_id !== org || l.source.project_id !== pid || l.source_id !== l.source.id)) throw Error("scope");
        for (const layer of page.items) {
          if(seen.has(layer.id))throw Error("Duplicate layer identifier");
          seen.add(layer.id);
          if(layer.lifecycle==="active")layers.push(layer);
        }
        if (page.next_after_id && cursors.has(page.next_after_id)) throw Error("cursor");
        if (page.next_after_id) cursors.add(page.next_after_id);
        after = page.next_after_id ?? undefined;
      } while (after);
      setError(null);
      setData({map, layers});
    }
    void read().catch(err => {if (active) {setError(err);setData(null);}});
    return () => {active = false;};
  }, [client, project?.id, project?.organization_id, retry]);
  const entries = useMemo(() => {
    const entries = new Map<string, WorkbenchLayer>();
    if (data) {
      const {layers} = data;
      const refs = new Map(references.map(ref => [ref.layer_id, ref]));
      for (const layer of layers) {
        const ref = refs.get(layer.id);
        const group = (ref?.group ?? "").split("/").map(part => part.trim()).filter(Boolean).join("/");
        const view=cleanLayerView(ref?.display);
        entries.set(layer.id, {layer, group, view, attributeDrawing: !!Object.keys(ref?.display ?? {}).length
          || (layer.source.feature_count_state==="known" && layer.source.feature_count!==null && layer.source.feature_count<=1000), style: {...defaultLayerStyle, ...ref?.style},
          canDisplay: supported(layer), canInspect: canInspect(layer)});
      }
    }
    return entries;
  }, [data,references]);

  function setShown(ids: string[], show: boolean) {
    mapDraft.patchLayers(ids.filter(id=>entries.get(id)?.canDisplay),{visible:show});
  }

  function move(id: string, target: string) {
    const group = entries.get(id)?.group;
    if (group === undefined || entries.get(target)?.group !== group || id === target) return;
    const peers = order.filter(candidate => entries.get(candidate)?.group === group);
    const from = peers.indexOf(id), to = peers.indexOf(target);
    if (from < 0 || to < 0) return;
    peers.splice(from, 1);peers.splice(to, 0, id);
    let index = 0;
    mapDraft.reorder(order.map(candidate => entries.get(candidate)?.group === group ? peers[index++]! : candidate));
  }

  const projectData: ProjectData | undefined = project && data
    ? {client, ...data, visible, order, entries, setShown, move}
    : undefined;
  const content = documentContent ?? (error
    ? <p role="alert" className="desk-wait">{describeError(error, t)} <button onClick={() => {setError(null); setRetry(n => n + 1);}}>{t("Thử lại", "Retry")}</button></p>
    : project && !data ? <p className="desk-wait" role="status">{t("Đang tải bản đồ…", "Loading map…")}</p> : null);
  const background = useBasemapChoice(accountId, project?.organization_id, project?.id);
  // A common GIS layout policy, isolated persistence for each data scope.
  // New layout revision preserves the previous saved layout without reusing its
  // inconsistent defaults. The chooser is not a map document.
  const mapWorkspace = !!project || !documentContent;
  const scope: Scope = project
    ? {account: accountId, organization: project.organization_id, project: project.id, workspace: "gis-studio-v4-qgis"}
    : mapWorkspace ? {account: accountId, project: "basemap", workspace: "gis-studio-v4-qgis"} : {account: accountId, project: "chooser", workspace: "project-chooser"};
  const layerTitle = lang === "vi" ? "Lớp dữ liệu" : "Layers";
  const detailsTitle = t("Thông tin", "Details");
  const title = documentContent ? t("Tổng thể", "Overview") : t("Bản đồ", "Map");
  const browserTitle = t("Trình duyệt nguồn", "Data browser");
  const newsTitle = toolsOpen ? t("Hộp công cụ", "Processing toolbox") : t("Tin cập nhật", "Updates");
  const templatesTitle = toolsOpen ? t("Kết quả", "Results") : t("Mẫu dự án", "Project templates");
  const panels = useMemo<PanelSpec[]>(() => [
    {id: "map", title, persistent: true, document: true, hideHeaderWhenAlone: mapWorkspace, render: DocumentPanel},
    {id: "layers", title: layerTitle, placement: "below", referencePanel: "browser",
      ...(mapWorkspace && narrow ? {dockGroup: "auxiliary"} : {}),
      fallbackPlacement: narrow ? "below" : "left", outerDock:narrow?undefined:"left", initialWidth: 320, initialHeight: 160, render: Layers,onRequestClose:()=>requestClosePanel("layers")},
    {id: "browser", title: browserTitle, placement: "above", referencePanel: "layers",
      ...(mapWorkspace && narrow ? {dockGroup: "auxiliary"} : {}),
      fallbackPlacement: narrow ? "below" : "left", outerDock:narrow?undefined:"left", initialWidth: 320, initialHeight: narrow ? 150 : 280, resizeHeight: true, render: BrowserPanel,onRequestClose:()=>requestClosePanel("browser")},
    {id: "templates", title: templatesTitle, placement: "below", referencePanel: mapWorkspace ? "map" : "news",
      ...(mapWorkspace ? {dockGroup: narrow ? "auxiliary" : "results"} : {}),
      fallbackPlacement: narrow ? "below" : "right", initialWidth: 320, initialHeight: 170, render: TemplatesPanel,onRequestClose:()=>requestClosePanel("templates")},
    {id: "news", title: newsTitle, placement: mapWorkspace ? narrow ? "below" : "right" : "above", referencePanel: mapWorkspace ? "map" : "templates",
      ...(mapWorkspace ? {dockGroup: narrow ? "auxiliary" : "tools"} : {}),
      fallbackPlacement: narrow ? "below" : "right", outerDock:mapWorkspace&&!narrow?"right":undefined, initialWidth: 320, initialHeight: narrow ? 170 : 235, resizeHeight: true, render: NewsPanel,onRequestClose:()=>requestClosePanel("news")},
    {id: "details", title: detailsTitle, referencePanel: "map", placement: narrow ? "below" : "right",
      ...(mapWorkspace ? {dockGroup: narrow ? "auxiliary" : "tools"} : {}),
      outerDock:mapWorkspace&&!narrow?"right":undefined, initialWidth: 320, initialHeight: 160, render: DetailsPanel,onRequestClose:()=>requestClosePanel("details")},
    ...Array.from(registry.values(),({id,title:label,placement,initialWidth,initialHeight,document})=>({id,title:label[lang],
      placement:document ? "within" as const : narrow || placement==="below" ? "below" as const : "right" as const,
      referencePanel:"map", dockGroup:document ? undefined : narrow ? "auxiliary" : placement==="below" ? "results" : "tools",
      outerDock:mapWorkspace&&!document&&!narrow&&placement!=="below"?"right" as const:undefined,
      initialWidth:document ? initialWidth : Math.min(initialWidth??300,340),
      initialHeight:document ? initialHeight : Math.min(initialHeight??200,narrow?180:240),document,render:FeaturePanel,onRequestClose:()=>requestClosePanel(id),closeDisabled:id==="feature-editor"&&editBusy}))
  ], [title, narrow, layerTitle, browserTitle, newsTitle, templatesTitle, detailsTitle,registry,lang,mapWorkspace,requestClosePanel,editBusy]);
  const showLayerDock = showLayers && (!documentContent || showStart);
  const detailsOpen = !toolsOpen && details != null;
  const showRight = showStart || toolsOpen;
  const shown = useMemo(() => [...new Set(["map", ...(showLayerDock ? ["layers"] : []), ...(showBrowser ? ["browser"] : []),
    ...(showRight ? ["templates", "news"].filter(id=>!closedRight.includes(id)) : []), ...(detailsOpen ? ["details"] : []),...opened.filter(id=>registry.has(id) || shellIds.includes(id))])], [showLayerDock, showBrowser, showRight, detailsOpen,opened,registry,closedRight]);
  const readable = projectData?.layers.filter(canInspect) ?? [];
  const toolbox = <section className="desk-tool-dock" aria-label={newsTitle}>
    <WorkbenchToolbox lang={lang} selected={tool} onSelect={id => {setTool(id); setToolDialog(true);}}
      processing={project ? {client,project,accountId,onAlgorithm:setAlgorithm} : undefined}/>
  </section>;
  const result = toolResult && readable.some(item => item.id === toolResult.layerId) ? toolResult : null;
  const toolResults = <section className="desk-tool-dock" aria-label={templatesTitle}>
    {project && <GisProcessingResults client={client} org={project.organization_id} project={project.id} latest={latestJob} account={accountId} lang={lang} activeProject={project.status==="active"} onPublished={refreshLayers}/>}
    {latestJob && <button type="button" className="desk-text" onClick={() => setRetry(n => n+1)}>Làm mới cây lớp</button>}
    {result && <div className="desk-toolbox-result" role="status">
      <strong>{result.title} · {result.layerName}</strong>
      <dl>{result.rows.map(row => <div key={row.label}><dt>{row.label}</dt><dd>{row.value}</dd></div>)}</dl>
    </div>}
    {tool ? <button type="button" className="desk-row" onClick={() => setToolDialog(true)}>{t("Mở lại công cụ", "Reopen tool")}</button> :
      <p>{t("Chọn công cụ để bắt đầu.", "Choose a tool to get started.")}</p>}
  </section>;
  const activeLayer = selected==="basemap" ? undefined : entries.get(selected ?? "") ?? (readable[0] && entries.get(readable[0].id))
    ?? Array.from(entries.values()).find(e=>e.layer.capabilities.some(c=>c.name==="feature_read" && c.available && c.actor_authorized));
  const activeId=activeLayer?.layer.id ?? null;
  const currentFeature=feature && activeLayer && feature.layer===activeId && feature.source===activeLayer.layer.source_id &&
    feature.content===activeLayer.layer.source.content_revision && feature.schema===activeLayer.layer.source.schema_revision &&
    activeLayer.layer.capabilities.some(c=>c.name==="feature_read" && c.available && c.actor_authorized) ? feature : null;
  const selectedFeatureId=currentFeature?.fid ?? null;
  const selection=useMemo(()=>currentFeature?.keys ?? new Set<string>(),[currentFeature]);
  function selectFeatures(layer:string,fids:string[],mode:MapSelectionMode) {
    const entry=entries.get(layer);
    if(!entry || !fids.length || !entry.layer.capabilities.some(c=>c.name==="feature_read" && c.available && c.actor_authorized))return;
    const source=entry.layer.source;
    if(mode==="remove" && activeId!==layer)return;
    const keys=applyMapSelection(activeId===layer ? selection : new Set<string>(),fids.map(fid=>featureKey(source.id,fid)),mode);
    if(keys.size>QUERY_SELECTION_LIMIT)return;
    selectLayer(layer);
    const preferred=fids.length===1 ? fids[0] : selectedFeatureId;
    const fid=preferred && keys.has(featureKey(source.id,preferred)) ? preferred : keys.values().next().value?.slice(source.id.length+1) ?? null;
    setFeature({layer,source:source.id,content:source.content_revision,schema:source.schema_revision,keys,fid});
  }
  const toolbarIdentity=JSON.stringify([accountId,project?.organization_id??null,project?.id??null]);
  const toolbarReady=!!mapStatus&&!content;
  const toolbarFull=toolbarReady&&!!project&&access.full&&!editBusy&&!editDraft;
  const toolbarRead=toolbarReady&&!!activeLayer?.layer.capabilities.some(c=>c.name==="feature_read"&&c.available&&c.actor_authorized);
  const toolbarEdit=toolbarRead&&access.full&&access.write&&project?.status==="active"&&!editBusy&&!activeLayer?.view.locked&&!!activeLayer?.layer.capabilities.some(c=>c.name==="edit"&&c.available&&c.actor_authorized);
  const geometryFamily=activeLayer?.layer.source.schema.geometry_family??null;
  const geometryAvailable=toolbarEdit&&!!geometryFamily&&["Point","LineString","Polygon"].includes(geometryFamily)&&activeLayer?.layer.source.stored_crs?.code===4326&&!!activeLayer?.canDisplay&&mapDraft.references.some(r=>r.layer_id===activeId&&r.visible);
  const geometryEditable=!!geometryAvailable&&!editDraft;
  const selectionCount=selection.size;
  const vertexEditing=!!editDraft?.shape;
  const canSnap=!!geometryAvailable;
  const canSelect=toolbarReady&&!editBusy&&!editDraft;
  const editPin=activeLayer?pinKey(activeLayer):null;
  useEffect(()=>{if(editToolRequest&&(editToolRequest.pin!==editPin||!access.write||(editToolRequest.kind==="vertex"&&editToolRequest.fid!==selectedFeatureId)))setEditToolRequest(null);},[editToolRequest,editPin,access.write,selectedFeatureId]);
  const toolbarSave=toolbarReady&&mapDraft.writable&&!mapDraft.busy&&!!(mapDraft.pending||(mapDraft.dirty&&!mapDraft.stale));
  const toolbarSaved=toolbarReady&&!!data?.map.configuration.default_viewpoint;
  const toolbarSelected=selection.size>0;
  // Report capabilities only when they change, not on every camera frame.
  useEffect(()=>{reportToolbar({identity:toolbarIdentity,ready:toolbarReady,full:toolbarFull,layerReadable:toolbarRead,layerEditable:toolbarEdit,hasSelection:toolbarSelected,canSave:toolbarSave,savedView:toolbarSaved,mode:mapToolMode,message:mapDraft.message,geometryFamily,geometryEditable,selectionCount,geometryMode,vertexEditing,snapEnabled,canSnap,canSelect});},[reportToolbar,toolbarIdentity,toolbarReady,toolbarFull,toolbarRead,toolbarEdit,toolbarSelected,toolbarSave,toolbarSaved,mapToolMode,mapDraft.message,geometryFamily,geometryEditable,selectionCount,geometryMode,vertexEditing,snapEnabled,canSnap,canSelect]);
  useEffect(()=>()=>reportToolbar(null),[reportToolbar]);
  useLayoutEffect(()=>{
    mapTools.current=toolbarReady&&mapStatus?{
      zoomBy:amount=>{activateMapRef.current();mapStatus.setZoom(mapStatus.zoom+amount);},
      north:()=>{activateMapRef.current();mapStatus.setBearing(0);},
      mode:mode=>{
        if(mode?!toolbarFull:!canSelect)return;
        activateMapRef.current();
        if(editPin&&(geometryMode||editToolRequest))setEditToolRequest({pin:editPin,kind:"stop"});
        setDirectEditor(false);
        const next=mapToolMode===mode?null:mode;
        setMapToolMode(next);
        if(next==="navigation"||next==="compare"||next==="temporal")openPanel("map-tools");
        else {setOpened(old=>old.filter(id=>id!=="map-tools"));openPanel("map");}
        requestAnimationFrame(()=>surface.current?.getCanvas().focus({preventScroll:true}));
      },
      geometry:(kind,family)=>{
        if(!geometryEditable||!editPin||!geometryFamily||(family&&geometryFamily!==family))return;
        if(kind==="vertex"&&(!selectedFeatureId||selectionCount!==1||geometryFamily==="Point"))return;
        if((kind==="split"||kind==="rotate"||kind==="offset")&&selectionCount!==1)return;
        if(kind==="split"&&geometryFamily==="Point"||kind==="offset"&&geometryFamily!=="LineString"||kind==="merge"&&(geometryFamily==="Point"||selectionCount<2)||kind==="move_batch"&&!selectionCount)return;
        if(selectionCount>100&&kind!=="create")return;
        activateMapRef.current();setMapToolMode(null);setOpened(old=>old.filter(id=>id!=="map-tools"));
        setEditToolRequest({pin:editPin,kind,...(kind==="vertex"&&selectedFeatureId?{fid:selectedFeatureId}:{})});
        setEditorVisited(true);
        if(opened.includes("feature-editor"))openPanel("feature-editor");
        else {setDirectEditor(true);openPanel("map");}
      },
      toggleSnap:()=>{if(canSnap)setSnapEnabled(old=>!old);},
      savedView:()=>{const saved=data?.map.configuration.default_viewpoint;if(saved&&surface.current){activateMapRef.current();surface.current.jumpTo({center:[saved.longitude,saved.latitude],zoom:saved.zoom,bearing:saved.bearing,pitch:saved.pitch});}},
      clearSelection:()=>{if(!editBusy&&!editDraft)setFeature(null);},
      saveMap:()=>{if(toolbarSave)void mapDraft.save();},
      refresh:()=>{if(project&&!editBusy&&!editDraft)refreshLayers();}
    }:null;
    return ()=>{mapTools.current=null;};
  });
  const gis: GisWorkspace | null=project ? {mapToolMode,setMapToolMode,editToolRequest,consumeEditToolRequest,snapEnabled,setSnapEnabled,reportGeometryHistory,reportGeometryMode,access,preferTiles,setPreferTiles,entries,editDraft,setEditDraft,editBusy,setEditBusy,printSettings,printInFlight,snapRows,reportHistory:reportVertexHistory,
    navigationImport,stageNavigationImport:file=>{
      if(!file){setNavigationImport(null);return;}
      if(!access.write || project.status!=="active" || editBusy || editDraft || navigationImport)return;
      setNavigationImport(old=>old??file);openPanel("transfer");
    },
    accountId,project,client,lang,map:data?.map,layers:data?.layers ?? noLayers,activeLayerId:activeId,
    selectedFeatureId,selection,applySelection:(layer,before,keys)=>{
      if(!access.full || activeId!==layer.id || !selectionLayerCurrent(activeLayer?.layer,layer) || !sameKeys(before,selection) || keys.size>QUERY_SELECTION_LIMIT)return;
      const prefix=layer.source_id+":";
      if([...keys].some(k=>!k.startsWith(prefix) || k.length===prefix.length))return;
      const fid=keys.has(featureKey(layer.source_id,selectedFeatureId))?selectedFeatureId:keys.values().next().value?.slice(prefix.length) ?? null;
      setFeature({layer:layer.id,source:layer.source_id,content:layer.source.content_revision,schema:layer.source.schema_revision,fid,keys});
    },
    clearSelection:()=>setFeature(null),selectFeatures,
    selectLayer,refreshLayers,openPanel,closePanel:requestClosePanel,surface,mapDraft,pick:(layer,fid,mode="replace")=>{
      if(!fid)return;
      selectFeatures(layer,[fid],mode);
      if(mode==="replace" && entries.get(layer)?.layer.capabilities.some(c=>c.name==="feature_read" && c.available && c.actor_authorized))openPanel("feature-editor");
    }} : null;
  const directMap=!!mapToolMode&&!opened.includes("map-tools");
  const mapToolTarget=toolSlots[directMap?"map-hud":"map-dock"];
  const editorTarget=toolSlots[directEditor?"editor-hud":"editor-dock"];
  const hideEditor=()=>{if(editBusy)return;setDirectEditor(false);setEditToolRequest(null);};
  const placement={register:registerToolSlot,directMap,directEditor,hideEditor};
  return <GisContext.Provider value={gis}><ToolPlacementContext.Provider value={placement}><DockContext.Provider value={{lang, registry, basemapRequest, details, selected:selected==="basemap"?selected:activeId, inspect,
    openLayerPanel:(layer,id)=>{selectLayer(layer);openPanel(id);}, showStart, browseProjects, openBasemap,
    news: toolsOpen ? toolbox : news, templates: toolsOpen ? toolResults : templates, reportMap, overview: !project,
    showSelectedDetails, documentContent: content, project: projectData, background}}>
    <div className={"desk-map-wrap"+(mapWorkspace ? " desk-map-workspace" : "")}>
      <Workbench scope={scope} activatePanel={panelToOpen} onReady={api=>{activateMapRef.current=()=>api.getPanel("map")?.api.setActive();}}
        panels={panels} managed compact={mapWorkspace} fixedDockOrder={mapWorkspace} controlsHost={layoutHost}
        fixedAxis={mapWorkspace ? undefined : narrow ? "height" : "width"}
        canReset={() => !editBusy && !mapDraft.busy && !printInFlight.current && !gisBusy}
        locale={lang} visiblePanels={shown}/>
      {gis?.map&&<ToolSurface target={mapToolTarget} label={t("Công cụ bản đồ","Map tools")}><Suspense fallback={<small role="status">{t("Đang tải công cụ…","Loading tools…")}</small>}>
        <MapTools visible={!!mapToolTarget?.visible} compact={directMap}/>
      </Suspense></ToolSurface>}
      {gis?.map&&editorVisited&&<ToolSurface target={editorTarget} label={t("Biên tập đối tượng","Feature editor")}><GeometryEditorVisible.Provider value={!!editorTarget?.visible}>
        <Suspense fallback={<small role="status">{t("Đang mở trình biên tập…","Loading editor…")}</small>}><FeatureEditorTool compact={directEditor}/></Suspense>
      </GeometryEditorVisible.Provider></ToolSurface>}
      {footerHost && createPortal(<WorkbenchBottomBar lang={lang} map={!content ? mapStatus ?? undefined : undefined}
        placeSearch={!content && project && access.full && !editDraft && !editBusy ? {client,surface} : undefined}
        projects={projects.map(item => ({id: item.id, name: item.name, open: () => chooseProject(item)}))}
        layers={readable.map(item => ({id: item.id, name: item.name, open: () => inspect(item.id)}))}/>, footerHost)}
      {project && algorithm && <Modal visible title={gisTools[algorithm]} footer={null} focusLock
        escToExit={!gisBusy} maskClosable={!gisBusy} closable={!gisBusy} onCancel={() => {if (!gisBusy) setAlgorithm(undefined);}}>
        <GisProcessingForm key={algorithm} client={client} org={project.organization_id} project={project.id} account={accountId}
          algorithm={algorithm} layers={projectData?.layers ?? []} initialLayerId={activeId} busyChanged={setGisBusy}
          onJob={job => {setLatestJob(job);setAlgorithm(undefined);refreshLayers();}}/>
      </Modal>}
      <Modal visible={toolsOpen && toolDialog && !!tool} title={t("Chạy công cụ", "Run tool")} footer={null}
        focusLock onCancel={() => setToolDialog(false)}>
        <WorkbenchToolRunner lang={lang} tool={tool} layers={readable} initialLayerId={selected ?? undefined} projectName={project?.name}
          onResult={report => {setToolResult(report); setToolDialog(false);}}/>
      </Modal>
    </div></DockContext.Provider></ToolPlacementContext.Provider></GisContext.Provider>;
}
