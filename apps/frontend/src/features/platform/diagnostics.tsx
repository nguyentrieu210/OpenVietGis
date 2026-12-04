import {lazy, Suspense, useCallback, useRef, useState} from "react";
import {getOpsHealthReady, getOpsReleaseCapabilities, getOrgEntitlement, type OfficialExtensionCatalogItem} from "../../../../../packages/client-sdk/src/platform";
import {getLiveness} from "../../../../../packages/client-sdk/src/health";
import {desktopEntry} from "../../../../web-next/src/entry-route";
import {label, useResult, scopeKey, type Context} from "./access";
import {backupStandalone, nativeDiagnostics, restoreStandalone, type StandaloneDocument} from "./native";
const LocalPluginPanel = lazy(() => import("../../../../web-next/src/desktop/LocalPluginPanel"));

export function StandaloneProjectTools({lang, document, onRestored, onPick}: {
  lang:Context["lang"]; document?:StandaloneDocument; onRestored?:(project:{id:string})=>void; onPick?:()=>void;
}) {
  const c = {lang};
  const data = useResult(nativeDiagnostics);
  const lock = useRef(false);
  const [busy,setBusy] = useState(false), [message,setMessage] = useState("");
  async function run(action:"backup" | "restore") {
    if (!document || !data.value || lock.current) return;
    lock.current=true;setBusy(true);setMessage("");
    try {
      if (action === "backup") {
        const saved = await backupStandalone(document);
        setMessage(saved ? label(c,"Đã tạo bản sao lưu.", "Backup created.") : label(c,"Đã đóng trình chọn tệp.", "File picker cancelled."));
      } else {
        const restored = await restoreStandalone(document.store);
        if (restored) onRestored?.(restored);
        setMessage(restored ? label(c,"Đã khôi phục dự án ", "Restored project ") + restored.id : label(c,"Đã đóng trình chọn tệp.", "File picker cancelled."));
      }
    } catch(e) {setMessage(e instanceof Error ? e.message : String(e));}
    finally {lock.current=false;setBusy(false);}
  }
  return <section className="platform-pane"><h3>Desktop Standalone</h3><button onClick={data.refresh}>{label(c,"Kiểm tra lại","Check again")}</button>
    {data.error && <p role="alert">{data.error}</p>}{data.value && <>
      <p>IPC v{data.value.capabilities.protocol_version} · {data.value.providers.qualification}</p>
      <p>{data.value.status.reason}</p><p>{data.value.providers.spatial}</p>
      <ul>{data.value.plugins.map(m => <li key={m.extension_key}>{m.display_name} · {m.version}</li>)}</ul>
      {document && <div className="platform-actions">
        <button disabled={busy} onClick={() => void run("backup")}>{label(c,"Sao lưu", "Back up")} · {document.store}</button>
        <button disabled={busy} onClick={() => void run("restore")}>{label(c,"Khôi phục bản sao", "Restore a copy")}</button>
      </div>}
      {document?.store === "unified" && onPick && <Suspense fallback={<p>…</p>}><LocalPluginPanel
        handle={document.handle} revision={document.revision} onPick={onPick}/></Suspense>}
      {message && <p role="status">{message}</p>}
    </>}</section>;
}

function WebStatus({context:c}: {context:Context}) {
  const {client,project} = c;
  const live = useResult(useCallback(() => getLiveness(client), [client]));
  const release = useResult(useCallback(() => getOpsReleaseCapabilities(client), [client]));
  const runtime = useResult(useCallback(() => client.request<{modules:Pick<OfficialExtensionCatalogItem,"extension_key"|"version"|"display_name">[]}>("/modules"),
    [client]));
  const org = useResult(useCallback(() => getOrgEntitlement(client,project.organization_id), [client,project.organization_id]));
  const [probe, setProbe] = useState(false);
  const ready = useResult(useCallback(async () => probe ? getOpsHealthReady(client) : undefined, [probe,client]));
  return <section className="platform-pane"><h3>{label(c,"Trạng thái dịch vụ", "Service status")}</h3>
    <dl><dt>API</dt><dd>{live.error ?? live.value?.status ?? "…"}</dd>
    {org.value && <><dt>{label(c,"Cấu hình tổ chức", "Organization profile")}</dt>
      <dd>{org.value.deployment_profile} · {org.value.plan_tier}</dd></>}
    <dt>{label(c,"Hồ sơ phát hành", "Release qualification")}</dt><dd>{release.error ?? release.value?.profile_status ?? "…"}</dd></dl>
    {org.error && <p role="status">{org.error}</p>}
    <details><summary>{label(c,"Module trong bản chạy của máy chủ", "Modules in the running server")}</summary>
      {runtime.error ? <p role="alert">{runtime.error}</p> : runtime.value && <ul>{runtime.value.modules.map(m =>
        <li key={m.extension_key}>{m.display_name} · {m.version}</li>)}</ul>}</details>
    <button onClick={() => {live.refresh();release.refresh();org.refresh();runtime.refresh();}}>{label(c,"Làm mới trạng thái", "Refresh status")}</button>
    <button onClick={() => probe ? ready.refresh() : setProbe(true)}>{label(c,"Kiểm tra PostgreSQL, PostGIS và kho tệp", "Probe PostgreSQL, PostGIS and artifact storage")}</button>
    {probe && <p role="status">{ready.error ?? (ready.value ? [ready.value.checked_at, "PostgreSQL "+ready.value.database,
      "PostGIS "+ready.value.postgis, label(c,"Kho tệp ", "Artifacts ")+ready.value.artifact_store].join(" · ") : "…")}</p>}
    {release.value && <details><summary>{release.value.profile} · {release.value.accepted_release_count}/{release.value.total_releases}</summary>
      <ul>{release.value.items.map(r => <li key={r.id}>{r.id} · {r.name} · {r.status}<small>{r.reason}</small></li>)}</ul></details>}
    <p>{label(c,"Bản sao lưu Standalone được tạo từ dự án đang mở trên Desktop.", "Standalone backups are created from an open Desktop project.")}</p>
  </section>;
}
export default function Diagnostics(c:Context) {
  return desktopEntry(new URL(location.href)) ? <StandaloneProjectTools lang={c.lang}/> : <WebStatus key={scopeKey(c)} context={c}/>;
}
