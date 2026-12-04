import {lazy, Suspense, useEffect, useRef, useState} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import {projectApiPath} from "../../../../../packages/client-sdk/src/http";
import type {StoredRaster} from "../../../../web-next/src/raster/ProjectRaster";
import {validRaster} from "../../../../web-next/src/raster/raster-contract";
import type {StudioRow} from "../../../../web-next/src/studio-contract";
import {subscribeProjectAccessInvalidation} from "../../../../web-next/src/project-access-sync";
import type {WorkbenchFeatureContext} from "../../feature-panels";
import {loadProcessingAccess} from "./processing-access";
import {useGis} from "../gis/context";
import {attachRasterTile} from "./raster-map";
import {loadRasterInputs, loadRasterSelection, rasterInputBudget, readableRasterInput,readRasterCatalog} from "./RasterInputs";
import "./RasterPanel.css";

const Analyze = lazy(() => import("../../../../web-next/src/raster/RasterWorkbench")
  .then(module => ({default: module.RasterWorkbench})));
const Georeference = lazy(() => import("../../../../web-next/src/georeference/GeoreferenceWorkbench")
  .then(module => ({default: module.GeoreferenceWorkbench})));
const Report = lazy(() => import("../../../../web-next/src/raster/RasterReportWorkbench")
  .then(module => ({default: module.RasterReportWorkbench<StudioRow>})));
const Terrain = lazy(() => import("../../../../web-next/src/TerrainEngineering")
  .then(module => ({default: module.TerrainEngineering})));

const tools = {
  analyze: ["Phân tích GeoTIFF", "GeoTIFF analysis"],
  georeference: ["Định vị GCP", "GCP georeferencing"],
  contour: ["Đường đồng mức", "Contours"],
  zonal: ["Thống kê theo vùng", "Zonal statistics"],
  terrain: ["Phân tích DEM / TIN", "DEM / TIN analysis"],
};
type Tool = keyof typeof tools;
type Catalog = {items: StoredRaster[]; canEdit: boolean};
const noRows: StudioRow[] = [];

