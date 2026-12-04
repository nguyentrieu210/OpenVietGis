import {lazy, useCallback, useRef, useState} from "react";
import {ExternalPluginHub} from "../../../../web-next/src/plugins/ExternalPluginHub";
import {PluginGraphPanel} from "../../../../web-next/src/plugins/PluginGraphPanel";
import {matchesPlugin} from "../../../../web-next/src/plugins/catalog-search";
import type {PartnerTool} from "../../../../web-next/src/plugins/partner-map-bridge";
import {useMapBridge} from "./use-map-bridge";
import {getDeveloperState} from "../../../../../packages/client-sdk/src/marketplace-developers";
import {listMyOrganizations} from "../../../../../packages/client-sdk/src/organizations";
import {activateExtension, deactivateExtension, listExtensionManifests, listOfficialExtensions, listProjectActivations,
  registerOfficialExtension, transitionExtension, type ExtensionManifest} from "../../../../../packages/client-sdk/src/platform";
import {listMarketplaceV2, listPartnerContributions} from "../../../../../packages/client-sdk/src/external-plugins";
import {loadCsrfToken} from "../../project-data";
import landManifest from "../../../../../modules/land_asset/manifest.json";
import houseManifest from "../../../../../modules/house_numbering/manifest.json";
import {label, ProjectAccess, readRights, useResult, useScopeGuard, type Context} from "./access";
import {useActorClient} from "../collaboration/scoped-client";
import {matchEtlInstallations} from "./etl-authority";
import {EtlReview} from "./EtlReview";

const DeveloperPortal=lazy(()=>import("../../../../web-next/src/plugins/DeveloperPortal").then(m=>({default:m.DeveloperPortal})));
const DeveloperV2Panel=lazy(()=>import("../../../../web-next/src/plugins/DeveloperV2Panel").then(m=>({default:m.DeveloperV2Panel})));

function Portals({context:c}:{context:Context}) {
  const bound=useActorClient(c.client,c.accountId);
  const state=useResult(useCallback(async()=>{
    const me=await getDeveloperState(c.client);
    if(me.user_id!==c.accountId)throw Error("Tài khoản nhà phát hành đã thay đổi.");
    return me;
  },[c.client,c.accountId]));
  const org=useResult(useCallback(async()=>{
    const memberships=await listMyOrganizations(c.client);
    return memberships.find(o=>o.id===c.project.organization_id && o.status==="active");
  },[c.client,c.project.organization_id]));
  const [tab,setTab]=useState<"own"|"review"|"api">("own");
  const admin=org.value?.role==="owner" || org.value?.role==="admin";
  return <>
    <button aria-pressed={tab==="own"} onClick={()=>setTab("own")}>{label(c,"Bản phát hành của tôi","My releases")}</button>
    {state.value?.can_review && <button aria-pressed={tab==="review"} onClick={()=>setTab("review")}>{label(c,"Duyệt Marketplace","Review Marketplace")}</button>}
    {admin && <button aria-pressed={tab==="api"} onClick={()=>setTab("api")}>Developer Portal · API</button>}
    {(state.error || org.error) && <p role="alert">{state.error || org.error}</p>}
    {bound && tab==="api" && admin && <DeveloperPortal client={bound} organizationId={c.project.organization_id} projects={[c.project]} projectId={c.project.id}/>}
    {bound && tab!=="api" && state.value && (tab==="own" || state.value.can_review) &&
      <DeveloperV2Panel key={tab} client={bound} state={state.value} review={tab==="review"}/>}
  </>;
}

