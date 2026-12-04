import {useEffect, useRef, useState} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import {getSpatialFeature} from "../../../../../packages/client-sdk/src/spatial";
import type {SelectableFootprintEngine} from "../../../../../packages/spatial-workspace/src/maplibre3d";
import {Spatial3DSettings, checkModels, eligibleDem, emptyScene, matchesReference, modelId, modelNumbers, type SceneOptions} from "../../../../web-next/src/Spatial3DSettings";
import {SavedScenePanel, type SceneProfile, type SceneRecord} from "../../../../web-next/src/SavedScenePanel";
import {TilesetPanel, type TilesetRecord} from "../../../../web-next/src/TilesetPanel";
import type {TileFeature} from "../../../../web-next/src/TileFeaturePanel";
import {PointCloudLod} from "../../../../web-next/src/point-cloud/point-cloud-lod";
import {validRaster} from "../../../../web-next/src/raster/raster-contract";
import type {StoredRaster} from "../../../../web-next/src/raster/ProjectRaster";
import type {StudioRow} from "../../../../web-next/src/studio-contract";
import {validFeatureIdentity, verifyReadContext} from "../../../../web-next/src/spatial-snapshot-guard";
import type {WorkbenchFeatureContext} from "../../feature-panels";
import {prepareWorkbenchScene, sceneRow} from "./SceneRenderer";
import {SceneAccess} from "./SceneAccess";
import {useGis} from "../gis/context";
import "./ScenePanel.css";

export function ScenePanel(ctx: WorkbenchFeatureContext) {
  return <SceneAccess {...ctx}>{(path, canEdit, expire) => <SceneWorkspace {...ctx} path={path} canEdit={canEdit} expire={expire}/>}</SceneAccess>;
}
type Props = WorkbenchFeatureContext & {path: string; canEdit: boolean; expire: () => void};
type Tab = "sources" | "catalog" | "tiles";
type DisplayLayer = {id: string; name: string; visible: boolean};

