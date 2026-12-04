import {useCallback, useRef, useState, type FormEvent} from "react";
import {createExtensionRecord, exportExtensionBundle, getExtensionRecordHistory, importExtensionBundle, listExtensionManifests,
  listExtensionRecords, listProjectActivations, updateExtensionRecord, type ExtensionPayload, type ExtensionPortableBundle,
  type ExtensionRecord} from "../../../../../packages/client-sdk/src/platform";
import {getSpatialLayer} from "../../../../../packages/client-sdk/src/spatial";
import {ApiError} from "../../../../../packages/client-sdk/src/http";
import {loadCsrfToken} from "../../project-data";
import manifest from "../../../../../modules/land_asset/manifest.json";
import {label, ProjectAccess, readRights, scopeKey, useResult, useScopeGuard, type Context} from "./access";

const key = manifest.extension_key;
const entity = "asset_inspection";
const fields = manifest.entity_schemas.asset_inspection.fields;
const fieldLabels: Record<keyof typeof fields,[string,string]> = {
  asset_code:["Mã tài sản","Asset code"], land_use_code:["Mã sử dụng đất","Land use code"],
  area_m2:["Diện tích (m²)","Area (m²)"], condition_score:["Điểm hiện trạng","Condition score"],
  inspector_note:["Ghi chú","Inspector note"]
};
type Field = keyof typeof fields;
const names = Object.keys(fields) as Field[];

