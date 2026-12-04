import {useEffect, useLayoutEffect, useRef, useState} from "react";
import {getMapDisplayExtent} from "../../../../../packages/client-sdk/src/maps";
import {renameSpatialLayer} from "../../../../../packages/client-sdk/src/spatial";
import {loadCsrfToken} from "../../project-data";
import {verifyReadContext} from "../../../../web-next/src/spatial-snapshot-guard";
import {captureViewpoint} from "./map-draft";
import {LayerProperties} from "../../../../web-next/src/LayerProperties";
import type {StudioRow} from "../../../../web-next/src/studio-contract";
import {readStylePopulation} from "./map-layers";
import {useGis, canRead, errorText, pinKey} from "./context";
import type {WorkbenchLayer} from "../../WorkbenchLayerTree";
import {MapHistory} from "./MapHistory";

export function Properties() {
  const {entries, activeLayerId, mapDraft: d, map, surface, lang,access,accountId,openPanel} = useGis();
  const [viewError,setViewError]=useState(false);
  const t=(vi:string,en:string)=>lang==="vi"?vi:en;
  const saved=map?.configuration.default_viewpoint;
  const entry = entries.get(activeLayerId ?? "");
  return <><button type="button" onClick={()=>openPanel("map-tools")}>{t("Mở công cụ bản đồ","Open map tools")}</button>{entry?.canInspect ? <Controls key={pinKey(entry)} entry={entry}/> : <p>Chọn lớp trong cây dữ liệu.</p>}
    <fieldset><legend>{t("Góc nhìn mặc định của bản đồ","Default map view")}</legend>
      <button disabled={!surface.current || !saved} onClick={()=>{
        if(saved)surface.current?.jumpTo({center:[saved.longitude,saved.latitude],zoom:saved.zoom,bearing:saved.bearing,pitch:saved.pitch});
      }}>{t("Về góc nhìn đã lưu","Go to saved view")}</button>
      <button disabled={!surface.current || !d.editable || !d.writable} onClick={()=>{
        const m=surface.current;
        if(!m)return;
        const value=captureViewpoint({center:m.getCenter().toArray(),zoom:m.getZoom(),bearing:m.getBearing(),pitch:m.getPitch()});
        setViewError(!value);
        if(value)d.setViewpoint({mode:"set",value});
      }}>{t("Dùng góc nhìn hiện tại","Use current view")}</button>
      {saved && <button disabled={!d.editable || !d.writable} onClick={()=>{d.setViewpoint({mode:"clear"});setViewError(false);}}>
        {t("Bỏ góc nhìn mặc định","Clear default view")}</button>}
      {viewError && <p role="alert">{t("Góc nhìn nằm ngoài phạm vi lưu của bản đồ.","View exceeds the map's supported range.")}</p>}
      {d.viewpoint?.mode==="set" && <p role="status">{t("Góc nhìn chờ lưu","View pending save")} · {d.viewpoint.value.longitude.toFixed(5)}, {d.viewpoint.value.latitude.toFixed(5)} · z{d.viewpoint.value.zoom.toFixed(2)}</p>}
      {d.viewpoint?.mode==="clear" && <p role="status">{t("Sẽ bỏ góc nhìn khi lưu cấu hình.","Saving will clear the default view.")}</p>}
    </fieldset>
    {access.full && map && <MapHistory key={JSON.stringify([accountId,map.organization_id,map.project_id,map.map_id])} mapId={map.map_id}/>}
    <footer className="gis-actions">
      <button disabled={!d.writable || d.busy || (!d.pending && (!d.dirty || d.stale))}
        onClick={()=>void d.save()}>{d.pending ? "Đối soát biên nhận bản đồ" : "Lưu cấu hình bản đồ"}</button>
      <button disabled={!d.dirty || d.busy || !!d.pending} onClick={d.discard}>Bỏ thay đổi bản đồ</button>
    </footer>
    {d.stale && <p role="alert">Revision bản đồ đã đổi. Giữ bản nháp để kiểm tra trước khi bỏ thay đổi.</p>}
    {d.message && <p role="status">{d.message}</p>}
  </>;
}
function Controls({entry}: {entry: WorkbenchLayer}) {
  const {surface, client, accountId, project, access, refreshLayers, mapDraft: d} = useGis();
  const {layer, view, style} = entry;
  const {source} = layer;
  const canStyle=layer.capabilities.some(c=>c.name==="style" && c.technical_supported && c.actor_authorized && c.available);
  const [error,setError] = useState("");
  const [rows,setRows] = useState<StudioRow[] | null>(null);
  const [reading,setReading] = useState(false);
  const styleRead=useRef<AbortController|null>(null);
  const styleEligible=canStyle && canRead(entry) && source.feature_count_state==="known" &&
    source.feature_count!==null && source.feature_count<=(access.full ? 2000 : 1000);
  useLayoutEffect(()=>{
    setRows(null);
    return ()=>{styleRead.current?.abort();};
  },[access.full,styleEligible]);
  const [name,setName]=useState(layer.name);
  const [group,setGroup]=useState(entry.group);
  const [renaming,setRenaming]=useState(false);
  const renameLock=useRef(false);
  useEffect(()=>{setName(layer.name);},[layer.name]);
  useEffect(()=>{setGroup(entry.group);},[entry.group]);
  const current = useRef(true);
  useEffect(()=>{current.current=true;return ()=>{current.current=false;};},[]);
  async function zoom() {
    try {
      setError("");
      const r = await getMapDisplayExtent(client,project.organization_id,project.id,layer.id,
        {content_revision:source.content_revision,schema_revision:source.schema_revision});
      if (!current.current) return;
      verifyReadContext(r.context,layer,project.organization_id,project.id);
      if(r.state!=="available"){setError("Lớp chưa có phạm vi hiển thị.");return;}
      const [w,s,e,n]=r.bounds;
      surface.current?.fitBounds([[w,s],[e,n]],{padding:32,maxZoom:18});
    } catch(reason){if(current.current)setError(errorText(reason));}
  }
  const patch = (p: Parameters<typeof d.patchLayers>[1])=>d.patchLayers([layer.id],p);
  async function rename() {
    if(!access.write || renameLock.current || !name.trim() || name.trim()===layer.name)return;
    renameLock.current=true;setRenaming(true);setError("");
    try {
      await loadCsrfToken(client);
      if(!current.current)return;
      const r=await renameSpatialLayer(client,project.organization_id,project.id,layer.id,{expected_revision:layer.layer_revision,name:name.trim()});
      if(r.organization_id!==project.organization_id || r.project_id!==project.id || r.resource_id!==layer.id ||
        r.resource_type!=="layer" || !r.change_id || r.prior_revision?.layer_revision!==layer.layer_revision ||
        r.new_revision.layer_revision!==layer.layer_revision+1)throw Error("Biên nhận đổi tên không khớp.");
    }catch(e){if(current.current)setError(errorText(e));}
    finally{renameLock.current=false;if(current.current){setRenaming(false);refreshLayers();}}
  }
  async function openStyle() {
    if(!styleEligible)return;
    styleRead.current?.abort();
    const controller=new AbortController();styleRead.current=controller;
    setError("");setReading(true);
    try {
      const page=await readStylePopulation(client,entry,access.full,controller.signal);
      if(!current.current || controller.signal.aborted)return;
      if(!page.complete)throw Error("Phân lớp cần đầy đủ thuộc tính của nguồn ở cùng revision.");
      setRows(page.rows);
    }catch(e){if(current.current && !controller.signal.aborted)setError(errorText(e));}finally{if(current.current && styleRead.current===controller)setReading(false);}
  }
  return <>
    <strong>{layer.name}</strong><p>{source.name} · {source.schema.geometry_family} · EPSG {source.stored_crs?.code ?? "?"}</p>
    <label>Tên lớp<input maxLength={120} value={name} disabled={!access.write || renaming} onChange={e=>setName(e.target.value)}/></label>
    <button disabled={!access.write || renaming || !name.trim() || name.trim()===layer.name} onClick={()=>void rename()}>Lưu tên lớp</button>
    <button disabled={!canRead(entry) || !surface.current} onClick={()=>void zoom()}>Zoom tới phạm vi lớp</button>
    {error && <p role="alert">{error}</p>}
    <fieldset disabled={!d.editable || !canStyle}><legend>Ký hiệu và nhãn bản đồ</legend>
      <label>Nhóm lớp<input maxLength={200} value={group} onChange={e=>setGroup(e.target.value)} placeholder="Nhóm/Nhóm con"/></label>
      <button disabled={group===entry.group} onClick={()=>{
        const path=group.trim(), parts=path.split("/");
        if(path && (parts.length>4 || parts.some(s=>!s || s!==s.trim()))){setError("Chọn tối đa bốn cấp nhóm, mỗi cấp có tên.");return;}
        patch({group:path || undefined});setError("");
      }}>Áp dụng nhóm</button>
      <label>Màu cơ bản<input type="color" value={style.color} onChange={e=>patch({style:{...style,color:e.target.value}})}/></label>
      <label>Độ đậm<input type="range" min="0" max="1" step=".01" value={style.opacity}
        onChange={e=>patch({style:{...style,opacity:Number(e.target.value)}})}/><output>{Math.round(style.opacity*100)}%</output></label>
      <label>Trường nhãn<select value={view.labelField} onChange={e=>patch({display:{labelField:e.target.value}})}>
        <option value="">Không dùng trường nhãn</option>{source.schema.fields.map(f=><option key={f.field_id} value={f.field_id}>{f.name}</option>)}</select></label>
      <label><input type="checkbox" checked={!view.labelHidden} onChange={e=>patch({display:{labelHidden:!e.target.checked}})}/>Hiển thị nhãn</label>
      <label><input type="checkbox" checked={view.selectable} onChange={e=>patch({display:{selectable:e.target.checked}})}/>Cho phép chọn trên bản đồ</label>
      <button disabled={!styleEligible || reading} onClick={()=>void openStyle()}>Ký hiệu, phân loại và bộ lọc nâng cao</button>
    </fieldset>
    {rows && styleEligible && <LayerProperties formScope={JSON.stringify([accountId,project.organization_id,project.id,layer.id])}
      initialTab="Ký hiệu" layer={layer} view={view} style={style} rows={rows} busy={!d.editable} canWrite={false}
      close={()=>setRows(null)} rename={()=>setError("Đổi tên nguồn cần quyền quản lý.")} retire={()=>setError("Không thể ngừng lớp trong trình ký hiệu.")}
      apply={(nextStyle,nextView)=>{
        const changes=Object.fromEntries(Object.entries(nextView).filter(([key,value])=>
          JSON.stringify(value)!==JSON.stringify(view[key as keyof typeof view])));
        patch({style:nextStyle,display:changes});
        setRows(null);
      }}/>}
    <details><summary>Trường và quyền</summary><dl>{source.schema.fields.map(f=><div key={f.field_id}><dt>{f.name}</dt><dd>{f.type}</dd></div>)}</dl>
      {layer.capabilities.filter(c=>c.actor_authorized && c.available).map(c=><span key={c.name}>{c.name} </span>)}</details>
  </>;
}