function SceneWorkspace(ctx: Props) {
  const gis=useGis();
  const {client, project, path, lang, layers, selectedFeatureId, activeLayerId, canEdit, expire} = ctx;
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  const [tab, setTab] = useState<Tab>("catalog"), [options, setOptions] = useState(emptyScene);
  const [catalog, setCatalog] = useState<StoredRaster[]>([]), [row, setRow] = useState<StudioRow>();
  const [tile, setTile] = useState<TilesetRecord | null>(null), [saved, setSaved] = useState<SceneRecord | null>(null);
  const [field, setField] = useState(""), [footprintLayer, setFootprintLayer] = useState("");
  const [message, setMessage] = useState(""), [picked, setPicked] = useState(""), [working, setWorking] = useState(false);
  const [ready, setReady] = useState(false), [loading, setLoading] = useState(false);
  const [display, setDisplay] = useState<DisplayLayer[]>([]);
  const [tileFeature, setTileFeature] = useState<TileFeature | null>(null);
  const host = useRef<HTMLDivElement>(null), engine = useRef<SelectableFootprintEngine | null>(null);
  const request = useRef<AbortController | null>(null), stopLod = useRef<(() => void) | undefined>(undefined);
  const active = layers.find(l => l.id === activeLayerId && l.organization_id === project.organization_id && l.project_id === project.id);
  const eligible = layers.filter(l => l.project_id === project.id && l.organization_id === project.organization_id && l.lifecycle === "active" &&
    l.source.lifecycle === "active" && l.source.validation_state === "ready" && l.source.schema.geometry_family === "Polygon" &&
    l.source.feature_count !== null && l.source.feature_count > 0 && l.source.feature_count <= 5000 &&
    l.capabilities.some(c => c.name === "feature_read" && c.available && c.actor_authorized));
  const footprint = eligible.find(l => l.id === footprintLayer);
  const fields = footprint?.source.schema.fields.filter(f => f.type === "integer" || f.type === "decimal") ?? [];
  const currentPin = footprint ? JSON.stringify([footprint.id,footprint.source_id,footprint.layer_revision,footprint.source.content_revision,footprint.source.schema_revision]) : "";
  const dispose = () => {
    request.current?.abort(); request.current = null;
    stopLod.current?.(); stopLod.current = undefined;
    engine.current?.dispose(); engine.current = null;
  };
  const closeViewer = () => {dispose(); setLoading(false); setReady(false); setPicked(""); setDisplay([]); setTileFeature(null);};
  useEffect(() => () => dispose(), []);
  useEffect(() => {
    if (request.current || engine.current) {closeViewer(); setMessage(t("Nguồn GIS thay đổi. Mở lại cảnh đã kiểm tra.", "GIS source changed. Reopen the verified scene."));}
  }, [currentPin]);
  useEffect(() => {
    const a = new AbortController();
    void client.request<{items:StoredRaster[]}>(path + "/raster/layers", {cache:"no-store", signal:a.signal}).then(r => {
      if (!a.signal.aborted) setCatalog(r.items.filter(validRaster));
    }).catch(e => {if (!a.signal.aborted) {if (e?.status === 401) expire(); else setMessage(String(e));}});
    return () => a.abort();
  }, [path, client]);
  useEffect(() => {
    const a = new AbortController();
    setRow(undefined);
    if (active && selectedFeatureId && active.capabilities.some(c => c.name === "feature_read" && c.available && c.actor_authorized)) {
      void getSpatialFeature(client, project.organization_id, project.id, active.id, selectedFeatureId, {
        content_revision:active.source.content_revision, schema_revision:active.source.schema_revision, response_crs:4326, include_geometry:true,
      }, a.signal).then(reply => {
        verifyReadContext(reply.context, active, project.organization_id, project.id);
        if (reply.feature.feature_id !== selectedFeatureId || !validFeatureIdentity(reply.feature)) throw Error("GIS feature pin mismatch");
        if (!a.signal.aborted) setRow(sceneRow(active, reply.feature));
      }).catch(e => {if (!a.signal.aborted) {if (e?.status === 401 || e?.status === 403) expire(); else setMessage(String(e));}});
    }
    return () => a.abort();
  }, [client, active, selectedFeatureId, project.id, project.organization_id]);
  const selected = row?.layer === active && row?.feature.feature_id === selectedFeatureId ? row : undefined;
  const capture = (): SceneProfile => {
    if (!ready || !engine.current || tile || options.pointCloud || options.localMesh) throw Error("Cảnh phiên cục bộ hoặc bộ tile không thể lưu vào kho cảnh.");
    const visible = (id:string) => display.some(l => l.id === id && l.visible);
    const models = checkModels(options).map(m => {
      const pin = m.saved, n = modelNumbers(m);
      if (!pin || !matchesReference(options,pin) || n.scale !== pin.profile.scale || n.rotationDeg !== pin.profile.rotation_deg || n.offset !== pin.profile.offset_m) throw Error("Lưu phiên bản định vị mô hình trước khi lưu cảnh.");
      return {id:pin.id, version:pin.version, visible:visible(pin.id)};
    });
    const camera = engine.current.getCamera();
    if (!models.length && !options.demId && !footprint) throw Error("Chọn ít nhất một mô hình, DEM hoặc lớp polygon trước khi lưu cảnh.");
    return {camera:{...camera, pitch:camera.pitch ?? 0, crs_code:4326}, models,
      footprint:footprint && field ? {layer_id:footprint.id, height_field:field, visible:visible("footprints")} : null,
      dem:options.demId ? {id:options.demId, vertical_reference:options.reference, reference_label:options.label.trim(), visible:visible("terrain")} : null};
  };
  async function openViewer() {
    if (!host.current || working || engine.current || request.current) return;
    const a = new AbortController(); request.current = a;
    setLoading(true); setMessage(""); setPicked("");
    let prepared: SelectableFootprintEngine | undefined;
    try {
      if (!tile && footprintLayer && (!footprint || !fields.some(f => f.field_id === field))) throw Error("Chọn trường chiều cao số hợp lệ.");
      if (!tile && options.demId && !catalog.some(r => r.id === options.demId && eligibleDem(r))) throw Error("DEM không còn khả dụng.");
      prepared = await prepareWorkbenchScene({ctx, path, host:host.current, signal:a.signal, options, tile, row:selected,
        footprint:footprint && field ? {layer:footprint, field} : undefined, view:saved?.profile ?? null,
        onPick:id => {if (!a.signal.aborted) setPicked(id);}, onTileFeature:f => {if (!a.signal.aborted) setTileFeature(f);},
        onStatus:text => {if (!a.signal.aborted) setMessage(text);}});
      a.signal.throwIfAborted(); prepared.activate(); engine.current = prepared;
      if (selected && !tile) prepared.select(selected.key);
      const d: DisplayLayer[] = tile ? [{id:"tileset", name:tile.name, visible:true}] : [];
      if (!tile) {
        if (footprint) d.push({id:"footprints", name:footprint.name, visible:saved?.profile.footprint?.visible ?? true});
        if (options.demId) d.push({id:"terrain", name:catalog.find(r => r.id === options.demId)!.name, visible:saved?.profile.dem?.visible ?? true});
        for (const m of checkModels(options)) d.push({id:modelId(m), name:m.name, visible:saved?.profile.models.find(p => p.id === m.saved?.id && p.version === m.saved?.version)?.visible ?? true});
        if (options.pointCloud) d.push({id:"point-cloud", name:options.pointCloud.name, visible:true});
        if (options.localMesh) d.push({id:"local-mesh", name:options.localMesh.name, visible:true});
      }
      for (const l of d) if (!l.visible) prepared.setLayerVisible(l.id, false);
      const cloud = options.pointCloud;
      if (!tile && cloud?.remote && prepared.replacePointCloud && prepared.onCameraSettled) {
        const viewer = prepared;
        const lod = new PointCloudLod(cloud.remote, cloud, next => {if (!a.signal.aborted) viewer.replacePointCloud?.(next.points);}, s => {if (!a.signal.aborted) setMessage(s);});
        const detach = viewer.onCameraSettled!(c => {if (!a.signal.aborted) lod.update(c);});
        stopLod.current = () => {detach(); lod.dispose();}; lod.update(viewer.getCamera());
      }
      setDisplay(d); setReady(true);
    } catch (e) {
      prepared?.dispose();
      if (!a.signal.aborted) {
        engine.current = null; request.current = null;
        if ((e as {status?:number})?.status === 401 || (e as {status?:number})?.status === 403) expire();
        else setMessage(e instanceof Error ? e.message : String(e));
      }
    } finally {if (!a.signal.aborted) setLoading(false);}
  }
  const tabs: [Tab,string][] = [["catalog",t("Kho cảnh","Scene catalog")],["sources",t("Nguồn 3D","3D sources")],["tiles","3D Tiles"]];
  return <section className="ovg-processing-spatial" aria-label="Cesium 3D">
    <div role="group" aria-label={t("Công cụ cảnh","Scene tools")}>{tabs.map(([id,label]) =>
      <Button key={id} size="small" type={tab === id ? "primary" : "secondary"} aria-pressed={tab === id} disabled={working || loading || (ready && id !== "catalog")} onClick={() => setTab(id)}>{label}</Button>)}</div>
    {tab === "catalog" && !tile && <SavedScenePanel client={client} path={path+"/3d/scenes"} modelPath={path+"/3d/models"}
      mode={ready ? "3d" : "gis"} enabled={!loading} canEdit={canEdit} selected={saved} expire={expire} onBusy={setWorking} capture={capture} onSave={setSaved}
      onLoad={(r,models) => {
        const {dem, footprint:f} = r.profile;
        if (dem && !catalog.some(i => i.id === dem.id && eligibleDem(i))) throw Error("DEM đã đổi hoặc chưa tải xong.");
        if (f && !eligible.some(l => l.id === f.layer_id && l.source.schema.fields.some(s => s.field_id === f.height_field && (s.type === "decimal" || s.type === "integer")))) throw Error("Nguồn polygon hoặc trường chiều cao đã đổi.");
        setSaved(r); setOptions({...emptyScene(), models, demId:dem?.id ?? "", reference:dem?.vertical_reference ?? "local", label:dem?.reference_label ?? ""});
        setFootprintLayer(f?.layer_id ?? ""); setField(f?.height_field ?? ""); setTab("sources");
      }}/>}
    {tab === "sources" && !ready && !tile && <><fieldset disabled={working || loading}><legend>{t("Khối công trình", "Building footprints")}</legend>
      <label>{t("Lớp polygon", "Polygon layer")} <select value={footprintLayer} onChange={e => {setFootprintLayer(e.target.value); setField("");}}>
        <option value="">{t("Bỏ qua", "None")}</option>{eligible.map(l => <option key={l.id} value={l.id}>{l.name}</option>)}</select></label>
      {footprint && <label>{t("Trường chiều cao (m)", "Height field (m)")} <select value={field} onChange={e => setField(e.target.value)}>
        <option value="">—</option>{fields.map(f => <option key={f.field_id} value={f.field_id}>{f.name}</option>)}</select></label>}</fieldset>
      <Spatial3DSettings options={options} onChange={setOptions} rasters={catalog} row={selected} rows={selected ? [selected] : []}
        enabled={!loading} onBusy={setWorking} client={client} modelPath={path+"/3d/models"} canEdit={canEdit} expire={expire}/></>}
    {tab === "tiles" && !ready && <TilesetPanel client={client} path={path + "/3d/tilesets"} layers={layers.filter(l =>
      l.project_id === project.id && l.organization_id === project.organization_id && l.capabilities.some(c => c.name === "feature_read" && c.available && c.actor_authorized))}
      selected={tile} onSelect={setTile} canEdit={canEdit} enabled={!loading} onBusy={setWorking} expire={expire}/>}
    {tile && <p>3D Tiles · {tile.name} <button disabled={ready || working || loading} onClick={() => setTile(null)}>{t("Bỏ chọn","Clear")}</button></p>}
    {ready || loading ? <Button size="small" disabled={working} onClick={closeViewer}>{loading ? t("Dừng tải","Stop loading") : t("Đóng khung 3D","Close 3D view")}</Button> :
      <Button size="small" type="primary" disabled={working} onClick={() => void openViewer()}>{tile?.provenance?.feature_picking ? t("Mở 3D Tiles có chọn đối tượng","Open pickable 3D Tiles") : t("Hiển thị bằng Cesium","Render in Cesium")}</Button>}
    <div ref={host} hidden={!ready && !loading} className="ovg-processing-renderer" aria-label="Cesium 3D"/>
    {ready && gis.surface.current && <div role="group" aria-label={t("Định vị 2D và 3D","Locate between 2D and 3D")}>
      <Button size="small" onClick={()=>{
        const center=gis.surface.current?.getCenter().wrap();
        if(center)engine.current?.focusLocation({point:[center.lng,center.lat]});
      }}>{t("Đến tâm bản đồ 2D trong cảnh","Locate 2D map center in scene")}</Button>
      <Button size="small" disabled={!!gis.editDraft || gis.editBusy} onClick={()=>{
        const camera=engine.current?.getCamera();
        if(!camera || !Number.isFinite(camera.longitude) || Math.abs(camera.longitude)>180 ||
          !Number.isFinite(camera.latitude) || Math.abs(camera.latitude)>85.051129){
          setMessage(t("Tâm cảnh nằm ngoài phạm vi bản đồ 2D.","Scene center is outside the 2D map extent."));return;
        }
        gis.surface.current?.jumpTo({center:[camera.longitude,camera.latitude]});ctx.openPanel("map");
      }}>{t("Đến tâm cảnh trên bản đồ 2D","Locate scene center on 2D map")}</Button>
    </div>}
    {ready && display.map(l => <label key={l.id}><input type="checkbox" checked={l.visible} disabled={working}
      onChange={e => {const visible = e.target.checked; engine.current?.setLayerVisible(l.id, visible); setDisplay(old => old.map(i => i.id === l.id ? {...i,visible} : i));}}/> {l.name}</label>)}
    {picked && <output>{t("Đã chọn","Selected")} · {picked}</output>}
    {tileFeature && <fieldset><legend>{t("Đối tượng nguồn","Source feature")}</legend><code>{tileFeature.feature_id}</code>
      {tileFeature.state === "stale" ? <small>{t("Lớp nguồn đã đổi phiên bản.","Source revision changed.")}</small> : <>
        <dl>{Object.entries(tileFeature.attributes).map(([k,v]) => <div key={k}><dt>{tileFeature.field_names[k] ?? k}</dt><dd>{v == null ? "—" : typeof v === "object" ? JSON.stringify(v) : String(v)}</dd></div>)}</dl>
        <fieldset disabled={!layers.some(l => l.id === tileFeature.layer_id && l.source_id === tileFeature.source_id &&
          l.layer_revision === tileFeature.layer_revision && l.source.content_revision === tileFeature.content_revision && l.source.schema_revision === tileFeature.schema_revision &&
          l.capabilities.some(c=>c.name==="feature_read" && c.available && c.actor_authorized))}>
          <button onClick={()=>ctx.selectLayer(tileFeature.layer_id)}>{t("Chọn lớp","Select layer")} · {tileFeature.layer_name}</button>
          <button disabled={!!gis.editDraft || gis.editBusy}
          onClick={() => {gis.pick(tileFeature.layer_id,tileFeature.feature_id);ctx.openPanel("map");}}>
          {t("Mở đối tượng trên bản đồ","Open feature on map")} · {tileFeature.feature_id}</button></fieldset></>}
    </fieldset>}
    <p role="status">{loading ? t("Đang tải cảnh…","Loading scene…") : message}</p>
  </section>;
}