function Inspections({context:c, rights}: {context:Context; rights:Set<string>}) {
  const {client,project} = c, org = project.organization_id, pid = project.id;
  const assertCurrent = useScopeGuard();
  const load = useCallback(async () => {
    const [activations, manifests] = await Promise.all([listProjectActivations(client,org,pid), listExtensionManifests(client,org)]);
    const activation = activations.items.find(a => a.extension_key === key);
    const installed = manifests.items.find(m => m.extension_key === key && m.id === activation?.manifest_id);
    const schema = installed?.entity_schemas[entity]?.fields;
    const editable = activation?.status === "active" && installed?.enabled && installed.version === manifest.version &&
      installed.api_compatibility === manifest.api_compatibility && schema && Object.keys(schema).length === names.length &&
      names.every(name => schema[name]?.type === fields[name].type && !!schema[name]?.required === fields[name].required);
    const records = activation ? (await listExtensionRecords(client,org,pid,key)).items : [];
    return {activation, installed, editable, records};
  }, [client,org,pid]);
  const rows = useResult(load);
  const [selection,setSelection] = useState("");
  const [draft,setDraft] = useState<{manifestId:string; base?:ExtensionRecord; link?:{layer:string; source:string; feature:string; content:string; schema:string; epsg:number}}>();
  const [bundle,setBundle] = useState<ExtensionPortableBundle>();
  const [notice,setNotice] = useState(""), [busy,setBusy] = useState(false);
  const lock = useRef(false);
  const receiptKey = "ovg:land-asset:pending:" + scopeKey(c);
  const [pending,setPending] = useState<string | null>(() => {
    try {return sessionStorage.getItem(receiptKey);} catch {return null;}
  });
  function clearReceipt() {sessionStorage.removeItem(receiptKey);setPending(null);}
  const item = rows.value?.records.find(r => r.id === selection);
  const history = useResult(useCallback(async () => item ? (await getExtensionRecordHistory(client,org,pid,key,item.id)).items : [],
    [client,org,pid,item?.id,item?.revision]));
  const editable = !!rows.value?.editable && rights.has("project.edit");
  const currentManifest = rows.value?.installed?.id;
  async function perform(action:() => Promise<void>) {
    if (lock.current) return;
    setNotice(""); lock.current = true; setBusy(true);
    try {await action();} catch(e) {setNotice(e instanceof Error ? e.message : "API");}
    finally {lock.current = false; setBusy(false);}
  }
  async function checkCurrent(expected:string) {
    const [access, current] = await Promise.all([readRights(c),load()]);
    if (!access?.has("project.edit") || !current.editable || current.installed?.id !== expected)
      throw Error(label(c,"Quyền hoặc phiên bản module đã thay đổi.", "Access or the module version changed."));
  }
  function edit(base?:ExtensionRecord) {
    if (!editable || !currentManifest || base && (base.entity_name !== entity || base.link_context?.status === "legacy_unpinned")) return;
    setDraft({base, manifestId:currentManifest});
  }
  const [operation,setOperation] = useState("");
  function start(base?:ExtensionRecord) {if (!pending) {setOperation(crypto.randomUUID());edit(base);}}
  function save(e:FormEvent<HTMLFormElement>) {
    e.preventDefault();
    if (!draft || !editable || pending || draft.manifestId !== currentManifest) return;
    const form = new FormData(e.currentTarget);
    const payload: ExtensionPayload = {};
    for (const name of names) {
      const value = String(form.get(name) ?? "").trim();
      payload[name] = !value ? null : fields[name].type === "text" ? value : Number(value);
    }
    void perform(async () => {
      await checkCurrent(draft.manifestId);
      const csrf = await loadCsrfToken(client);
      const link = draft.link;
      const pin = link ? {status:"pinned" as const, source_id:link.source, content_revision:link.content, schema_revision:link.schema, stored_crs:link.epsg}
        : draft.base?.link_context?.status === "pinned" ? draft.base.link_context : undefined;
      const changes = {payload, operation_id:operation, ...(pin ? {expected_link_context:pin} : {})};
      let saved:ExtensionRecord;
      assertCurrent();
      sessionStorage.setItem(receiptKey,operation); setPending(operation);
      try {
        saved = draft.base ? await updateExtensionRecord(client,org,pid,key,draft.base.id,
          {...changes,expected_revision:draft.base.revision,expected_manifest_id:draft.manifestId},csrf)
          : await createExtensionRecord(client,org,pid,key,{...changes,entity_name:entity,
            ...(link ? {linked_layer_id:link.layer, linked_feature_id:link.feature} : {})},csrf);
      } catch(e) {
        if (e instanceof ApiError && [400,401,403,404,409,422].includes(e.status)) clearReceipt();
        rows.refresh(); throw e;
      }
      if (saved.extension_key !== key || saved.entity_name !== entity || saved.manifest_id !== draft.manifestId ||
        !("operation_id" in saved) || saved.operation_id !== operation ||
        draft.base && saved.id !== draft.base.id) {rows.refresh(); throw Error("Receipt mismatch");}
      clearReceipt();
      setSelection(saved.id);setDraft(undefined); rows.refresh();
    });
  }
  async function attachSelection() {
    const layer = c.layers.find(l => l.id === c.activeLayerId), feature = c.selectedFeatureId;
    if (!layer || !feature || !draft || draft.base) return;
    const current = await getSpatialLayer(client,org,pid,layer.id);
    const source = current.source;
    if (current.id !== layer.id || current.organization_id !== org || current.project_id !== pid ||
      current.source_id !== layer.source_id || !source.content_revision || !source.schema_revision ||
      current.source_id !== source.id || source.organization_id !== org || source.project_id !== pid ||
      !source.stored_crs?.code || source.lifecycle !== "active" || source.validation_state !== "ready") throw Error("Layer/CRS unavailable");
    setDraft({...draft,link:{layer:layer.id,source:current.source_id,feature,content:source.content_revision,
      schema:source.schema_revision,epsg:source.stored_crs.code}});
  }
  async function download() {
    const data = await exportExtensionBundle(client,org,pid,key);
    assertCurrent();
    if (data.bundle.extension_key !== key || data.bundle.origin.organization_id !== org || data.bundle.origin.project_id !== pid)
      throw Error("Export scope mismatch");
    const url = URL.createObjectURL(new Blob([JSON.stringify(data)],{type:"application/json"}));
    const a = document.createElement("a"); a.href=url; a.download="land_asset.json"; a.click(); setTimeout(() => URL.revokeObjectURL(url),1000);
  }
  async function chooseFile(file?:File) {
    setBundle(undefined);
    if (!file) return;
    if (file.size > 2.5 * 1024 * 1024) throw Error(label(c,"Gói vượt 2,5 MiB.", "Bundle exceeds 2.5 MiB."));
    const value:ExtensionPortableBundle = JSON.parse(await file.text());
    if (value.bundle?.format !== "openvietgis.extension.portable.v1" || value.bundle.extension_key !== key ||
      !Array.isArray(value.bundle.records) || !value.bundle.records.length || !/^[a-f0-9]{64}$/.test(value.sha256)) throw Error("Invalid land_asset bundle");
    setBundle(value);
  }
  return <section className="platform-pane">
    <div className="platform-actions"><button disabled={busy} onClick={rows.refresh}>{label(c,"Làm mới", "Refresh")}</button>
      <button disabled={!editable || busy || !!draft || !!pending} onClick={() => start()}>{label(c,"Thêm phiếu kiểm tra", "New inspection")}</button>
      <button disabled={!rows.value?.activation || busy} onClick={() => void perform(download)}>{label(c,"Xuất gói JSON", "Export JSON bundle")}</button></div>
    {notice && <p role="alert">{notice}</p>}{rows.error && <p role="alert">{rows.error}</p>}
    {pending && !busy && <p role="status">{label(c,"Chờ đối chiếu biên nhận", "Awaiting receipt reconciliation")} · {pending} <button onClick={() => void perform(async () => {
      const current = await load();
      const found = current.records.find(r => r.extension_key === key && r.entity_name === entity && "operation_id" in r && r.operation_id === pending);
      if (!found) throw Error(label(c,"Chưa tìm thấy biên nhận trong danh sách. Hãy đối chiếu với quản trị dự án.", "No receipt in the current result set. Reconcile with the project administrator."));
      clearReceipt();setSelection(found.id);setDraft(undefined);rows.refresh();
    })}>{label(c,"Kiểm tra biên nhận", "Check receipt")}</button></p>}
    {rows.value && !rows.value.activation && <button onClick={() => c.openPanel("plugins")}>{label(c,"Kích hoạt trong Plugin Manager", "Activate in Plugin Manager")}</button>}
    {rows.value && <table><caption>{label(c,"Phiếu kiểm tra", "Inspections")} ({rows.value.records.length})</caption><tbody>
      {rows.value.records.map(r => <tr key={r.id}><th><button onClick={() => setSelection(r.id)}>{String(r.payload.asset_code ?? r.id)}</button></th>
        <td>{String(r.payload.land_use_code ?? "—")}</td><td>{String(r.payload.area_m2 ?? "—")} m²</td><td>rev {r.revision}</td></tr>)}</tbody></table>}
    {item && <><button disabled={!editable || busy || !!draft || !!pending || item.link_context?.status === "legacy_unpinned"} onClick={() => start(item)}>{label(c,"Sửa phiếu", "Edit inspection")}</button>
      <details><summary>{label(c,"Lịch sử", "History")} · {item.id}</summary>{history.error && <p role="alert">{history.error}</p>}
        {history.value?.map(r => <p key={r.revision}>rev {r.revision} · {r.event} · {r.occurred_at} · {r.actor_id}</p>)}</details></>}
    {draft && <form key={operation} onSubmit={save}><fieldset disabled={busy || !editable || !!pending || draft.manifestId !== currentManifest}>
      <legend>{label(c,"Phiếu kiểm tra tài sản", "Asset inspection")}</legend>{names.map(name => <label key={name}>{label(c,...fieldLabels[name])}
        <input name={name} required={fields[name].required} type={fields[name].type === "text" ? "text" : "number"}
          step={fields[name].type === "integer" ? 1 : "any"} defaultValue={String(draft.base?.payload[name] ?? "")}/></label>)}
      {!draft.base && c.selectedFeatureId && <button type="button" onClick={() => void perform(attachSelection)}>{label(c,"Ghim đối tượng đang chọn", "Pin selected feature")}</button>}
      {draft.link && <p>{draft.link.feature} · EPSG:{draft.link.epsg} · {draft.link.content}</p>}
      <button>{label(c,"Lưu phiếu", "Save inspection")}</button></fieldset>
      <button type="button" disabled={busy} onClick={() => setDraft(undefined)}>{label(c,"Đóng biểu mẫu", "Close form")}</button></form>}
    {editable && <details><summary>{label(c,"Nhập bản sao từ gói JSON", "Import a copy from JSON")}</summary>
      <input type="file" accept="application/json,.json" aria-label={label(c,"Gói tài sản", "Asset bundle")} disabled={busy}
        onChange={e => {const file = e.target.files?.[0]; void perform(() => chooseFile(file));}}/>
      {bundle && currentManifest && <><p>{bundle.bundle.records.length} · SHA-256 {bundle.sha256}</p><button disabled={busy} onClick={() => void perform(async () => {
        await checkCurrent(currentManifest);
        const csrf = await loadCsrfToken(client); assertCurrent();
        const receipt = await importExtensionBundle(client,org,pid,key,{...bundle,expected_manifest_id:currentManifest},csrf);
        setNotice(label(c,"Biên nhận nhập", "Import receipt") + " · " + receipt.mappings.length);setBundle(undefined);rows.refresh();
      })}>{label(c,"Xác nhận nhập bản sao", "Confirm import")}</button></>}</details>}
  </section>;
}
export default function LandAsset(c:Context) {
  return <ProjectAccess context={c}>{rights => <Inspections context={c} rights={rights}/>}</ProjectAccess>;
}