function RasterDocument(ctx: WorkbenchFeatureContext) {
  const {client, project, accountId, layers, activeLayerId, selectedFeatureId, lang} = ctx;
  const org = project.organization_id;
  const pid = project.id;
  const vi = lang === "vi";
  const path = projectApiPath(org, pid) + "/raster/layers";
  const {surface:map,access}=useGis();
  const renderer=map.current;
  const [displayId,setDisplayId]=useState("");
  const [tool, setTool] = useState<Tool | "">("");
  const [catalog, setCatalog] = useState<Catalog | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [revision, setRevision] = useState(0);
  const [saved, setSaved] = useState("");
  const [picked, setPicked] = useState("");
  const [snapshot, setSnapshot] = useState<{pin: string; rows: StudioRow[]}>();
  const [reading, setReading] = useState(false);
  const readController = useRef<AbortController | null>(null);
  const layer = layers.find(item => item.id === activeLayerId);
  const mode = tool === "terrain" ? "terrain" : "zonal";
  const count = rasterInputBudget(layer, mode);
  const pin = JSON.stringify([layer?.id, layer?.source_id, layer?.source.content_revision,
    layer?.source.schema_revision, count, mode, revision, selectedFeatureId, readableRasterInput(layer)]);
  const rows = snapshot?.pin === pin ? snapshot.rows : noRows;
  const selected = rows.find(row => row.feature.feature_id === selectedFeatureId);
  const raster = catalog?.items.find(item => item.id === picked) ?? catalog?.items[0];
  const displayed=catalog?.items.find(item=>item.id===displayId);
  useEffect(()=>{
    if(!access.full || !renderer || !displayed)return;
    return attachRasterTile(renderer,displayed,client.url(path+"/"+encodeURIComponent(displayed.id)+"/tiles/{z}/{x}/{y}.png"),setError);
  },[renderer,access.full,displayed,path,client]);
  const showCatalog = () => { setTool(""); setBusy(false); };

  useEffect(() => {
    return subscribeProjectAccessInvalidation(scope => {
      if (scope.account === accountId && scope.org === org && scope.project === pid) {
        setCatalog(null); setDisplayId(""); setSaved(""); setTool(""); setSnapshot(undefined); setRevision(n => n + 1);
      }
    });
  }, [accountId, org, pid]);
  useEffect(() => {
    const controller = new AbortController();
    setError("");
    setCatalog(null);
    async function refresh() {
      const access = await loadProcessingAccess(client, org, pid, accountId);
      controller.signal.throwIfAborted();
      if (!access.canRead || !access.unrestricted) {
        throw new Error(vi ? "Cần quyền đọc toàn dự án để sử dụng raster." : "Project-wide read access is required for raster tools.");
      }
      const items=await readRasterCatalog(client,org,pid,controller.signal);
      setCatalog({items, canEdit: access.canEdit && project.status === "active"});
    }
    void refresh().catch(reason => {
      if (!controller.signal.aborted) setError(reason instanceof Error ? reason.message : String(reason));
    });
    return () => controller.abort();
  }, [client, org, pid, accountId, project.status, path, revision, vi]);
  useEffect(() => {
    setSnapshot(undefined);
    setReading(false);
    return () => readController.current?.abort();
  }, [pin]);

  async function loadLayer(selectionOnly: boolean) {
    if (!catalog || !layer || reading || !readableRasterInput(layer) ||
        (selectionOnly ? !selectedFeatureId : !count)) return;
    readController.current?.abort();
    const controller = new AbortController();
    readController.current = controller;
    setReading(true); setError(""); setSnapshot(undefined);
    try {
      const access = await loadProcessingAccess(client, org, pid, accountId);
      controller.signal.throwIfAborted();
      if (!access.canRead || !access.unrestricted) {
        setCatalog(null); setSaved(""); showCatalog();
        throw new Error(vi ? "Quyền đọc dự án đã thay đổi." : "Project read access changed.");
      }
      const data = selectionOnly && selectedFeatureId
        ? await loadRasterSelection(ctx, layer, selectedFeatureId, controller.signal)
        : await loadRasterInputs(ctx, layer, mode, controller.signal);
      controller.signal.throwIfAborted();
      setSnapshot({pin, rows: data});
    } catch (reason) {
      if (!controller.signal.aborted) setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      if (!controller.signal.aborted) setReading(false);
    }
  }

  function onStored(receipt: StoredRaster) {
    if (validRaster(receipt)) { setPicked(receipt.id); setSaved(receipt.name); }
    showCatalog();
    setRevision(n => n + 1);
  }
  const shared = {client, org, pid, map, ready: !!renderer, close: showCatalog, onBusy: setBusy};
  return <section className="desk-toolbox-runner ovg-raster-panel" aria-label={vi ? "Công cụ raster" : "Raster tools"}>
    <header className="ovg-raster-toolbar">
      <label>{vi ? "Công cụ" : "Tool"} <select value={tool} disabled={busy || reading || !catalog}
        onChange={event => { setError(""); setTool(event.target.value as Tool | ""); }}>
        <option value="">{vi ? "Danh mục raster" : "Raster catalog"}</option>
        {(Object.keys(tools) as Tool[]).map(id => <option key={id} value={id}>{tools[id][vi ? 0 : 1]}</option>)}
      </select></label>
      {!tool && <Button size="small" onClick={() => {setCatalog(null); setRevision(n => n + 1);}}>
        {vi ? "Tải lại" : "Refresh"}
      </Button>}
    </header>
    {error && <p role="alert">{error}</p>}
    {!catalog && !error && <p role="status">{vi ? "Đang kiểm tra quyền và đọc danh mục…" : "Checking access and loading catalog…"}</p>}
    {catalog && !tool && <>
      {saved && <p role="status">{vi ? "Đã nhận biên nhận lưu" : "Storage receipt received"} · {saved}</p>}
      {!raster ? <p>{vi ? "Dự án chưa có raster. Chọn Phân tích GeoTIFF để mở tệp." : "This project has no rasters. Choose GeoTIFF analysis to open a file."}</p> : <>
        <label>{vi ? "Raster đã lưu" : "Stored raster"} <select value={raster.id} onChange={e => setPicked(e.target.value)}>
          {catalog.items.map(item => <option key={item.id} value={item.id}>{item.name}</option>)}
        </select></label>
        <button type="button" disabled={!renderer || !access.full} aria-pressed={displayId===raster.id}
          onClick={()=>{setError("");setDisplayId(displayId===raster.id?"":raster.id);}}>
          {displayId===raster.id ? (vi?"Ẩn raster trên bản đồ":"Hide raster on map") : (vi?"Hiện raster trên bản đồ":"Show raster on map")}</button>
        <button type="button" disabled={!renderer} onClick={()=>renderer?.fitBounds(raster.bounds,{padding:40,maxZoom:19})}>
          {vi?"Đến phạm vi raster":"Zoom to raster"}</button>
        <dl className="desk-toolbox-result">
          <dt>CRS</dt><dd>EPSG:{raster.epsg}</dd>
          <dt>{vi ? "Lưới" : "Grid"}</dt><dd>{raster.width} × {raster.height} · {raster.output_bands ?? 1} band</dd>
          <dt>{vi ? "Phương pháp" : "Method"}</dt><dd>{raster.method}</dd>
          <dt>Min / Max</dt><dd>{raster.stats.min} / {raster.stats.max}</dd>
          <dt>NoData</dt><dd>{raster.stats.nodata}</dd>
        </dl>
        <a download={raster.id + ".tif"} href={client.url(path + "/" + encodeURIComponent(raster.id) + "/file")}>
          {vi ? "Tải GeoTIFF" : "Download GeoTIFF"}
        </a>
      </>}
    </>}
    {catalog && tool && <>
      <p className="desk-toolbox-note">{vi
        ? "Dữ liệu raster chọn để xử lý sẽ được gửi tới máy chủ dự án. Kết quả xem hoặc tải trong dock."
        : "Raster inputs selected for server processing are sent to the project server. Inspect or download results in this dock."}</p>
      {(tool === "zonal" || tool === "terrain" || tool === "analyze") && <div className="ovg-raster-toolbar">
        {tool !== "terrain" && <Button size="small" disabled={busy || reading || !selectedFeatureId || !readableRasterInput(layer)}
          onClick={() => void loadLayer(true)}>
          {vi ? "Đọc polygon đang chọn" : "Read selected polygon"}
        </Button>}
        {tool !== "analyze" && <Button size="small" disabled={busy || reading || !count} onClick={() => void loadLayer(false)}>
          {vi ? "Đọc hình học lớp đang chọn" : "Read active layer geometry"}
        </Button>}
        <small>{layer?.name ?? (vi ? "Chọn lớp vector trong cây lớp" : "Select a vector layer in the layer tree")}
          {rows.length > 0 && " · " + rows.length}
        </small>
      </div>}
      <Suspense fallback={<p role="status">{vi ? "Đang mở công cụ…" : "Opening tool…"}</p>}>
        {tool === "analyze" && <Analyze {...shared} canStore={catalog.canEdit} catalog={catalog.items}
          selectedGeometry={selected?.geometry} onStored={onStored}/>}
        {tool === "georeference" && <Georeference {...shared}/>}
        {(tool === "contour" || tool === "zonal") && <Report key={tool + pin} {...shared} method={tool}
          catalog={catalog.items} rows={rows} selected={selected?.key ?? ""} label={row => row.feature.feature_id}/>}
        {tool === "terrain" && <Terrain client={client} org={org} pid={pid} map={renderer} rows={rows}
          rasters={catalog.items} canWrite={false} close={showCatalog} onBusy={setBusy}
          onStored={onStored} expire={() => { setCatalog(null); setSaved(""); showCatalog(); setRevision(n => n + 1); }}/>}
      </Suspense>
      {tool === "terrain" && catalog.canEdit && <p className="desk-toolbox-note">{vi
        ? "Để lưu DEM tạo từ TIN, tải GeoTIFF rồi chọn Phân tích GeoTIFF → Lưu thành layer dự án."
        : "To store a TIN-derived DEM, download its GeoTIFF, then choose GeoTIFF analysis and save it as a project layer."}</p>}
    </>}
  </section>;
}

export function RasterPanel(context: WorkbenchFeatureContext) {
  const {access}=useGis();
  return access.full ? <RasterDocument key={JSON.stringify([context.accountId, context.project.organization_id, context.project.id])} {...context}/>
    : <p role="status">{context.lang==="vi"?"Raster cần quyền đọc toàn dự án.":"Raster requires project-wide read access."}</p>;
}
