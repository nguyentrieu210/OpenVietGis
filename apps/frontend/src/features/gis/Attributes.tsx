import {useEffect, useLayoutEffect, useRef, useState} from "react";
import {AttributeGrid, AttributePager, AttributeTableToolbar} from "@openvietgis/ui-react/gis";
import {getSpatialLayer, readSpatialFeatures, type SpatialFeaturePage} from "../../../../../packages/client-sdk/src/spatial";
import {executeLayerQuery} from "../../../../../packages/client-sdk/src/platform";
import {loadCsrfToken} from "../../project-data";
import {verifyAttributePage} from "./attribute-page";
import {BulkAttributes} from "./BulkAttributes";
import {AttributeServerQuery} from "../../../../web-next/src/attributes/AttributeServerQuery";
import {featureKey} from "../../../../web-next/src/studio-contract";
import {selectionLayerCurrent} from "../../../../web-next/src/query-selection";
import {exportSelectedGeoJSON,GEOJSON_PAGE_LIMIT} from "../../../../web-next/src/selected-geojson";
import {exportable} from "../processing/TransferReceipt";
import {loadProcessingAccess} from "../processing/processing-access";
import type {WorkbenchLayer} from "../../WorkbenchLayerTree";
import {useGis, canRead, errorText, pinKey} from "./context";

export function Attributes() {
  const {entries, activeLayerId} = useGis();
  const entry = entries.get(activeLayerId ?? "");
  return entry && canRead(entry) ? <AttributePage key={pinKey(entry)} entry={entry}/> : <p>Chọn lớp có quyền đọc đối tượng.</p>;
}
function AttributePage({entry}: {entry: WorkbenchLayer}) {
  const {project, accountId, client, selection, clearSelection, applySelection, pick, access, layers} = useGis();
  const {layer} = entry;
  const {organization_id: org, id: pid} = project;
  const [cursors, setCursors] = useState<string[]>([]);
  const [page, setPage] = useState<SpatialFeaturePage | null>(null);
  const [error, setError] = useState("");
  const [filter, setFilter] = useState("");
  const [onlySelected,setOnlySelected]=useState(false);
  const [query, setQuery] = useState(false);
  const [retry, setRetry] = useState(0);
  useEffect(() => {
    let current = true;
    setPage(null); setError("");
    readSpatialFeatures(client, org, pid, layer.id, {content_revision:layer.source.content_revision,
      schema_revision:layer.source.schema_revision,include_geometry:false,limit:50,after_feature_id:cursors.at(-1)})
      .then(p => {
        if (!current) return;
        verifyAttributePage(p, layer, 50, cursors);
        setPage(p);
      }).catch(e => {if (current) setError(errorText(e));});
    return () => {current = false;};
  }, [client, org, pid, layer, cursors, retry]); // pin change remounts the page
  const fields = layer.source.schema.fields;
  const queryable = access.full && selectionLayerCurrent(layer,layer);
  const canExport=queryable && exportable(layer,org,pid);
  const eligible=useRef(false);
  useLayoutEffect(()=>{eligible.current=canExport;return ()=>{eligible.current=false;};},[canExport]);
  const search = filter.trim().toLocaleLowerCase();
  const rows = page?.items.filter(r => (!onlySelected || selection.has(featureKey(layer.source_id,r.feature_id))) &&
    (!search || [r.feature_id, ...Object.values(r.attributes)].some(value => String(value ?? "").toLocaleLowerCase().includes(search)))) ?? [];
  return <>
    <AttributeTableToolbar showTitle={false} scope={layer.name} summary={page ? rows.length + "/" + page.items.length : "…"}
      filter={{value: filter, onChange: setFilter, placeholder: "Lọc trang hiện tại"}}>
      <label><input type="checkbox" checked={onlySelected} onChange={e=>setOnlySelected(e.target.checked)}/>Chỉ mục đã chọn trên trang</label>
      <button disabled={!selection.size} onClick={clearSelection}>Bỏ chọn ({selection.size})</button>
    </AttributeTableToolbar>
    {error && <p role="alert">{error} <button onClick={()=>setRetry(n=>n+1)}>Tải lại trang</button></p>}
    {page && <AttributeGrid rows={rows} rowKey={r=>r.feature_id} selected={r=>selection.has(featureKey(layer.source_id,r.feature_id))}
      open={r=>pick(layer.id, r.feature_id)} identityColumn={2} columnCount={fields.length + 2}
      header={<><th>Chọn</th><th>FID</th>{fields.map(f=><th key={f.field_id}>{f.name}</th>)}</>}
      cells={r=><><td><input type="checkbox" aria-label={"Chọn "+r.feature_id} checked={selection.has(featureKey(layer.source_id,r.feature_id))}
        onClick={e=>e.stopPropagation()} onChange={e=>pick(layer.id,r.feature_id,e.target.checked?"add":"remove")}/></td>
        <td>{r.feature_id}</td>{fields.map(f=><td key={f.field_id}>{String(r.attributes[f.field_id] ?? "NULL")}</td>)}</>}/>}
    <AttributePager label={"Trang " + (cursors.length + 1)} first={cursors.length ? ()=>setCursors([]) : undefined}
      previous={cursors.length ? ()=>setCursors(c=>c.slice(0,-1)) : undefined}
      next={page?.next_after_feature_id ? ()=>{setPage(null); setCursors([...cursors,page.next_after_feature_id!]);} : undefined}/>
    {access.write && access.full && <BulkAttributes entry={entry}/>}
    <button disabled={!queryable} aria-expanded={query} onClick={()=>setQuery(v=>!v)}>
      {queryable ? "Truy vấn và lọc trên máy chủ" : "Truy vấn cần quyền toàn dự án và khả năng query của lớp"}
    </button>
    {query && queryable && <AttributeServerQuery layer={layer} layers={layers.filter(l=>selectionLayerCurrent(l,l))} selection={selection} applySelection={applySelection}
      exportGeometry={canExport ? async (target,keys,isCurrent,progress)=>{
        const current=()=>eligible.current && isCurrent();
        async function checkAccess() {
          const [access,fresh]=await Promise.all([loadProcessingAccess(client,org,pid,accountId),getSpatialLayer(client,org,pid,target.id)]);
          if(!current() || !access.unrestricted || !access.canRead || !exportable(fresh,org,pid) || !selectionLayerCurrent(fresh,target))
            throw Error("Quyền xuất, lớp hoặc vùng chọn đã thay đổi.");
        }
        await checkAccess();
        const result=await exportSelectedGeoJSON(target,org,pid,keys,cursor=>readSpatialFeatures(client,org,pid,target.id,{
          content_revision:target.source.content_revision,schema_revision:target.source.schema_revision,include_geometry:true,
          response_crs:4326,limit:GEOJSON_PAGE_LIMIT,after_feature_id:cursor ?? undefined}),current,progress);
        await checkAccess();
        return result;
      } : undefined}
      execute={async (target,body)=>executeLayerQuery(client,org,pid,target.id,body,await loadCsrfToken(client))}
      openFeature={async (target,id,current)=>{if (current()) pick(target.id,id);}}/>}
  </>;
}
