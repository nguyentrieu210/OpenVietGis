import {useEffect, useRef, useState} from "react";
import {listSpatialSources, updateSpatialSource, type SpatialSource} from "../../../../../packages/client-sdk/src/spatial";
import {mergeSourcePage} from "../../../../web-next/src/source-browser";
import {loadCsrfToken} from "../../project-data";
import {loadProcessingAccess} from "../processing/processing-access";
import {errorText, useGis} from "./context";
import {ManualLayer} from "./ManualLayer";

/** Includes registered sources with no layer. Restricted projects use the scoped layer tree. */
export function SourceCatalog() {
  const {project,accountId,client,lang,access,refreshLayers}=useGis();
  const {organization_id:org,id:pid}=project;
  const t=(vi:string,en:string)=>lang==="vi"?vi:en;
  const [sources,setSources]=useState<SpatialSource[]>([]);
  const [selected,select]=useState(""),[name,setName]=useState("");
  const [message,setMessage]=useState(""),[busy,setBusy]=useState(false);
  const [next,setNext]=useState<string|null>(null),[limited,setLimited]=useState(false);
  const seen=useRef(new Set<string>()),scanned=useRef(new Set<string>());
  const active=useRef(false),lock=useRef(false);
  useEffect(()=>{active.current=true;return ()=>{active.current=false;};},[]);
  const source=sources.find(s=>s.id===selected);
  async function read(more:boolean) {
    if(lock.current || !access.full || (more && !next))return;
    lock.current=true;setBusy(true);setMessage("");
    if(!more){setSources([]);select("");setNext(null);setLimited(false);seen.current.clear();scanned.current.clear();}
    try {
      const cursor=more ? next : null;
      const rights=await loadProcessingAccess(client,org,pid,accountId);
      if(!active.current)return;
      if(!rights.unrestricted || !rights.canRead)throw Error(t("Quyền đọc danh mục đã thay đổi.","Source catalog access changed."));
      const page=await listSpatialSources(client,org,pid,{limit:100,after_id:cursor ?? undefined});
      if(!active.current)return;
      if(page.organization_id!==org || page.project_id!==pid || page.items.some(s=>s.organization_id!==org || s.project_id!==pid))
        throw Error(t("Danh mục sai phạm vi dự án.","Source catalog scope mismatch."));
      const result=mergeSourcePage(more?sources:[],page,cursor,seen.current,scanned.current);
      if(cursor)seen.current.add(cursor);
      scanned.current=result.scanned;setSources(result.items);setNext(result.next);setLimited(result.limit);
      if(!result.items.length)setMessage(t("Chưa có nguồn đang hoạt động.","No active sources."));
    } catch(e){if(active.current){setSources([]);setNext(null);select("");setMessage(errorText(e));}}
    finally{lock.current=false;if(active.current)setBusy(false);}
  }
  async function rename() {
    if(!source || lock.current || !access.write || project.status!=="active" || !name.trim() || name.trim()===source.name)return;
    lock.current=true;setBusy(true);setMessage("");
    let sent=false;
    try {
      const rights=await loadProcessingAccess(client,org,pid,accountId);
      if(!rights.unrestricted || !rights.canEdit)throw Error(t("Quyền sửa đã thay đổi.","Edit access changed."));
      await loadCsrfToken(client);
      if(!active.current)return;
      sent=true;
      const receipt=await updateSpatialSource(client,org,pid,source.id,{expected_revision:source.catalog_revision,name:name.trim()});
      if(receipt.organization_id!==org || receipt.project_id!==pid || receipt.resource_type!=="data_source" ||
         receipt.resource_id!==source.id || !receipt.change_id || receipt.prior_revision?.catalog_revision!==source.catalog_revision ||
         receipt.new_revision.catalog_revision!==source.catalog_revision+1)throw Error(t("Biên nhận nguồn không khớp.","Source receipt mismatch."));
      if(active.current)setMessage(t("Đã đổi tên nguồn.","Source renamed."));
    } catch(e){if(active.current)setMessage(errorText(e));}
    finally{
      lock.current=false;
      if(sent)refreshLayers();
      if(active.current){setBusy(false);if(sent){setSources([]);select("");setNext(null);setLimited(false);}}
    }
  }
  return <details className="desk-source-catalog"><summary>{t("Danh mục nguồn đã đăng ký","Registered source catalog")}</summary>
    <ManualLayer/>
    <button disabled={busy} onClick={()=>void read(false)}>{t("Tải danh mục nguồn","Load source catalog")}</button>
    {!!sources.length && <label>{t("Nguồn","Source")} <select value={selected} disabled={busy} onChange={e=>{
      select(e.target.value);setName(sources.find(s=>s.id===e.target.value)?.name ?? "");setMessage("");
    }}><option value="">—</option>{sources.map(s=><option key={s.id} value={s.id}>{s.name}</option>)}</select></label>}
    {next && !limited && <button disabled={busy} onClick={()=>void read(true)}>{t("Tải thêm nguồn","Load more sources")}</button>}
    {limited && <p role="status">{t("Đã đạt giới hạn hiển thị danh mục.","Source catalog display limit reached.")}</p>}
    {source && <><p>{source.schema.geometry_family} · {source.stored_crs ? "EPSG:"+source.stored_crs.code : "—"} · {source.validation_state}</p>
      {access.write && project.status==="active" && <><label>{t("Tên nguồn","Source name")} <input value={name} maxLength={120}
        disabled={busy} onChange={e=>setName(e.target.value)}/></label>
        <button disabled={busy || !name.trim() || name.trim()===source.name} onClick={()=>void rename()}>{t("Lưu tên nguồn","Save source name")}</button></>}</>}
    {message && <p role="status">{message}</p>}
  </details>;
}