function PluginManager({context:c, rights}: {context: Context; rights:Set<string>}) {
  const {client, project} = c, org = project.organization_id, pid = project.id;
  const bound=useActorClient(client,c.accountId);
  const assertCurrent = useScopeGuard();
  const catalog = useCallback(async () => {
    const [official, installed, active] = await Promise.all([listOfficialExtensions(client, org),
      listExtensionManifests(client, org), listProjectActivations(client, org, pid)]);
    return {official:official.items, installed:installed.items, active:active.items};
  }, [client, org, pid]);
  const rows = useResult(catalog, true);
  const releases = useResult(useCallback(() => listMarketplaceV2(client,"web","1.0.0"),[client]));
  const [releaseDigest,setReleaseDigest] = useState("");
  const contributions = useResult(useCallback(() => listPartnerContributions(client, org, pid), [client, org, pid]));
  const [query, setQuery] = useState("");
  const [message, setMessage] = useState("");
  const [busy, setBusy] = useState(false), lock = useRef(false);
  const [tools, setTools] = useState<PartnerTool[]>([]);
  const bridge = useMapBridge("plugin");
  const [portals,setPortals]=useState(false);
  const notifyChange = useCallback(async () => {rows.refresh(); contributions.refresh();}, [rows.refresh, contributions.refresh]);
  const [expired, setExpired] = useState(false);
  const expire = useCallback(() => setExpired(true), []);
  const onDock = useCallback(() => {}, []); // Already hosted in a Dockview panel.
  async function change(permission:string, action:(csrf:string) => Promise<unknown>) {
    if (lock.current) return;
    lock.current = true; setBusy(true); setMessage("");
    try {
      if (!(await readRights(c))?.has(permission)) throw Error(label(c,"Quyền đã thay đổi.", "Permissions changed."));
      const csrf = await loadCsrfToken(client);
      assertCurrent(); await action(csrf);
    } catch (err) {
      setMessage((err instanceof Error ? err.message : "API") + " · " + label(c, "Đối chiếu trạng thái trước khi thử lại.", "Check the current state before retrying."));
    } finally {rows.refresh(); lock.current = false; setBusy(false);}
  }
  if (expired) return <p role="alert">{label(c,"Phiên đã hết hạn. Hãy đăng nhập lại.", "Session expired. Sign in again.")}</p>;
  const canInstall = rights.has("organization.manage_settings"), canManage = rights.has("project.manage");
  const selectedRelease = releases.value?.items.find(r => r.release_digest === releaseDigest);
  const renderModule = (source:typeof landManifest | typeof houseManifest, panel:string) => {
    const key = source.extension_key, data = rows.value;
    if (!data) return null;
    const official = data.official.find(m => m.extension_key === key && m.version === source.version);
    const registered = data.installed.find(m => m.extension_key === key && m.version === source.version && m.enabled);
    const activation = data.active.find(a => a.extension_key === key);
    const active = activation?.status === "active" && registered && registered.id === activation.manifest_id;
    const install = (csrf:string) => official ? registerOfficialExtension(client, org, key, csrf) :
      client.request<ExtensionManifest>("/organizations/"+encodeURIComponent(org)+"/extensions/manifests", {
        method:"POST", headers:{"x-openvietgis-csrf":csrf}, body:JSON.stringify(landManifest)
      });
    return <li key={key}><div><strong>{source.display_name}</strong> <small>v{source.version}</small></div>
      <small>{activation ? activation.status + " · v" + activation.manifest_version : label(c,"Chưa kích hoạt", "Inactive")}</small>
      <details><summary>{label(c,"Quyền khai báo", "Declared permissions")}</summary>{source.permissions.join(", ")}</details>
      <div className="platform-actions">
      {!registered && (official || key === landManifest.extension_key) && <button disabled={busy || !canInstall}
        onClick={() => void change("organization.manage_settings", install)}>{label(c,"Đăng ký cho tổ chức", "Register for organization")}</button>}
      {registered && !active && <button disabled={busy || !canManage} onClick={() => void change("project.manage",
        csrf => activation && activation.manifest_id !== registered.id
          ? transitionExtension(client,org,pid,activation.id,activation.manifest_id,registered.id,csrf)
          : activateExtension(client,org,pid,registered.id,csrf))}>{label(c,"Dùng phiên bản này", "Activate this version")}</button>}
      {active && <><button onClick={() => c.openPanel(panel)}>{label(c,"Mở công cụ", "Open tools")}</button>
        <button disabled={busy || !canManage} onClick={() => {
          if (window.confirm(label(c,"Tắt module cho dự án này?", "Deactivate the module for this project?")))
            void change("project.manage", csrf => deactivateExtension(client,org,pid,activation.id,csrf));
        }}>{label(c,"Tắt", "Deactivate")}</button></>}
      </div></li>;
  };
  return <section className="platform-pane"><h3>{label(c,"Module dự án", "Project modules")}</h3>
    <button disabled={busy} onClick={() => {releases.refresh(); void notifyChange();}}>{label(c,"Làm mới", "Refresh")}</button>
    {message && <p role="alert">{message}</p>}
    {rows.error ? <p role="alert">{rows.error}</p> : !rows.value ? <p role="status">…</p> :
      <ul>{renderModule(houseManifest,"house-numbering")}{renderModule(landManifest,"land-asset")}</ul>}
    <button aria-expanded={portals} onClick={()=>setPortals(!portals)}>Publisher / Developer Portal</button>
    {portals && <Portals context={c}/>}
    <label>{label(c,"Tìm plugin đối tác", "Find partner plugins")} <input type="search" value={query} onChange={e => setQuery(e.target.value)}/></label>
    <details><summary>{label(c,"Bản phát hành đã ký", "Signed releases")} · Marketplace v2</summary>
      {releases.error && <p role="alert">{releases.error} <button onClick={releases.refresh}>{label(c,"Thử lại","Retry")}</button></p>}
      {releases.value && <><p>{releases.value.host_availability?.reason ?? releases.value.profile}</p>
        <ul>{releases.value.items.filter(({envelope:e}) => matchesPlugin(query,[e.extension_key,e.publisher_id,e.version,...e.permissions])).map(r =>
          <li key={r.release_digest}><strong>{r.envelope.extension_key} · {r.envelope.version}</strong><p>{r.envelope.publisher_id} · API {r.envelope.host_api_range}</p>
            <small>{r.envelope.platforms.join(", ")} · {r.envelope.permissions.join(", ")}</small>
            {r.license_required && <p>{label(c,"Cần giấy phép","License required")}</p>}
            {r.envelope.dependencies?.map(d => <p key={d.key}>{d.key} · {d.range}</p>)}
            {(canInstall || canManage) && releases.value?.web_read_only_enabled && <button onClick={() => setReleaseDigest(r.release_digest)}>
              {label(c,"Xem kế hoạch cài đặt", "Review installation plan")}</button>}
          </li>)}</ul></>}
      {selectedRelease && releases.value?.web_read_only_enabled && (canInstall || canManage) && <PluginGraphPanel
        key={JSON.stringify([selectedRelease.release_digest,canInstall,canManage])} client={client} org={org} project={pid}
        selection={{root:selectedRelease.envelope.extension_key,version:selectedRelease.envelope.version}} canRegister={canInstall} canManage={canManage}
        onChange={notifyChange} onClose={() => setReleaseDigest("")}/>}
    </details>
    {contributions.error ? <p role="alert">{contributions.error}</p> : contributions.value &&
      <ExternalPluginHub filter={{category:"Tất cả", query}} client={client} org={org} projectId={pid} restricted={false}
        canRegister={canInstall} canManage={canManage} expire={expire} onChange={notifyChange} bridge={bridge}
        onDockChange={onDock} onToolsChange={setTools} savedContributions={contributions.value.items}/>}
    {bound && rights.has("project.edit") && project.status==="active" && rows.value && releases.value &&
      <EtlReview context={{...c,client:bound}} installations={matchEtlInstallations(releases.value,rows.value.installed,rows.value.active)}/>}
    {tools.map(tool => <button key={tool.id} onClick={() => void tool.run()}>{tool.label}</button>)}
    <small>{label(c,"Plugin ngoài dùng tài liệu Web được cấp quyền. Wasmtime native chưa được nghiệm thu.", "External plugins use authorized Web documents. Native Wasmtime execution is unqualified.")}</small>
  </section>;
}

export default function Plugins(c: Context) {
  return <ProjectAccess context={c}>{rights => <PluginManager context={c} rights={rights}/>}</ProjectAccess>;
}
